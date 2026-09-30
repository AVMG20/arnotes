//! In-memory inverted index (MiniSearch-style) with BM25 per field, prefix + fuzzy expansion and
//! highlight segments. Pure data structure: no SQL, no auth — the caller passes a `visible`
//! predicate (see `search/mod.rs`).
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::text::{self, bounded_levenshtein, max_typos};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Task, Note, Comment, Project }

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Task, Kind::Note, Kind::Comment, Kind::Project];
    pub fn parse(s: &str) -> Option<Kind> {
        match s.trim() { "task" | "tasks" => Some(Kind::Task), "note" | "notes" => Some(Kind::Note), "comment" | "comments" => Some(Kind::Comment), "project" | "projects" => Some(Kind::Project), _ => None }
    }
    pub fn as_str(self) -> &'static str {
        match self { Kind::Task => "task", Kind::Note => "note", Kind::Comment => "comment", Kind::Project => "project" }
    }
}

// Fields, in boost order: title/key > tags > body > meta (state, assignee, author).
const TITLE: usize = 0;
const KEY: usize = 1;
const TAGS: usize = 2;
const META: usize = 3;
const BODY: usize = 4;
const NF: usize = 5;
const BOOST: [f64; NF] = [3.0, 2.5, 2.0, 0.5, 1.0];
/// Comments rank a little below the task they belong to.
const COMMENT_FACTOR: f64 = 0.8;
const K1: f64 = 1.2;
const B: f64 = 0.7;
const MAX_WORDS: usize = 10;
const MAX_PREFIX_TERMS: usize = 64;

/// What gets indexed for one document (also kept for highlighting and authorization).
#[derive(Clone, Debug)]
pub struct DocInput {
    pub kind: Kind,
    pub id: i64,
    pub group_id: i64,
    /// Task / project: its project. Note: its project (project notes only). Comment: None (the
    /// parent task decides, looked up at query time so moves need no comment reindex).
    pub project_id: Option<i64>,
    pub task_id: Option<i64>,
    pub author_id: Option<i64>,
    /// Notes: private | workspace | project.
    pub visibility: String,
    /// Task key (`WR-12`) or project identifier.
    pub key: String,
    pub title: String,
    pub tags: Vec<String>,
    pub meta: String,
    pub body: String,
    pub updated_at: String,
}

impl DocInput {
    fn fields(&self) -> [String; NF] {
        let mut f: [String; NF] = Default::default();
        f[TITLE] = self.title.clone();
        f[KEY] = self.key.clone();
        f[TAGS] = self.tags.join(" ");
        f[META] = self.meta.clone();
        f[BODY] = self.body.clone();
        f
    }
}

struct Doc { input: DocInput, lens: [u32; NF], terms: Vec<String>, days: i64 }

#[derive(Default)]
pub struct Engine {
    docs: Vec<Option<Doc>>,
    free: Vec<u32>,
    by_ref: HashMap<(Kind, i64), u32>,
    vocab: BTreeMap<String, HashMap<u32, [u16; NF]>>,
    total_len: [u64; NF],
    live: usize,
    keys: HashMap<String, u32>,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub text: String,
    pub fuzzy: bool,
    pub types: HashSet<Kind>,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug)]
pub struct Hit { pub doc: u32, pub score: f64, pub typos: u32 }

#[derive(Debug, Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub total: usize,
    /// Matches per type before the type filter (for the scope chips).
    pub counts: BTreeMap<&'static str, usize>,
    /// Every index term the query matched (exact, prefix and fuzzy) — what gets highlighted.
    pub terms: HashSet<String>,
}

/// One piece of highlighted text; the client wraps `match` pieces in `<mark>`.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Segment { pub text: String, #[serde(rename = "match")] pub hit: bool }

struct Expansion<'a> { term: &'a str, typos: u8, weight: f64 }

impl Engine {
    pub fn len(&self) -> usize { self.live }

    pub fn get(&self, kind: Kind, id: i64) -> Option<&DocInput> {
        self.by_ref.get(&(kind, id)).and_then(|&d| self.doc(d))
    }

    pub fn doc(&self, d: u32) -> Option<&DocInput> {
        self.docs.get(d as usize).and_then(|o| o.as_ref()).map(|d| &d.input)
    }

    #[cfg(test)]
    pub fn has_title(&self, title: &str) -> bool { self.docs.iter().flatten().any(|d| d.input.title == title) }

    pub fn upsert(&mut self, input: DocInput) {
        self.remove(input.kind, input.id);
        let slot = match self.free.pop() { Some(s) => s, None => { self.docs.push(None); (self.docs.len() - 1) as u32 } };
        let mut lens = [0u32; NF];
        let mut tf: HashMap<String, [u16; NF]> = HashMap::new();
        for (f, value) in input.fields().iter().enumerate() {
            for tok in text::tokenize(value) {
                lens[f] += 1;
                let e = tf.entry(tok.norm).or_insert([0; NF]);
                e[f] = e[f].saturating_add(1);
            }
        }
        for (f, len) in lens.iter().enumerate() { self.total_len[f] += u64::from(*len); }
        let terms: Vec<String> = tf.keys().cloned().collect();
        for (term, counts) in tf { self.vocab.entry(term).or_default().insert(slot, counts); }
        if input.kind == Kind::Task && !input.key.is_empty() { self.keys.insert(input.key.to_lowercase(), slot); }
        self.by_ref.insert((input.kind, input.id), slot);
        let days = days_of(&input.updated_at);
        self.docs[slot as usize] = Some(Doc { input, lens, terms, days });
        self.live += 1;
    }

    pub fn remove(&mut self, kind: Kind, id: i64) {
        let Some(slot) = self.by_ref.remove(&(kind, id)) else { return };
        let Some(doc) = self.docs[slot as usize].take() else { return };
        for term in &doc.terms {
            if let Some(p) = self.vocab.get_mut(term) {
                p.remove(&slot);
                if p.is_empty() { self.vocab.remove(term); }
            }
        }
        for (f, len) in doc.lens.iter().enumerate() { self.total_len[f] -= u64::from(*len); }
        if doc.input.kind == Kind::Task { self.keys.remove(&doc.input.key.to_lowercase()); }
        self.free.push(slot);
        self.live -= 1;
    }

    /// Candidate terms for one query word: exact, prefix (last word only) and fuzzy.
    fn expand<'a>(&'a self, word: &str, last: bool, fuzzy: bool) -> Vec<Expansion<'a>> {
        let mut out: Vec<Expansion<'a>> = Vec::new();
        if let Some((t, _)) = self.vocab.get_key_value(word) { out.push(Expansion { term: t, typos: 0, weight: 1.0 }); }
        let wlen = word.chars().count();
        if last {
            let mut prefixed: Vec<&'a String> = self.vocab.range::<str, _>((std::ops::Bound::Excluded(word), std::ops::Bound::Unbounded))
                .map(|(t, _)| t).take_while(|t| t.starts_with(word)).take(4096).collect();
            prefixed.sort_by_key(|t| t.len());
            for t in prefixed.into_iter().take(MAX_PREFIX_TERMS) {
                let ratio = wlen as f64 / t.chars().count().max(1) as f64;
                out.push(Expansion { term: t, typos: 0, weight: 0.55 + 0.35 * ratio });
            }
        }
        let max = if fuzzy { max_typos(wlen) } else { 0 };
        if max == 0 { return out; }
        let seen: HashSet<&str> = out.iter().map(|e| e.term).collect();
        let w: Vec<char> = word.chars().collect();
        let mut fuzzy_hits = Vec::new();
        for term in self.vocab.keys() {
            if seen.contains(term.as_str()) { continue; }
            let tlen = term.len(); // bytes ≥ chars: cheap lower-bound pruning
            if tlen + max < wlen || (!last && tlen > (wlen + max) * 4) { continue; }
            let t: Vec<char> = term.chars().collect();
            let mut best = bounded_levenshtein(&w, &t, max);
            if last {
                // Typo in a word still being typed: compare with the term's prefixes too.
                for l in wlen.saturating_sub(max).max(1)..=(wlen + max).min(t.len()) {
                    if let Some(d) = bounded_levenshtein(&w, &t[..l], max) { best = Some(best.map_or(d, |b| b.min(d))); }
                }
            }
            if let Some(d) = best.filter(|d| *d > 0) {
                fuzzy_hits.push(Expansion { term, typos: d as u8, weight: 0.45 / d as f64 });
            }
        }
        fuzzy_hits.sort_by_key(|e| (e.typos, e.term.len()));
        out.extend(fuzzy_hits.into_iter().take(MAX_PREFIX_TERMS));
        out
    }

    fn bm25(&self, doc: &Doc, tf: &[u16; NF], idf: f64) -> f64 {
        let mut s = 0.0;
        for f in 0..NF {
            if tf[f] == 0 { continue; }
            let avg = (self.total_len[f] as f64 / self.live.max(1) as f64).max(1.0);
            let tf = f64::from(tf[f]);
            s += BOOST[f] * idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * f64::from(doc.lens[f]) / avg));
        }
        s
    }

    /// Ranked search. `visible` applies authorization + project/tag filters; `q.types` is applied
    /// after counting so the per-type counts stay meaningful.
    pub fn search(&self, q: &Query, visible: &dyn Fn(&DocInput) -> bool, browse: bool) -> Results {
        let mut words: Vec<String> = Vec::new();
        for t in text::tokenize(&q.text) { if !words.contains(&t.norm) { words.push(t.norm); } }
        words.truncate(MAX_WORDS);
        let today = today_days();
        let mut res = Results::default();
        // (doc, score, typos, matched-word count)
        let mut candidates: Vec<(u32, f64, u32, u32)> = Vec::new();

        if words.is_empty() {
            if !browse { return res; }
            // Filter-only browse (e.g. just `#tags`): every visible doc, newest first.
            for (slot, d) in self.docs.iter().enumerate() {
                if let Some(d) = d { if visible(&d.input) { candidates.push((slot as u32, 0.0, 0, 0)); } }
            }
        } else {
            let n = words.len();
            let mut acc: HashMap<u32, Vec<Option<(f64, u8)>>> = HashMap::new();
            for (i, word) in words.iter().enumerate() {
                for e in self.expand(word, i + 1 == n, q.fuzzy) {
                    res.terms.insert(e.term.to_string());
                    let postings = &self.vocab[e.term];
                    let idf = (1.0 + (self.live as f64 - postings.len() as f64 + 0.5) / (postings.len() as f64 + 0.5)).ln();
                    for (&slot, tf) in postings {
                        let Some(doc) = self.docs[slot as usize].as_ref() else { continue };
                        let s = self.bm25(doc, tf, idf) * e.weight;
                        let entry = &mut acc.entry(slot).or_insert_with(|| vec![None; n])[i];
                        *entry = Some(match *entry {
                            Some((bs, bt)) => (bs.max(s), bt.min(e.typos)),
                            None => (s, e.typos),
                        });
                    }
                }
            }
            let mut best_matched = 0;
            for (slot, per_word) in acc {
                let Some(doc) = self.docs[slot as usize].as_ref() else { continue };
                if !visible(&doc.input) { continue; }
                let matched = per_word.iter().filter(|w| w.is_some()).count() as u32;
                let score: f64 = per_word.iter().flatten().map(|(s, _)| s).sum();
                let typos: u32 = per_word.iter().flatten().map(|(_, t)| u32::from(*t)).sum();
                let factor = if doc.input.kind == Kind::Comment { COMMENT_FACTOR } else { 1.0 };
                let recency = 1.0 / (1.0 + (today - doc.days).max(0) as f64 / 30.0);
                best_matched = best_matched.max(matched);
                candidates.push((slot, score * factor * (1.0 + 0.15 * recency), typos, matched));
            }
            // Meilisearch-like: documents matching every word; when none do, the best partial ones.
            candidates.retain(|c| c.3 == best_matched);
            // A task key (`WR-12`) jumps straight to that task; a leading number (`105`, `105 login`) is
            // usually a task number too, so the tasks numbered 105 (any project) go first.
            let text = q.text.trim().to_lowercase();
            let first = text.split_whitespace().next().unwrap_or_default();
            let pinned: Vec<u32> = match self.keys.get(&text) {
                Some(&slot) => vec![slot],
                None if first.bytes().all(|b| b.is_ascii_digit()) && !first.is_empty() => {
                    let suffix = format!("-{first}");
                    self.keys.iter().filter(|(k, _)| k.ends_with(&suffix)).map(|(_, &slot)| slot).collect()
                }
                None => Vec::new(),
            };
            for c in candidates.iter_mut().filter(|c| pinned.contains(&c.0)) { c.1 = f64::MAX; c.2 = 0; }
        }

        for c in &candidates {
            let kind = self.docs[c.0 as usize].as_ref().map(|d| d.input.kind).unwrap_or(Kind::Task);
            *res.counts.entry(kind.as_str()).or_default() += 1;
        }
        candidates.retain(|c| self.docs[c.0 as usize].as_ref().is_some_and(|d| q.types.contains(&d.input.kind)));
        let updated = |slot: u32| self.docs[slot as usize].as_ref().map(|d| d.input.updated_at.as_str()).unwrap_or_default();
        candidates.sort_by(|a, b| {
            a.2.cmp(&b.2)
                .then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| updated(b.0).cmp(updated(a.0)))
                .then(b.0.cmp(&a.0))
        });
        res.total = candidates.len();
        res.hits = candidates.into_iter().skip(q.offset).take(q.limit)
            .map(|(doc, score, typos, _)| Hit { doc, score: if score == f64::MAX { 1e9 } else { score }, typos }).collect();
        res
    }
}

/// True when every requested tag is carried (or prefix-extended) by one of `tags`: `#sani`
/// matches `#sanitairkamer`, `#work` matches `#work/client` (like `src/lib/tags.ts`).
pub fn tags_match(tags: &[String], wanted: &[String]) -> bool {
    wanted.iter().all(|w| tags.iter().any(|t| t.starts_with(w.as_str())))
}

fn push_segment(out: &mut Vec<Segment>, text: &str, hit: bool, collapse: bool) {
    if text.is_empty() { return; }
    let text = if collapse && !hit {
        let mut s = String::with_capacity(text.len());
        let mut ws = false;
        for c in text.chars() {
            if c.is_whitespace() { if !ws { s.push(' '); } ws = true; } else { s.push(c); ws = false; }
        }
        s
    } else { text.to_string() };
    match out.last_mut() {
        Some(last) if last.hit == hit => last.text.push_str(&text),
        _ => out.push(Segment { text, hit }),
    }
}

fn mark_range(text: &str, start: usize, end: usize, terms: &HashSet<String>, collapse: bool) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut pos = start;
    for tok in text::tokenize(&text[start..end]) {
        if terms.contains(&tok.norm) {
            push_segment(&mut out, &text[pos..start + tok.start], false, collapse);
            push_segment(&mut out, &text[start + tok.start..start + tok.end], true, collapse);
            pos = start + tok.end;
        }
    }
    push_segment(&mut out, &text[pos..end], false, collapse);
    out
}

/// The whole text with matched words marked (titles).
pub fn segments(text: &str, terms: &HashSet<String>) -> Vec<Segment> { mark_range(text, 0, text.len(), terms, false) }

/// About `width` characters of `text` around its densest cluster of matches (start of the text
/// when nothing matched), whitespace collapsed, with `…` where it was cut.
pub fn snippet(text: &str, terms: &HashSet<String>, width: usize) -> Vec<Segment> {
    let text = text.trim();
    if text.is_empty() { return Vec::new(); }
    let hits: Vec<usize> = text::tokenize(text).into_iter().filter(|t| terms.contains(&t.norm)).map(|t| t.start).collect();
    let span = width * 2; // bytes, generous for non-ASCII
    let mut anchor = 0;
    if !hits.is_empty() {
        let mut best = (0, 0);
        for (i, &h) in hits.iter().enumerate() {
            let count = hits[i..].iter().take_while(|&&x| x - h < span / 2).count();
            if count > best.0 { best = (count, h); }
        }
        anchor = best.1;
    }
    // Start ~1/4 width before the first match, on a word boundary.
    let mut start = 0;
    if anchor > 0 {
        let back = width / 4;
        start = text[..anchor].char_indices().rev().nth(back.saturating_sub(1)).map_or(0, |(i, _)| i);
        if start > 0 {
            start = text[start..anchor].find(char::is_whitespace).map_or(anchor, |ws| start + ws + 1);
        }
    }
    let mut end = text[start..].char_indices().nth(width).map_or(text.len(), |(i, _)| start + i);
    if end < text.len() {
        // Don't cut a word in half.
        end = text[end..].find(|c: char| !c.is_alphanumeric()).map_or(text.len(), |i| end + i);
    }
    let mut out = Vec::new();
    if start > 0 { out.push(Segment { text: "…".into(), hit: false }); }
    for s in mark_range(text, start, end, terms, true) { push_segment(&mut out, &s.text, s.hit, false); }
    if end < text.len() { push_segment(&mut out, "…", false, false); }
    out
}

/// Days since 1970-01-01 of a `YYYY-MM-DD…` timestamp (0 when unparseable).
fn days_of(ts: &str) -> i64 {
    let p = |r: std::ops::Range<usize>| ts.get(r).and_then(|s| s.parse::<i64>().ok());
    match (p(0..4), p(5..7), p(8..10)) {
        (Some(y), Some(m), Some(d)) => days_from_civil(y, m, d),
        _ => 0,
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn today_days() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 86_400)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(kind: Kind, id: i64, title: &str, body: &str) -> DocInput {
        DocInput { kind, id, group_id: 1, project_id: Some(1), task_id: None, author_id: None, visibility: String::new(),
            key: if kind == Kind::Task { format!("WR-{id}") } else { String::new() }, title: title.into(), tags: vec![], meta: String::new(),
            body: body.into(), updated_at: "2026-09-01 10:00:00".into() }
    }
    fn q(text: &str) -> Query { Query { text: text.into(), fuzzy: true, types: Kind::ALL.into_iter().collect(), limit: 20, offset: 0 } }
    fn ids(e: &Engine, r: &Results) -> Vec<i64> { r.hits.iter().map(|h| e.doc(h.doc).unwrap().id).collect() }
    fn all(_: &DocInput) -> bool { true }

    fn sample() -> Engine {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Task, 1, "Fix plumbing in the kitchen", "The sink is leaking again"));
        e.upsert(doc(Kind::Task, 2, "Order tiles", "Bathroom plumbing needs new pipes"));
        e.upsert(doc(Kind::Task, 3, "Paint the hallway", "Two coats, white"));
        e.upsert(doc(Kind::Task, 12, "Plumber appointment", ""));
        e
    }

    #[test]
    fn exact_prefix_and_title_boost() {
        let e = sample();
        let r = e.search(&q("plumbing"), &all, false);
        assert_eq!(ids(&e, &r), [1, 2], "title match ranks above body match");
        let r = e.search(&q("plum"), &all, false);
        assert_eq!(r.total, 3, "prefix on the last word: plumbing + plumber");
        let r = e.search(&q("leak sink"), &all, false);
        assert_eq!(ids(&e, &r), [1], "all words must match");
    }

    #[test]
    fn fuzzy_ranks_below_exact_and_can_be_disabled() {
        let e = sample();
        let r = e.search(&q("plumbng"), &all, false);
        assert_eq!(ids(&e, &r)[..2], [1, 2]);
        assert!(r.hits[0].typos > 0);
        let mut exact = q("plumbng");
        exact.fuzzy = false;
        assert_eq!(e.search(&exact, &all, false).total, 0);
        // An exact hit beats a fuzzy one even when the fuzzy one is in the title.
        let mut e = Engine::default();
        e.upsert(doc(Kind::Task, 1, "Pantry", "the painter"));
        e.upsert(doc(Kind::Task, 2, "Paintre", ""));
        let r = e.search(&q("painter"), &all, false);
        assert_eq!(ids(&e, &r), [1, 2]);
    }

    #[test]
    fn key_lookup_updates_and_removal() {
        let mut e = sample();
        let r = e.search(&q("WR-12"), &all, false);
        assert_eq!(ids(&e, &r)[0], 12);
        e.upsert(doc(Kind::Task, 3, "Paint the garage", ""));
        assert_eq!(e.search(&q("hallway"), &all, false).total, 0);
        assert_eq!(ids(&e, &e.search(&q("garage"), &all, false)), [3]);
        e.remove(Kind::Task, 3);
        assert_eq!(e.search(&q("garage"), &all, false).total, 0);
        assert_eq!(e.len(), 3);
    }

    #[test]
    fn leading_number_favours_that_task_number() {
        let mut e = sample();
        // Title/body mentions of 12 and prefix matches (120) must not outrank the task numbered 12.
        e.upsert(doc(Kind::Task, 4, "Buy 12 tiles", "12 12 12"));
        e.upsert(doc(Kind::Task, 120, "Other", ""));
        e.upsert(DocInput { key: "HOME-12".into(), project_id: Some(2), ..doc(Kind::Task, 50, "Garden 12", "") });
        let r = e.search(&q("12"), &all, false);
        let first: HashSet<i64> = ids(&e, &r)[..2].iter().copied().collect();
        assert_eq!(first, HashSet::from([12, 50]));
        // Further words still have to match.
        assert_eq!(ids(&e, &e.search(&q("12 garden"), &all, false)), [50]);
        // A number that isn't a task: normal ranking.
        assert!(!ids(&e, &e.search(&q("9"), &all, false)).contains(&12));
    }

    #[test]
    fn partial_matches_only_when_nothing_matches_all_words() {
        let e = sample();
        let r = e.search(&q("kitchen zebra"), &all, false);
        assert_eq!(ids(&e, &r), [1]);
    }

    #[test]
    fn visibility_types_and_counts() {
        let mut e = sample();
        e.upsert(doc(Kind::Note, 7, "Plumbing contacts", ""));
        let mut query = q("plumbing");
        query.types = [Kind::Note].into_iter().collect();
        let r = e.search(&query, &|d: &DocInput| d.id != 2, false);
        assert_eq!(ids(&e, &r), [7]);
        assert_eq!(r.counts.get("task"), Some(&1));
        assert_eq!(r.counts.get("note"), Some(&1));
    }

    #[test]
    fn highlight_segments_and_snippets() {
        let terms: HashSet<String> = ["plumbing".to_string()].into();
        let segs = segments("Fix Plumbing now", &terms);
        assert_eq!(segs, vec![
            Segment { text: "Fix ".into(), hit: false },
            Segment { text: "Plumbing".into(), hit: true },
            Segment { text: " now".into(), hit: false },
        ]);
        let long = format!("{} the plumbing\n\nis broken {}", "word ".repeat(100), "tail ".repeat(100));
        let snip = snippet(&long, &terms, 80);
        assert!(snip.first().unwrap().text.starts_with("…word"), "{snip:?}");
        assert!(snip.iter().any(|s| s.hit && s.text == "plumbing"));
        assert!(snip.last().unwrap().text.ends_with('…'));
        assert!(!snip.iter().any(|s| s.text.contains('\n')));
        assert_eq!(snippet("short text", &terms, 80), vec![Segment { text: "short text".into(), hit: false }]);
    }

    #[test]
    fn tag_prefix_expansion() {
        let tags = vec!["sanitairkamer".to_string(), "work/client".to_string()];
        assert!(tags_match(&tags, &["sani".into()]));
        assert!(tags_match(&tags, &["work".into(), "sani".into()]));
        assert!(!tags_match(&tags, &["home".into()]));
    }

    #[test]
    fn civil_days() {
        assert_eq!(days_of("1970-01-02 00:00:00"), 1);
        assert_eq!(days_of("2000-03-01"), 11_017);
    }
}
