//! Off-site copies of the database backups (backup.rs) in any S3-compatible bucket (Backblaze B2,
//! Cloudflare R2, AWS S3, MinIO…). Off unless all four required variables are set:
//!
//!   ARNOTES_BACKUP_S3_ENDPOINT           e.g. s3.eu-central-003.backblazeb2.com (https:// assumed)
//!   ARNOTES_BACKUP_S3_BUCKET             bucket name
//!   ARNOTES_BACKUP_S3_ACCESS_KEY_ID      (B2: keyID)
//!   ARNOTES_BACKUP_S3_SECRET_ACCESS_KEY  (B2: applicationKey)
//!   ARNOTES_BACKUP_S3_REGION             optional; default from an `s3.<region>.…` endpoint, else `auto`
//!   ARNOTES_BACKUP_S3_PREFIX             optional key prefix, default `arnotes/`
//!
//! Each snapshot is PUT once as `<prefix><file name>` (path-style URL, AWS Signature V4, payload
//! hashed). Old copies are never deleted from here: set a lifecycle rule on the bucket.
//! Only the database; attachment files (`uploads`) are not copied (yet).
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::{env, sync::OnceLock, time::{Duration, SystemTime, UNIX_EPOCH}};

const TIMEOUT: Duration = Duration::from_secs(120);
const ATTEMPTS: u32 = 3;

pub struct Target { endpoint: String, host: String, bucket: String, region: String, prefix: String, key_id: String, secret: String }

impl Target {
    pub fn bucket(&self) -> &str { &self.bucket }
    pub fn endpoint(&self) -> &str { &self.endpoint }
}

/// The configured bucket, read once; `None` when off (a partial configuration is logged).
pub fn target() -> Option<&'static Target> {
    static TARGET: OnceLock<Option<Target>> = OnceLock::new();
    TARGET.get_or_init(|| {
        let var = |k: &str| env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let required = ["ARNOTES_BACKUP_S3_ENDPOINT", "ARNOTES_BACKUP_S3_BUCKET", "ARNOTES_BACKUP_S3_ACCESS_KEY_ID", "ARNOTES_BACKUP_S3_SECRET_ACCESS_KEY"];
        let values: Vec<Option<String>> = required.iter().map(|k| var(k)).collect();
        if values.iter().all(Option::is_none) { return None; }
        if let Some(i) = values.iter().position(Option::is_none) {
            tracing::error!(missing = required[i], "S3 backup upload disabled: incomplete ARNOTES_BACKUP_S3_* configuration");
            return None;
        }
        let [endpoint, bucket, key_id, secret] = <[Option<String>; 4]>::try_from(values).ok()?.map(Option::unwrap);
        let endpoint = endpoint.trim_end_matches('/');
        // A bare host (as Backblaze shows it) means https.
        let endpoint = if endpoint.contains("://") { endpoint.to_string() } else { format!("https://{endpoint}") };
        let Some(host) = endpoint.strip_prefix("https://").or_else(|| endpoint.strip_prefix("http://")).map(|h| h.split('/').next().unwrap_or(h).to_string()) else {
            tracing::error!("S3 backup upload disabled: ARNOTES_BACKUP_S3_ENDPOINT must be https:// (or http://)");
            return None;
        };
        let region = var("ARNOTES_BACKUP_S3_REGION").unwrap_or_else(|| region_from_host(&host));
        let prefix = var("ARNOTES_BACKUP_S3_PREFIX").unwrap_or_else(|| "arnotes/".into()).trim_start_matches('/').to_string();
        tracing::info!(endpoint = %endpoint, bucket = %bucket, region = %region, prefix = %prefix, "S3 backup upload enabled");
        Some(Target { endpoint, host, bucket, region, prefix, key_id, secret })
    }).as_ref()
}

/// `s3.eu-central-003.backblazeb2.com` → `eu-central-003`; anything else → `auto` (R2 style).
fn region_from_host(host: &str) -> String {
    let mut labels = host.split('.');
    match (labels.next(), labels.next()) {
        (Some("s3"), Some(region)) if host.matches('.').count() >= 3 => region.to_string(),
        _ => "auto".into(),
    }
}

/// Uploads one backup file; retries a couple of times (sharing one buffer). Returns the object key.
pub async fn upload(t: &Target, name: &str, body: Vec<u8>) -> Result<String, String> {
    let key = format!("{}{name}", t.prefix);
    let path = format!("/{}/{}", uri_encode(&t.bucket), key.split('/').map(uri_encode).collect::<Vec<_>>().join("/"));
    let client = reqwest::Client::builder().timeout(TIMEOUT).user_agent(concat!("Arnotes/", env!("CARGO_PKG_VERSION"))).build().map_err(|e| e.to_string())?;
    let body = axum::body::Bytes::from(body);
    let hashed = body.clone();
    let payload_hash = tokio::task::spawn_blocking(move || hex(&Sha256::digest(&hashed))).await.map_err(|e| e.to_string())?;
    let mut last = String::new();
    for attempt in 1..=ATTEMPTS {
        let amz_date = amz_date(SystemTime::now());
        let headers = [("host", t.host.as_str()), ("x-amz-content-sha256", payload_hash.as_str()), ("x-amz-date", amz_date.as_str())];
        let authorization = authorization("PUT", &path, &headers, &payload_hash, &t.region, &t.key_id, &t.secret);
        let result = client.put(format!("{}{path}", t.endpoint))
            .header("x-amz-content-sha256", &payload_hash).header("x-amz-date", &amz_date).header("authorization", authorization)
            .header("content-type", "application/vnd.sqlite3").body(body.clone()).send().await;
        match result {
            Ok(resp) if resp.status().is_success() => return Ok(key),
            Ok(resp) => {
                let status = resp.status();
                let text: String = resp.text().await.unwrap_or_default().chars().take(300).collect();
                last = format!("{status}: {text}");
                if status.is_client_error() && status.as_u16() != 408 && status.as_u16() != 429 { break; } // bad credentials/bucket: retrying won't help
            }
            Err(e) => last = e.to_string(),
        }
        if attempt < ATTEMPTS { tokio::time::sleep(Duration::from_secs(10 * u64::from(attempt))).await; }
    }
    Err(last)
}

// ---------------------------------------------------------------------------------------------
// AWS Signature Version 4 (header auth, no query string)
// ---------------------------------------------------------------------------------------------

/// `Authorization` header value. `headers` are lowercase names, sorted, and all get signed.
fn authorization(method: &str, path: &str, headers: &[(&str, &str)], payload_hash: &str, region: &str, key_id: &str, secret: &str) -> String {
    let amz_date = headers.iter().find(|(k, _)| *k == "x-amz-date").map(|(_, v)| *v).unwrap_or_default();
    let date = &amz_date[..amz_date.len().min(8)];
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let signed_headers = headers.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(";");
    let canonical_request = format!("{method}\n{path}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}");
    let scope = format!("{date}/{region}/s3/aws4_request");
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", hex(&Sha256::digest(canonical_request.as_bytes())));
    let signature = hex(&hmac(&signing_key(secret, date, region, "s3"), string_to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={key_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}")
}

fn signing_key(secret: &str, date: &str, region: &str, service: &str) -> Vec<u8> {
    let k_date = hmac(format!("AWS4{secret}").as_bytes(), date.as_bytes());
    let k_region = hmac(&k_date, region.as_bytes());
    let k_service = hmac(&k_region, service.as_bytes());
    hmac(&k_service, b"aws4_request")
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// RFC 3986 encoding of one path segment (unreserved characters stay).
fn uri_encode(segment: &str) -> String {
    segment.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// `YYYYMMDDTHHMMSSZ` (UTC).
fn amz_date(now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_key_matches_the_aws_example() {
        // docs.aws.amazon.com "Examples of how to derive a signing key for Signature Version 4".
        let key = signing_key("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", "20120215", "us-east-1", "iam");
        assert_eq!(hex(&key), "f4780e2d9f65fa895f9c67b32ce1baf0b0d8a43505a000a1a9e090d414db404d");
    }

    #[test]
    fn signature_matches_the_s3_get_object_example() {
        // docs.aws.amazon.com "Authenticating Requests: Using the Authorization Header" → Example: GET Object.
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let headers = [("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", empty), ("x-amz-date", "20130524T000000Z")];
        let auth = authorization("GET", "/test.txt", &headers, empty, "us-east-1", "AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY");
        assert_eq!(auth, "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
    }

    #[tokio::test]
    async fn upload_puts_a_signed_object_path_style() {
        use axum::{extract::Request, routing::put, Router};
        use std::sync::{Arc, Mutex};
        type Seen = Arc<Mutex<Vec<(String, String, String, Vec<u8>)>>>; // (method, path, auth header, body)
        let seen: Seen = Arc::default();
        let log = seen.clone();
        let app = Router::new().route("/{*path}", put(move |req: Request| {
            let log = log.clone();
            async move {
                let (parts, body) = req.into_parts();
                let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap().to_vec();
                let h = |k: &str| parts.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
                let denied = h("x-amz-content-sha256") != hex(&Sha256::digest(&bytes));
                log.lock().unwrap().push((parts.uri.path().to_string(), h("authorization"), h("x-amz-date"), bytes));
                if denied { axum::http::StatusCode::FORBIDDEN } else { axum::http::StatusCode::OK }
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let t = Target { endpoint: format!("http://{addr}"), host: addr.to_string(), bucket: "arnotes-backups".into(), region: "eu-central-003".into(),
            prefix: "arnotes/".into(), key_id: "KEYID".into(), secret: "SECRET".into() };
        let key = upload(&t, "arnotes-20260930-1421.db", b"SQLite format 3\0".to_vec()).await.unwrap();
        assert_eq!(key, "arnotes/arnotes-20260930-1421.db");
        let (path, auth, date, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(path, "/arnotes-backups/arnotes/arnotes-20260930-1421.db");
        assert_eq!(body, b"SQLite format 3\0");
        assert!(auth.starts_with(&format!("AWS4-HMAC-SHA256 Credential=KEYID/{}/eu-central-003/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=", &date[..8])), "{auth}");
    }

    #[test]
    fn dates_regions_and_encoding() {
        assert_eq!(amz_date(UNIX_EPOCH), "19700101T000000Z");
        assert_eq!(amz_date(UNIX_EPOCH + Duration::from_secs(1_790_777_993)), "20260930T141953Z");
        assert_eq!(amz_date(UNIX_EPOCH + Duration::from_secs(951_782_400)), "20000229T000000Z");
        assert_eq!(region_from_host("s3.eu-central-003.backblazeb2.com"), "eu-central-003");
        assert_eq!(region_from_host("s3.us-west-2.amazonaws.com"), "us-west-2");
        assert_eq!(region_from_host("abc123.r2.cloudflarestorage.com"), "auto");
        assert_eq!(uri_encode("arnotes-20260930-1421.db"), "arnotes-20260930-1421.db");
        assert_eq!(uri_encode("a b+c"), "a%20b%2Bc");
    }
}
