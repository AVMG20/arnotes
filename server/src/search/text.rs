//! Text helpers for the search engine: tokenizer (lowercase + diacritics folding), plain text from
//! TipTap JSON, bounded Levenshtein distance.
use serde_json::Value;

/// Longest token kept (in chars); longer runs (hashes, base64 junk) are cut.
const MAX_TOKEN_CHARS: usize = 40;

/// A token of `text`: byte range in the original string + its normalized form.
#[derive(Debug, Clone, PartialEq)]
pub struct Token { pub start: usize, pub end: usize, pub norm: String }

/// Folds one lowercase char to ASCII where a common Latin mapping exists (é → e, ß → ss).
fn fold_into(c: char, out: &mut String) {
    let s = match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        _ => { out.push(c); return; }
    };
    out.push_str(s);
}

/// Lowercase + folded form of a word (no splitting).
pub fn normalize(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars().flat_map(char::to_lowercase) { fold_into(c, &mut out); }
    out
}

/// Splits on everything that is not a letter or digit; tokens keep their byte range so matches
/// can be highlighted in the original text.
pub fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let push = |s: usize, e: usize, tokens: &mut Vec<Token>| {
        let word = &text[s..e];
        let word: &str = match word.char_indices().nth(MAX_TOKEN_CHARS) { Some((i, _)) => &word[..i], None => word };
        tokens.push(Token { start: s, end: e, norm: normalize(word) });
    };
    for (i, c) in text.char_indices() {
        if c.is_alphanumeric() {
            if start.is_none() { start = Some(i); }
        } else if let Some(s) = start.take() {
            push(s, i, &mut tokens);
        }
    }
    if let Some(s) = start { push(s, text.len(), &mut tokens); }
    tokens
}

/// Plain text of a TipTap JSON document (blocks separated by newlines); anything that isn't a
/// TipTap doc (legacy plain text / Markdown) is returned as is.
pub fn plain_text(content: &str) -> String {
    let trimmed = content.trim_start();
    if !trimmed.starts_with('{') { return content.to_string(); }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(doc) if doc.get("type").is_some() => {
            let mut out = String::new();
            walk(&doc, &mut out);
            out.trim_end().to_string()
        }
        _ => content.to_string(),
    }
}

fn walk(node: &Value, out: &mut String) {
    let kind = node.get("type").and_then(Value::as_str).unwrap_or_default();
    let attr = |name: &str| node.get("attrs").and_then(|a| a.get(name)).and_then(Value::as_str).unwrap_or_default();
    match kind {
        "text" => { out.push_str(node.get("text").and_then(Value::as_str).unwrap_or_default()); return; }
        "mention" => { out.push('@'); out.push_str(attr("label")); return; }
        "hardBreak" => { out.push('\n'); return; }
        "image" => { if !attr("alt").is_empty() { out.push_str(attr("alt")); out.push('\n'); } return; }
        "fileAttachment" => { out.push_str(attr("name")); out.push('\n'); return; }
        _ => {}
    }
    if let Some(children) = node.get("content").and_then(Value::as_array) {
        for child in children { walk(child, out); }
    }
    if !out.is_empty() && !out.ends_with('\n') && kind != "doc" { out.push('\n'); }
}

/// Levenshtein distance between `a` and `b` if it is ≤ `max`, else None (early exit per row).
pub fn bounded_levenshtein(a: &[char], b: &[char], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max { return None; }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        let mut row_min = cur[0];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
            row_min = row_min.min(cur[j + 1]);
        }
        if row_min > max { return None; }
        std::mem::swap(&mut prev, &mut cur);
    }
    (prev[b.len()] <= max).then_some(prev[b.len()])
}

/// Allowed typos for a query word of `len` chars (fuzzy "auto").
pub fn max_typos(len: usize) -> usize {
    match len { 0..=3 => 0, 4..=7 => 1, _ => 2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_folds_and_keeps_offsets() {
        let text = "Café-Überprüfung, WR-12 straße";
        let toks = tokenize(text);
        let norms: Vec<&str> = toks.iter().map(|t| t.norm.as_str()).collect();
        assert_eq!(norms, ["cafe", "uberprufung", "wr", "12", "strasse"]);
        assert_eq!(&text[toks[0].start..toks[0].end], "Café");
        assert_eq!(&text[toks[4].start..toks[4].end], "straße");
    }

    #[test]
    fn plain_text_from_tiptap_and_legacy() {
        let doc = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Fix the "},{"type":"mention","attrs":{"label":"Olivia"}}]},{"type":"paragraph","content":[{"type":"text","text":"leaking pipe"}]}]}"#;
        assert_eq!(plain_text(doc), "Fix the @Olivia\nleaking pipe");
        assert_eq!(plain_text("just **markdown**"), "just **markdown**");
        assert_eq!(plain_text("{not json"), "{not json");
    }

    #[test]
    fn levenshtein_is_bounded() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(bounded_levenshtein(&c("plumbng"), &c("plumbing"), 1), Some(1));
        assert_eq!(bounded_levenshtein(&c("plumbing"), &c("plumbing"), 1), Some(0));
        assert_eq!(bounded_levenshtein(&c("kitten"), &c("sitting"), 2), None);
        assert_eq!(bounded_levenshtein(&c("kitten"), &c("sitting"), 3), Some(3));
        assert_eq!(max_typos(3), 0);
        assert_eq!(max_typos(4), 1);
        assert_eq!(max_typos(8), 2);
    }
}
