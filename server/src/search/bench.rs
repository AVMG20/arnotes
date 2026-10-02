//! Search benchmark on a synthetic workspace (not run by default):
//! `cargo test --release search::bench -- --ignored --nocapture`
//! Prints index build time, per-query latency (mean / p95) and hit counts, so a change to the
//! engine can be compared before and after on the same data.
use std::collections::HashSet;
use std::time::Instant;

use super::engine::{DocInput, Engine, Kind, Query};

/// Small deterministic PRNG (xorshift64*): same data on every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 { self.next() % n }
    fn chance(&mut self, pct: u64) -> bool { self.below(100) < pct }
    fn digits(&mut self, n: usize) -> String { (0..n).map(|i| char::from(b'0' + self.below(if i == 0 { 9 } else { 10 }) as u8 + u8::from(i == 0))).collect() }
}

const COMMON: &[&str] = &[
    "the", "a", "to", "and", "of", "in", "for", "on", "with", "is", "we", "it", "this", "that", "be", "fix", "add", "update",
    "remove", "bug", "login", "page", "error", "user", "api", "deploy", "branch", "review", "test", "release", "kitchen",
    "plumbing", "leak", "tiles", "invoice", "customer", "order", "payment", "email", "gmail", "mailbox", "report", "meeting",
    "design", "mobile", "server", "database", "search", "export", "import", "settings", "profile", "dashboard", "sync",
];
const SYL: &[&str] = &["ka", "lo", "mi", "ne", "ru", "sa", "to", "vi", "be", "da", "ge", "ho", "ji", "ku", "ma", "po", "re", "si", "tu", "ze", "an", "el", "in", "or", "un", "st", "tr", "pl", "gr", "ch"];

/// ~40k distinct pseudo-words (realistic vocabulary size) + common words, Zipf-like skew.
struct Words { list: Vec<String> }
impl Words {
    fn new(rng: &mut Rng) -> Self {
        let mut seen = HashSet::new();
        let mut list: Vec<String> = COMMON.iter().map(|s| s.to_string()).collect();
        while list.len() < 40_000 {
            let n = 2 + rng.below(3) as usize;
            let w: String = (0..n).map(|_| SYL[rng.below(SYL.len() as u64) as usize]).collect();
            if seen.insert(w.clone()) { list.push(w); }
        }
        Words { list }
    }
    fn pick(&self, rng: &mut Rng) -> &str {
        let u = (rng.below(1_000_000) as f64) / 1_000_000.0;
        &self.list[((u * u * u) * self.list.len() as f64) as usize]
    }
}

/// Free text with the kinds of numbers real notes carry: amounts, years, dates, quantities,
/// phone numbers, PR numbers, order codes.
fn sentence(rng: &mut Rng, w: &Words, min: u64, spread: u64) -> String {
    let len = (min + rng.below(spread)) as usize;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(match rng.below(100) {
            0..=1 => format!("€{}", [50, 100, 250, 500, 750, 1000, 1500, 2500, 5000][rng.below(9) as usize] + rng.below(3) as u32 * 1000),
            2 => format!("{}", 2015 + rng.below(12)),
            3 => format!("2026-{:02}-{:02}", 1 + rng.below(12), 1 + rng.below(28)),
            4..=5 => format!("{}", rng.below(200)),
            6 if rng.chance(20) => format!("06-{}", rng.digits(8)),
            7 if rng.chance(30) => { let n = 4 + rng.below(2) as usize; format!("PR #{}", rng.digits(n)) },
            8 if rng.chance(20) => format!("ORD{}", rng.digits(6)),
            _ => w.pick(rng).to_string(),
        });
    }
    out.join(" ")
}

pub struct Data { pub engine: Engine, pub branches: Vec<String>, pub orders: Vec<String>, pub build_ms: u128, pub docs: usize }

pub fn build() -> Data {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let w = Words::new(&mut rng);
    let mut docs = Vec::new();
    let mut branches = Vec::new();
    let mut orders = Vec::new();
    let ts = |rng: &mut Rng| format!("2026-{:02}-{:02} 10:00:00", 1 + rng.below(9), 1 + rng.below(28));
    for id in 1..=40_000i64 {
        let project = 1 + id % 40;
        let mut body = sentence(&mut rng, &w, 10, 110);
        // Custom properties, joined after the description like `task_row` does.
        let mut props = Vec::new();
        if rng.chance(50) { let b = format!("ASANA-{}", rng.digits(8)); branches.push(b.clone()); props.push(b); }
        if rng.chance(20) { let o = format!("ORD{}", rng.digits(6)); orders.push(o.clone()); props.push(o); }
        if rng.chance(30) { props.push(format!("{}", [1, 2, 3, 5, 8, 13][rng.below(6) as usize])); }
        if rng.chance(20) { props.push(format!("{}", 100 * (1 + rng.below(50)))); }
        if rng.chance(15) { props.push(format!("https://github.com/acme/app/pull/{}", rng.digits(4))); }
        if !props.is_empty() { body.push('\n'); body.push_str(&props.join(" · ")); }
        docs.push(DocInput {
            kind: Kind::Task, id, group_id: 1, project_id: Some(project), task_id: None, author_id: None, visibility: String::new(),
            key: format!("P{project}-{}", id / 40 + 1), title: sentence(&mut rng, &w, 3, 6),
            tags: (0..rng.below(3)).map(|_| w.pick(&mut rng).to_string()).collect(), meta: "In progress Olivia".into(),
            body, updated_at: ts(&mut rng),
        });
    }
    for id in 1..=60_000i64 {
        docs.push(DocInput {
            kind: Kind::Comment, id, group_id: 1, project_id: None, task_id: Some(1 + id % 40_000), author_id: Some(1),
            visibility: String::new(), key: String::new(), title: String::new(), tags: vec![], meta: "Olivia".into(),
            body: sentence(&mut rng, &w, 5, 40), updated_at: ts(&mut rng),
        });
    }
    for id in 1..=5_000i64 {
        docs.push(DocInput {
            kind: Kind::Note, id, group_id: 1, project_id: None, task_id: None, author_id: Some(1), visibility: "workspace".into(),
            key: String::new(), title: sentence(&mut rng, &w, 2, 5), tags: vec![], meta: String::new(),
            body: sentence(&mut rng, &w, 100, 700), updated_at: ts(&mut rng),
        });
    }
    let n = docs.len();
    let started = Instant::now();
    let mut engine = Engine::default();
    for d in docs { engine.upsert(d); }
    Data { engine, branches, orders, build_ms: started.elapsed().as_millis(), docs: n }
}

#[test]
#[ignore = "benchmark: cargo test --release search::bench -- --ignored --nocapture"]
fn search_benchmark() {
    let data = build();
    let e = &data.engine;
    println!("\n{} docs, index built in {} ms, {} distinct terms", data.docs, data.build_ms, e.vocab_len());
    let b = &data.branches[17];
    let tail = |n: usize| b[b.len() - n..].to_string();
    let queries: Vec<String> = [
        "plumbing", "plum", "plumbng", "fix kitchen leak", "the", "login error page", "kalomi", "gmail",
        "ASANA", "1234", "500", "2026", "15", "12", "1500",
    ].iter().map(|s| s.to_string())
        .chain([b.clone(), tail(3), tail(4), tail(5), tail(6), format!("{} login", tail(4))])
        .collect();
    println!("{:<24} {:>9} {:>9} {:>7} {:>7}", "query", "mean µs", "p95 µs", "hits", "terms");
    let all = |_: &DocInput| true;
    let mut total_mean = 0.0;
    for text in &queries {
        let q = Query { text: text.clone(), fuzzy: true, types: Kind::ALL.into_iter().collect(), limit: 20, offset: 0 };
        let r = e.search(&q, &all, false);
        let mut times: Vec<f64> = (0..40).map(|_| {
            let t = Instant::now();
            std::hint::black_box(e.search(&q, &all, false));
            t.elapsed().as_secs_f64() * 1e6
        }).collect();
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        total_mean += mean;
        let found = r.hits.iter().any(|h| e.doc(h.doc).is_some_and(|d| d.body.contains(b.as_str())));
        println!("{:<24} {:>9.0} {:>9.0} {:>7} {:>7}{}", text, mean, times[times.len() * 95 / 100], r.total, r.terms.len(),
            if found { "  ← target task in top 20" } else { "" });
    }
    println!("sum of means: {:.0} µs", total_mean);

    // Precision: search 100 property values by part of their digits — how many hits, where the task lands.
    // Precision: of the top 20, the share that really holds the typed digits.
    println!("\n{:<22} {:>9} {:>8} {:>8} {:>10} {:>9}", "search by", "avg hits", "rank 1", "top 20", "precision", "mean µs");
    let text_of = |d: &DocInput| format!("{} {} {} {}", d.key, d.title, d.tags.join(" "), d.body).to_lowercase();
    type Part = fn(&str) -> String;
    let cases: [(&str, &Vec<String>, Part); 8] = [
        ("branch, last 3", &data.branches, |b: &str| b[b.len() - 3..].to_string()),
        ("branch, last 4", &data.branches, |b: &str| b[b.len() - 4..].to_string()),
        ("branch, last 5", &data.branches, |b: &str| b[b.len() - 5..].to_string()),
        ("branch, middle 4", &data.branches, |b: &str| b[8..12].to_string()),
        ("branch, middle 5", &data.branches, |b: &str| b[8..13].to_string()),
        ("branch, all 8", &data.branches, |b: &str| b[6..].to_string()),
        ("order, digits 6", &data.orders, |o: &str| o[3..].to_string()),
        ("order, last 4", &data.orders, |o: &str| o[5..].to_string()),
    ];
    for (label, values, part) in &cases {
        let (mut hits, mut first, mut top, mut us, mut rel, mut shown) = (0, 0, 0, 0.0, 0, 0);
        for v in values.iter().step_by(values.len() / 100).take(100) {
            let typed = part(v);
            let q = Query { text: typed.clone(), fuzzy: true, types: Kind::ALL.into_iter().collect(), limit: 20, offset: 0 };
            let t = Instant::now();
            let r = e.search(&q, &all, false);
            us += t.elapsed().as_secs_f64() * 1e6;
            hits += r.total;
            shown += r.hits.len();
            rel += r.hits.iter().filter(|h| e.doc(h.doc).is_some_and(|d| text_of(d).contains(typed.as_str()))).count();
            let pos = r.hits.iter().position(|h| e.doc(h.doc).is_some_and(|d| d.body.contains(v.as_str())));
            if pos == Some(0) { first += 1; }
            if pos.is_some() { top += 1; }
        }
        println!("{:<22} {:>9} {:>7}% {:>7}% {:>9.0}% {:>9.0}", label, hits / 100, first, top, 100.0 * rel as f64 / shown.max(1) as f64, us / 100.0);
    }
}


