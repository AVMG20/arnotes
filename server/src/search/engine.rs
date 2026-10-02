//! In-memory inverted index (MiniSearch-style) with BM25 per field, prefix + digit-substring + fuzzy expansion and
//! highlight segments. Pure data structure: no SQL, no auth — the caller passes a `visible`
//! predicate (see `search/mod.rs`).
use serde::Serialize;
use std::borrow::Cow;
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
/// A query word of at least this many digits also matches any term with those digits inside it:
/// `5678` / `4567` → `ASANA-12345678`, `123456` → `ORD123456`. Shorter would match nearly every number.
const SUBSTRING_MIN_DIGITS: usize = 3;
/// At most this many documents per query word come from substring matches, rarest numbers first:
/// identifiers (1 document each) get in, common amounts and years (`500` in every €1500) don't flood.
const SUBSTRING_MAX_DOCS: usize = 200;
/// Score multiplier for matched words sitting side by side: up to `1 + PROXIMITY_BOOST`.
const PROXIMITY_BOOST: f64 = 2.0;
/// Proximity walks a document's token sequence, so it is only worked out for this many best
/// documents (fewest typos, then score): its cost stays flat however many notes match.
const PROXIMITY_TOP: usize = 200;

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
    /// One indexed field's text (tags joined by spaces).
    fn field(&self, f: usize) -> Cow<'_, str> {
        match f {
            TITLE => Cow::Borrowed(&self.title),
            KEY => Cow::Borrowed(&self.key),
            TAGS => Cow::Owned(self.tags.join(" ")),
            META => Cow::Borrowed(&self.meta),
            BODY => Cow::Borrowed(&self.body),
            _ => Cow::Borrowed(""),
        }
    }

    fn fields(&self) -> [String; NF] { std::array::from_fn(|f| self.field(f).into_owned()) }
}

/// `seq`: each field as term ids in token order (phrase and proximity checks).
struct Doc { input: DocInput, lens: [u32; NF], terms: Vec<String>, days: i64, seq: [Vec<u32>; NF] }

#[derive(Default)]
pub struct Engine {
    docs: Vec<Option<Doc>>,
    free: Vec<u32>,
    by_ref: HashMap<(Kind, i64), u32>,
    vocab: BTreeMap<String, HashMap<u32, [u16; NF]>>,
    total_len: [u64; NF],
    live: usize,
    keys: HashMap<String, u32>,
    /// Id of every term in `vocab` (dropped together with its last posting).
    term_ids: HashMap<String, u32>,
    /// Digit trigram (`"456"` as 456) → ids of the terms holding it in a run of digits: substring
    /// candidates without a vocabulary scan (follows `vocab` like `term_ids`).
    digit_grams: HashMap<u16, Vec<u32>>,
    /// Id → text of every term in `digit_grams`.
    digit_terms: HashMap<u32, String>,
    next_term: u32,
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
pub struct Hit { pub doc: u32, pub typos: u32 }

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

/// One distinct query word and how it may expand: quoted words match exactly (no typos), only the
/// last word of the query gets prefix matching (inside quotes: only while the quote is still open).
#[derive(Debug, PartialEq)]
struct QWord { norm: String, prefix: bool, fuzzy: bool }

/// A quoted phrase: its words must appear consecutively and in order in one field; while the
/// closing quote is missing, the last word matches as a prefix.
#[derive(Debug, PartialEq)]
struct Phrase { words: Vec<String>, open: bool }

/// Splits the query into words and `"quoted phrases"` (curly quotes count too).
fn parse_query(text: &str) -> (Vec<QWord>, Vec<Phrase>) {
    let text = text.replace(['\u{201c}', '\u{201d}', '\u{201e}'], "\"");
    let parts: Vec<&str> = text.split('"').collect();
    // Odd parts are quoted; with an odd number of quotes the last part is an unclosed phrase.
    let open = |i: usize| i % 2 == 1 && i + 1 == parts.len();
    let mut seq: Vec<(String, bool, usize)> = Vec::new(); // (word, quoted, part)
    let mut phrases = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let quoted = i % 2 == 1;
        let toks: Vec<String> = text::tokenize(part).into_iter().map(|t| t.norm).collect();
        if quoted && toks.len() >= 2 { phrases.push(Phrase { words: toks.clone(), open: open(i) }); }
        seq.extend(toks.into_iter().map(|t| (t, quoted, i)));
    }
    let n = seq.len();
    let mut words: Vec<QWord> = Vec::new();
    for (k, (norm, quoted, part)) in seq.into_iter().enumerate() {
        let prefix = k + 1 == n && (!quoted || open(part));
        match words.iter_mut().find(|w| w.norm == norm) {
            Some(w) => { w.prefix |= prefix; w.fuzzy |= !quoted; }
            None => words.push(QWord { norm, prefix, fuzzy: !quoted }),
        }
    }
    // Quoted words are kept first; a phrase that still lost words to the cap is dropped (its kept
    // words stay as exact words) rather than enforced on candidates that never looked for it.
    words.sort_by_key(|w| w.fuzzy);
    words.truncate(MAX_WORDS);
    phrases.retain(|p: &Phrase| p.words.iter().all(|w| words.iter().any(|q| q.norm == *w)));
    (words, phrases)
}

/// How close together a document's matched query words sit, 0..=1 (1 = side by side), from its
/// best field: the smallest window holding every matched word found in that field, scaled down
/// when the field holds only some of them. `term_words`: term id → the query words it stands for.
fn closeness(seq: &[Vec<u32>; NF], term_words: &HashMap<u32, Vec<usize>>, matched: &[bool]) -> f64 {
    let m = matched.iter().filter(|&&b| b).count();
    if m < 2 { return 0.0; }
    let mut best: f64 = 0.0;
    for ids in seq {
        // (position, query word) for every token that is one of the word's matched terms.
        let mut hits: Vec<(usize, usize)> = Vec::new();
        for (pos, t) in ids.iter().enumerate() {
            if let Some(ws) = term_words.get(t) { hits.extend(ws.iter().filter(|&&i| matched[i]).map(|&i| (pos, i))); }
        }
        let mut counts = vec![0usize; matched.len()];
        for &(_, i) in &hits { counts[i] += 1; }
        let need = counts.iter().filter(|&&c| c > 0).count();
        if need < 2 { continue; }
        counts.iter_mut().for_each(|c| *c = 0);
        let (mut have, mut left, mut span) = (0, 0, usize::MAX);
        for right in 0..hits.len() {
            let i = hits[right].1;
            if counts[i] == 0 { have += 1; }
            counts[i] += 1;
            while have == need {
                span = span.min(hits[right].0 - hits[left].0 + 1);
                let j = hits[left].1;
                counts[j] -= 1;
                if counts[j] == 0 { have -= 1; }
                left += 1;
            }
        }
        // One token can stand for two query words (`mail` for `mail` and `mailbox`).
        let span = span.max(need);
        let c = (need - 1) as f64 / (m - 1) as f64 * (need - 1) as f64 / (span - 1) as f64;
        best = best.max(c);
    }
    best
}

/// Whether some field holds the phrase: per position the sorted term ids that may stand there.
fn has_phrase(seq: &[Vec<u32>; NF], phrase: &[Vec<u32>]) -> bool {
    let fits = |set: &Vec<u32>, t: &u32| if set.len() == 1 { set[0] == *t } else { set.binary_search(t).is_ok() };
    !phrase.iter().any(Vec::is_empty)
        && seq.iter().any(|ids| ids.windows(phrase.len()).any(|w| w.iter().zip(phrase).all(|(t, set)| fits(set, t))))
}

impl Engine {
    pub fn len(&self) -> usize { self.live }

    pub fn get(&self, kind: Kind, id: i64) -> Option<&DocInput> {
        self.by_ref.get(&(kind, id)).and_then(|&d| self.doc(d))
    }

    pub fn doc(&self, d: u32) -> Option<&DocInput> {
        self.docs.get(d as usize).and_then(|o| o.as_ref()).map(|d| &d.input)
    }

    /// Term ids a phrase allows at each position (an open phrase's last word: every term with that
    /// prefix); an empty position means no document can match.
    fn resolve(&self, p: &Phrase) -> Vec<Vec<u32>> {
        let n = p.words.len();
        p.words.iter().enumerate().map(|(j, w)| {
            let mut ids: Vec<u32> = if p.open && j + 1 == n {
                self.vocab.range::<str, _>((std::ops::Bound::Included(w.as_str()), std::ops::Bound::Unbounded))
                    .map(|(t, _)| t).take_while(|t| t.starts_with(w.as_str())).filter_map(|t| self.term_ids.get(t).copied()).collect()
            } else {
                self.term_ids.get(w).copied().into_iter().collect()
            };
            ids.sort_unstable();
            ids
        }).collect()
    }

    #[cfg(test)]
    pub fn vocab_len(&self) -> usize { self.vocab.len() }

    #[cfg(test)]
    pub fn has_title(&self, title: &str) -> bool { self.docs.iter().flatten().any(|d| d.input.title == title) }

    pub fn upsert(&mut self, input: DocInput) {
        self.remove(input.kind, input.id);
        let slot = match self.free.pop() { Some(s) => s, None => { self.docs.push(None); (self.docs.len() - 1) as u32 } };
        let mut lens = [0u32; NF];
        let mut seq: [Vec<u32>; NF] = Default::default();
        let mut tf: HashMap<String, [u16; NF]> = HashMap::new();
        for (f, value) in input.fields().iter().enumerate() {
            for tok in text::tokenize(value) {
                lens[f] += 1;
                let id = match self.term_ids.get(&tok.norm) {
                    Some(&id) => id,
                    None => {
                        let id = self.next_term;
                        self.next_term += 1;
                        self.term_ids.insert(tok.norm.clone(), id);
                        let grams = digit_grams(&tok.norm);
                        if !grams.is_empty() {
                            for g in grams { self.digit_grams.entry(g).or_default().push(id); }
                            self.digit_terms.insert(id, tok.norm.clone());
                        }
                        id
                    }
                };
                seq[f].push(id);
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
        self.docs[slot as usize] = Some(Doc { input, lens, terms, days, seq });
        self.live += 1;
    }

    pub fn remove(&mut self, kind: Kind, id: i64) {
        let Some(slot) = self.by_ref.remove(&(kind, id)) else { return };
        let Some(doc) = self.docs[slot as usize].take() else { return };
        for term in &doc.terms {
            if let Some(p) = self.vocab.get_mut(term) {
                p.remove(&slot);
                if p.is_empty() {
                    self.vocab.remove(term);
                    let Some(id) = self.term_ids.remove(term) else { continue };
                    if self.digit_terms.remove(&id).is_some() {
                        for g in digit_grams(term) {
                            let Some(ids) = self.digit_grams.get_mut(&g) else { continue };
                            if let Some(i) = ids.iter().position(|&x| x == id) { ids.swap_remove(i); }
                            if ids.is_empty() { self.digit_grams.remove(&g); }
                        }
                    }
                }
            }
        }
        for (f, len) in doc.lens.iter().enumerate() { self.total_len[f] -= u64::from(*len); }
        if doc.input.kind == Kind::Task { self.keys.remove(&doc.input.key.to_lowercase()); }
        self.free.push(slot);
        self.live -= 1;
    }

    /// Candidate terms for one query word: exact, prefix (last word only), digit substring (unquoted
    /// words only) and fuzzy (not for numbers).
    fn expand<'a>(&'a self, word: &str, prefix: bool, substring: bool, fuzzy: bool) -> Vec<Expansion<'a>> {
        let mut out: Vec<Expansion<'a>> = Vec::new();
        if let Some((t, _)) = self.vocab.get_key_value(word) { out.push(Expansion { term: t, typos: 0, weight: 1.0 }); }
        let wlen = word.chars().count();
        let digits = word.bytes().all(|b| b.is_ascii_digit());
        if prefix {
            let mut prefixed: Vec<&'a String> = self.vocab.range::<str, _>((std::ops::Bound::Excluded(word), std::ops::Bound::Unbounded))
                .map(|(t, _)| t).take_while(|t| t.starts_with(word)).take(4096).collect();
            prefixed.sort_by_key(|t| t.len());
            for t in prefixed.into_iter().take(MAX_PREFIX_TERMS) {
                let ratio = wlen as f64 / t.chars().count().max(1) as f64;
                out.push(Expansion { term: t, typos: 0, weight: 0.55 + 0.35 * ratio });
            }
        }
        if substring && wlen >= SUBSTRING_MIN_DIGITS && digits {
            // Every candidate holds all of the word's trigrams: walk the shortest list, confirm with `contains`.
            let lists: Option<Vec<&Vec<u32>>> = digit_grams(word).into_iter().map(|g| self.digit_grams.get(&g)).collect();
            if let Some(shortest) = lists.and_then(|l| l.into_iter().min_by_key(|l| l.len())) {
                // Skip only the prefix terms actually taken: those past `MAX_PREFIX_TERMS` are still substrings.
                let taken: HashSet<&str> = out.iter().map(|e| e.term).collect();
                let mut found: Vec<(usize, &'a String)> = shortest.iter()
                    .filter_map(|id| self.digit_terms.get(id))
                    .filter(|t| t.as_str() != word && !(prefix && t.starts_with(word) && taken.contains(t.as_str())) && (wlen == 3 || t.contains(word)))
                    .filter_map(|t| self.vocab.get_key_value(t).map(|(t, p)| (p.len(), t)))
                    .collect();
                found.sort_unstable_by_key(|&(docs, t)| (docs, t.len(), t.as_str()));
                let mut budget = SUBSTRING_MAX_DOCS;
                for (docs, t) in found {
                    if docs > budget { break; }
                    budget -= docs;
                    // Below a prefix match of the same length: the start of a word is the likelier intent.
                    out.push(Expansion { term: t, typos: 0, weight: 0.45 + 0.35 * wlen as f64 / t.chars().count() as f64 });
                }
            }
        }
        // Numbers get no typos: `1500` is not `1501` or `2500`.
        let max = if fuzzy && !digits { max_typos(wlen) } else { 0 };
        if max == 0 { return out; }
        let seen: HashSet<&str> = out.iter().map(|e| e.term).collect();
        let w: Vec<char> = word.chars().collect();
        let mut fuzzy_hits = Vec::new();
        for term in self.vocab.keys() {
            let tlen = term.len(); // bytes ≥ chars: cheap lower-bound pruning
            if tlen + max < wlen || (!prefix && tlen > (wlen + max) * 4) { continue; }
            let t: Vec<char> = term.chars().collect();
            // People rarely get the first letter wrong, so a typo there costs two (`gmail` ≠ `mail`).
            let lead = usize::from(w.first() != t.first());
            let budget = max - lead;
            let mut best = bounded_levenshtein(&w, &t, budget);
            if prefix {
                // Typo in a word still being typed: compare with the term's prefixes too.
                for l in wlen.saturating_sub(budget).max(1)..=(wlen + budget).min(t.len()) {
                    if let Some(d) = bounded_levenshtein(&w, &t[..l], budget) { best = Some(best.map_or(d, |b| b.min(d))); }
                }
            }
            // `seen` (exact / prefix / substring terms) is checked last: hashing every term is the costly part.
            if let Some(d) = best.map(|d| d + lead).filter(|d| *d > 0 && !seen.contains(term.as_str())) {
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
        let (words, phrases) = parse_query(&q.text);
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
            let mut term_words: HashMap<u32, Vec<usize>> = HashMap::new();
            for (i, word) in words.iter().enumerate() {
                for e in self.expand(&word.norm, word.prefix, word.fuzzy, q.fuzzy && word.fuzzy) {
                    res.terms.insert(e.term.to_string());
                    let ws = term_words.entry(self.term_ids[e.term]).or_default();
                    if !ws.contains(&i) { ws.push(i); }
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
            // (doc, score, typos, matched-word count, which words matched)
            let mut found: Vec<(u32, f64, u32, u32, Vec<bool>)> = Vec::new();
            for (slot, per_word) in acc {
                let Some(doc) = self.docs[slot as usize].as_ref() else { continue };
                if !visible(&doc.input) { continue; }
                let mask: Vec<bool> = per_word.iter().map(Option::is_some).collect();
                let matched = mask.iter().filter(|&&b| b).count() as u32;
                let score: f64 = per_word.iter().flatten().map(|(s, _)| s).sum();
                let typos: u32 = per_word.iter().flatten().map(|(_, t)| u32::from(*t)).sum();
                let factor = if doc.input.kind == Kind::Comment { COMMENT_FACTOR } else { 1.0 };
                let recency = 1.0 / (1.0 + (today - doc.days).max(0) as f64 / 30.0);
                found.push((slot, score * factor * (1.0 + 0.15 * recency), typos, matched, mask));
            }
            // Meilisearch-like: documents matching every word; when none do, the best partial ones.
            // Quoted phrases are never relaxed. Documents whose words sit close together rank higher.
            let mut levels: Vec<u32> = found.iter().map(|f| f.3).collect();
            levels.sort_unstable_by(|a, b| b.cmp(a));
            levels.dedup();
            let phrases: Vec<Vec<Vec<u32>>> = phrases.iter().map(|p| self.resolve(p)).collect();
            let seq = |slot: u32| self.docs[slot as usize].as_ref().map(|d| &d.seq);
            for level in levels {
                let mut entries: Vec<&(u32, f64, u32, u32, Vec<bool>)> = found.iter()
                    .filter(|f| f.3 == level)
                    .filter(|f| seq(f.0).is_some_and(|s| phrases.iter().all(|p| has_phrase(s, p))))
                    .collect();
                if level >= 2 {
                    // Only the PROXIMITY_TOP best get the proximity boost; the boost only raises scores,
                    // so the rest stay behind them, in plain score order.
                    if entries.len() > PROXIMITY_TOP {
                        entries.select_nth_unstable_by(PROXIMITY_TOP, |a, b| a.2.cmp(&b.2).then(b.1.total_cmp(&a.1)));
                    }
                    for (k, &&(slot, score, typos, matched, ref mask)) in entries.iter().enumerate() {
                        let close = match seq(slot) { Some(s) if k < PROXIMITY_TOP => closeness(s, &term_words, mask), _ => 0.0 };
                        candidates.push((slot, score * (1.0 + PROXIMITY_BOOST * close), typos, matched));
                    }
                } else {
                    candidates.extend(entries.iter().map(|f| (f.0, f.1, f.2, f.3)));
                }
                if !candidates.is_empty() { break; }
            }
            // A task key (`WR-12`) jumps straight to that task; a leading number (`105`, `105 login`) is
            // usually a task number too, so the tasks numbered 105 (any project) go first.
            let text = q.text.trim().trim_matches(['"', '\u{201c}', '\u{201d}', '\u{201e}']).to_lowercase();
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
            .map(|(doc, _, typos, _)| Hit { doc, typos }).collect();
        res
    }
}

/// The distinct digit trigrams of `term`'s runs of digits (`ord12345` → 123, 234, 345).
fn digit_grams(term: &str) -> Vec<u16> {
    let mut grams: Vec<u16> = term.as_bytes().windows(3)
        .filter(|w| w.iter().all(u8::is_ascii_digit))
        .map(|w| w.iter().fold(0u16, |n, d| n * 10 + u16::from(d - b'0')))
        .collect();
    grams.sort_unstable();
    grams.dedup();
    grams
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
    let hits: Vec<(usize, String)> = text::tokenize(text).into_iter().filter(|t| terms.contains(&t.norm)).map(|t| (t.start, t.norm)).collect();
    let span = width * 2; // bytes, generous for non-ASCII
    let mut anchor = 0;
    if !hits.is_empty() {
        // The window with the most different matched words (then the most matches), so a phrase
        // wins over a pile of repeats of one common word.
        let mut best = ((0, 0), 0);
        for (i, (h, _)) in hits.iter().enumerate() {
            let window: Vec<&str> = hits[i..].iter().take_while(|(x, _)| x - h < span / 2).map(|(_, n)| n.as_str()).collect();
            let distinct = window.iter().collect::<HashSet<_>>().len();
            if (distinct, window.len()) > best.0 { best = ((distinct, window.len()), *h); }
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
    fn task_number_beats_digit_substrings() {
        // From 3 digits on a number also matches by prefix and inside other numbers: none of those
        // (nor title, note or comment mentions) may outrank the tasks numbered exactly that.
        let mut e = Engine::default();
        e.upsert(doc(Kind::Task, 678, "Unrelated", ""));
        e.upsert(DocInput { key: "HOME-678".into(), project_id: Some(2), ..doc(Kind::Task, 900, "Garden", "") });
        e.upsert(doc(Kind::Task, 1, "Order 678 tiles 678", "678 678 678"));
        e.upsert(doc(Kind::Task, 2, "Login bug", "Branch: ASANA-12345678"));
        e.upsert(doc(Kind::Task, 6781, "Prefix", ""));
        e.upsert(doc(Kind::Task, 3, "Build", "678123456 ORD99678"));
        e.upsert(doc(Kind::Note, 4, "678", "678 678"));
        e.upsert(doc(Kind::Comment, 5, "", "see 678 678 678"));
        let mut exact = q("678");
        exact.fuzzy = false;
        for query in [q("678"), q(r#""678""#), exact] {
            let r = ids(&e, &e.search(&query, &all, false));
            assert_eq!(r[..2].iter().copied().collect::<HashSet<_>>(), HashSet::from([678, 900]), "{}: {r:?}", query.text);
            assert!(r.contains(&1), "{}: {r:?}", query.text);
        }
        assert_eq!(ids(&e, &e.search(&q("WR-678"), &all, false))[0], 678);
        assert_eq!(ids(&e, &e.search(&q("home-678"), &all, false)), [900]);
        // Part of a task number is no task number: `781` finds WR-6781 by substring, not pinned.
        assert_eq!(ids(&e, &e.search(&q("781"), &all, false)), [6781, 3]);
        // Long numbers, and with a further word.
        e.upsert(doc(Kind::Task, 12345, "Login form", ""));
        e.upsert(doc(Kind::Task, 7, "Login 12345 login", "ref 12345, 912345 and 123456"));
        assert_eq!(ids(&e, &e.search(&q("12345"), &all, false))[0], 12345);
        assert_eq!(ids(&e, &e.search(&q("12345 login"), &all, false))[0], 12345);
    }

    #[test]
    fn digits_match_inside_numbers() {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Task, 1, "Login bug", "Branch: ASANA-12345678"));
        e.upsert(doc(Kind::Task, 2, "Invoice", "Total €1500, order ORD99123"));
        e.upsert(doc(Kind::Task, 3, "Order 678 tiles", ""));
        e.upsert(doc(Kind::Task, 4, "Prefix", "build 678123456"));
        // End, middle, and digits glued to letters; exact first, then prefix, then substring.
        assert_eq!(ids(&e, &e.search(&q("678"), &all, false)), [3, 4, 1]);
        assert_eq!(ids(&e, &e.search(&q("4567"), &all, false)), [1]);
        assert_eq!(ids(&e, &e.search(&q("9912"), &all, false)), [2]);
        assert_eq!(ids(&e, &e.search(&q("5678 login"), &all, false)), [1], "on any word, not just the last");
        let mut r = ids(&e, &e.search(&q("123"), &all, false));
        r.sort();
        assert_eq!(r, [1, 2, 4]);
        // Two digits are too few; quotes mean exact; typos off keeps it (not a typo).
        assert_eq!(e.search(&q("78"), &all, false).total, 0);
        assert_eq!(ids(&e, &e.search(&q(r#""678""#), &all, false)), [3]);
        let mut exact = q("4567");
        exact.fuzzy = false;
        let r = e.search(&exact, &all, false);
        assert_eq!(ids(&e, &r), [1]);
        assert!(r.terms.contains("12345678"), "the whole number is highlighted");
        // The index follows the vocabulary.
        e.upsert(doc(Kind::Task, 1, "Login bug", "Branch: ASANA-99990000"));
        assert_eq!(e.search(&q("4567"), &all, false).total, 0);
        assert_eq!(ids(&e, &e.search(&q("9900"), &all, false)), [1]);
        e.remove(Kind::Task, 1);
        assert!(!e.digit_terms.values().any(|t| t.contains("9999")));
        assert!(e.digit_grams.values().flatten().all(|id| e.digit_terms.contains_key(id)));
        assert_eq!(e.digit_grams.values().map(Vec::len).sum::<usize>(), 2 + 3 + 1 + 7, "1500, ord99123, 678, 678123456");
    }

    #[test]
    fn digit_substrings_cover_prefix_terms_past_the_cap() {
        // More numbers start with `123` than prefix expansion takes: the rest are still substrings,
        // not dropped while a number merely holding `123` in the middle is found.
        let mut e = Engine::default();
        for i in 0..100 { e.upsert(doc(Kind::Task, i, "Order", &format!("{}", 1_230_000 + i))); }
        e.upsert(doc(Kind::Task, 500, "Other", "9912399"));
        let mut all_hits = q("123");
        all_hits.limit = 200;
        let r = ids(&e, &e.search(&all_hits, &all, false));
        assert_eq!(r.len(), 101);
        assert!(r.contains(&99) && r.contains(&500));
    }

    #[test]
    fn digit_substring_weight_counts_chars() {
        // Term length in chars, like the prefix weight: `яяя1234` (7 chars, 10 bytes) is the closer fit.
        let mut e = Engine::default();
        e.upsert(doc(Kind::Task, 1, "Code", "abcde1234"));
        e.upsert(doc(Kind::Task, 2, "Code", "яяя1234"));
        assert_eq!(ids(&e, &e.search(&q("1234"), &all, false)), [2, 1]);
    }

    #[test]
    fn numbers_get_no_typos() {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Task, 1, "Quote", "€1500 for 12345678"));
        e.upsert(doc(Kind::Task, 2, "Plumbing 2026", ""));
        assert_eq!(e.search(&q("1501"), &all, false).total, 0);
        assert_eq!(e.search(&q("12345679"), &all, false).total, 0);
        assert_eq!(e.search(&q("2025"), &all, false).total, 0);
        // Words with letters keep theirs.
        assert_eq!(ids(&e, &e.search(&q("plumbng"), &all, false)), [2]);
    }

    #[test]
    fn digit_substrings_take_rare_numbers_first() {
        // `500` inside an identifier is found; inside an amount on 300 documents it is not (budget).
        let mut e = Engine::default();
        for i in 0..300 { e.upsert(doc(Kind::Task, i, "Quote", "€1500")); }
        e.upsert(doc(Kind::Task, 1000, "Invoice", "INV-881500"));
        assert_eq!(ids(&e, &e.search(&q("500"), &all, false)), [1000]);
        // Few documents: every number holding it counts.
        e.upsert(doc(Kind::Task, 1001, "Budget", "€2500"));
        assert_eq!(e.search(&q("500"), &all, false).total, 2);
    }

    #[test]
    fn partial_matches_only_when_nothing_matches_all_words() {
        let e = sample();
        let r = e.search(&q("kitchen zebra"), &all, false);
        assert_eq!(ids(&e, &r), [1]);
    }

    #[test]
    fn query_parsing() {
        let (w, p) = parse_query(r#"fix "direct vanuit Gmail" sink"#);
        assert_eq!(w.iter().map(|w| (w.norm.as_str(), w.prefix, w.fuzzy)).collect::<Vec<_>>(),
            [("direct", false, false), ("vanuit", false, false), ("gmail", false, false), ("fix", false, true), ("sink", true, true)]);
        assert_eq!(p, [Phrase { words: vec!["direct".into(), "vanuit".into(), "gmail".into()], open: false }]);
        // Unclosed quote while typing: the last word is a prefix; curly quotes count.
        let (w, p) = parse_query("\u{201c}direct van");
        assert!(w[1].prefix && !w[1].fuzzy);
        assert!(p[0].open);
        // A closed quote ends prefix matching; one quoted word is just an exact word.
        let (w, p) = parse_query(r#""plumb""#);
        assert!(!w[0].prefix && !w[0].fuzzy && p.is_empty());
        // Opening a new quote doesn't reopen the closed one before it.
        let (w, _) = parse_query(r#""plumb" ""#);
        assert!(!w[0].prefix);
        let (w, p) = parse_query(r#""direct vanuit" ""#);
        assert!(!w[1].prefix && !p[0].open);
        // Repeated words merge: loose anywhere = fuzzy; quoted words survive the word cap first.
        let (w, p) = parse_query(r#"gmail "direct gmail""#);
        assert_eq!(w.iter().map(|w| (w.norm.as_str(), w.fuzzy)).collect::<Vec<_>>(), [("direct", false), ("gmail", true)]);
        assert_eq!(p.len(), 1);
        let (w, p) = parse_query(r#"a1 b1 c1 d1 e1 f1 g1 h1 i1 j1 "direct vanuit""#);
        assert_eq!(w.len(), MAX_WORDS);
        assert!(w[..2].iter().all(|w| !w.fuzzy) && p.len() == 1);
        // A phrase longer than the cap is dropped instead of enforced half-looked-up.
        let long = format!("\"{}\"", (0..12).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" "));
        assert!(parse_query(&long).1.is_empty());
        for junk in ["\"", "\"\"", "\" \"", "\u{201c}", "\"\"\"", "\u{201e}\u{201c}", "\"-\""] {
            let (w, p) = parse_query(junk);
            assert!(w.is_empty() && p.is_empty(), "{junk}");
        }
    }

    #[test]
    fn quoted_phrase_must_match_in_order() {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Note, 1, "FAQ", "Wat als een agent direct vanuit Gmail antwoordt?"));
        e.upsert(doc(Kind::Note, 2, "Gmail", "Direct mailen vanuit de app"));
        e.upsert(doc(Kind::Note, 3, "Other", "vanuit direct gmail"));
        assert_eq!(ids(&e, &e.search(&q(r#""direct vanuit gmail""#), &all, false)), [1]);
        assert_eq!(ids(&e, &e.search(&q(r#""direct vanuit gm"#), &all, false)), [1], "open quote: prefix");
        assert_eq!(e.search(&q(r#""direct vanuit gmial""#), &all, false).total, 0, "no typos inside quotes");
        // No partial fallback for phrases, while loose words next to them still fall back.
        assert_eq!(e.search(&q(r#""gmail direct""#), &all, false).total, 0);
        assert_eq!(ids(&e, &e.search(&q(r#""agent direct" zebra"#), &all, false)), [1]);
    }

    #[test]
    fn phrase_edge_cases() {
        let mut e = Engine::default();
        e.upsert(DocInput { tags: vec!["direct".into(), "vanuit".into()], ..doc(Kind::Note, 1, "Mail direct", "vanuit huis") });
        e.upsert(doc(Kind::Note, 2, "Direct vanuit Gmail", ""));
        e.upsert(doc(Kind::Note, 3, "Zebra", "direct agent zebra"));
        e.upsert(doc(Kind::Note, 4, "Agent", "agent direct"));
        e.upsert(doc(Kind::Note, 5, "Plumbing", ""));
        // Fields are separate: title "… direct" + body "vanuit …" is no phrase; tags and titles count.
        assert_eq!(ids(&e, &e.search(&q(r#""mail direct vanuit""#), &all, false)), Vec::<i64>::new());
        let mut r = ids(&e, &e.search(&q(r#""direct vanuit""#), &all, false));
        r.sort();
        assert_eq!(r, [1, 2]);
        // The top level (all words) has no phrase match: fall back to the level that has one.
        assert_eq!(ids(&e, &e.search(&q(r#""agent direct" zebra"#), &all, false)), [4]);
        // A quoted single word is exact, even with fuzzy on; a closed quote is no prefix.
        assert_eq!(e.search(&q(r#""plumbng""#), &all, false).total, 0);
        assert_eq!(e.search(&q("plumbng"), &all, false).total, 1);
        assert_eq!(e.search(&q(r#""plumb" ""#), &all, false).total, 0);
        // Many loose words before the phrase: it is still looked up.
        let r = e.search(&q(r#"a1 b1 c1 d1 e1 f1 g1 h1 i1 j1 "direct vanuit gmail""#), &all, false);
        assert_eq!(ids(&e, &r), [2]);
        // Quote-only queries: nothing, no panic; with filters they still browse.
        for junk in ["\"", "\"\"", "\" \"", "\u{201c}", "\"-\""] {
            assert_eq!(e.search(&q(junk), &all, false).total, 0, "{junk}");
            assert_eq!(e.search(&q(junk), &all, true).total, 5, "{junk}");
        }
        // Hidden documents are neither returned nor counted.
        let r = e.search(&q(r#""direct vanuit""#), &|d: &DocInput| d.id != 2, false);
        assert_eq!((ids(&e, &r), r.counts.get("note")), (vec![1], Some(&1)));
    }

    #[test]
    fn quoted_task_key_still_pins() {
        let mut e = sample();
        for i in 20..30 { e.upsert(doc(Kind::Task, i, &format!("WR {i} wr 12"), "wr 12 wr 12")); }
        for text in ["WR-12", "\"WR-12\"", "\u{201c}WR-12\u{201d}"] {
            assert_eq!(ids(&e, &e.search(&q(text), &all, false))[0], 12, "{text}");
        }
    }

    #[test]
    fn words_close_together_rank_first() {
        let mut e = Engine::default();
        let filler = "lorem ipsum ".repeat(40);
        e.upsert(doc(Kind::Note, 1, "Direct", &format!("gmail {filler} vanuit {filler}")));
        e.upsert(doc(Kind::Note, 2, "Notes", &format!("{filler} een agent antwoordt direct vanuit Gmail {filler}")));
        e.upsert(doc(Kind::Note, 3, "Plan", &format!("direct {filler} vanuit {filler} gmail")));
        assert_eq!(ids(&e, &e.search(&q("direct vanuit gmail"), &all, false)), [2, 1, 3]);
        // The snippet shows the phrase, not the first lone match.
        let r = e.search(&q("direct vanuit gmail"), &all, false);
        let snip: String = snippet(&e.doc(r.hits[0].doc).unwrap().body, &r.terms, 80).iter().map(|s| s.text.as_str()).collect();
        assert!(snip.contains("direct vanuit Gmail"), "{snip}");
        // Fewer typos still win over closeness.
        let mut e = Engine::default();
        e.upsert(doc(Kind::Note, 1, "Near", "plumbng leak"));
        e.upsert(doc(Kind::Note, 2, "Far", &format!("plumbing {filler} leak")));
        assert_eq!(ids(&e, &e.search(&q("plumbing leak"), &all, false)), [2, 1]);
    }

    #[test]
    fn closeness_scoring() {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Note, 1, "x", "mail mailbox"));
        e.upsert(DocInput { title: "alpha".into(), ..doc(Kind::Note, 2, "", "beta gamma") });
        e.upsert(DocInput { title: "alpha".into(), ..doc(Kind::Note, 3, "", "beta") });
        e.upsert(doc(Kind::Note, 4, "", "alpha x beta x x x gamma"));
        let close = |id: i64, words: &[(&str, &[usize])], matched: &[bool]| {
            let tw: HashMap<u32, Vec<usize>> = words.iter().map(|(t, ws)| (e.term_ids[*t], ws.to_vec())).collect();
            closeness(&e.docs[e.by_ref[&(Kind::Note, id)] as usize].as_ref().unwrap().seq, &tw, matched)
        };
        assert_eq!(close(1, &[("mail", &[0]), ("mailbox", &[0])], &[true]), 0.0, "one word: no proximity");
        // One token standing for two words never goes past 1.
        assert_eq!(close(1, &[("mail", &[0, 1]), ("mailbox", &[1])], &[true, true]), 1.0);
        // Per field, not across fields; a field with only some of the words counts less.
        let abc: &[(&str, &[usize])] = &[("alpha", &[0]), ("beta", &[1]), ("gamma", &[2])];
        assert_eq!(close(2, abc, &[true, true, true]), 0.5);
        assert_eq!(close(3, abc, &[true, true, false]), 0.0);
        assert_eq!(close(4, abc, &[true, true, true]), 2.0 / 6.0);
    }

    #[test]
    fn term_ids_follow_the_vocabulary() {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Note, 1, "Direct vanuit Gmail", ""));
        e.upsert(doc(Kind::Note, 1, "Something else", ""));
        assert!(!e.term_ids.contains_key("gmail"), "dropped with its last posting");
        assert_eq!(e.term_ids.len(), e.vocab.len());
        e.upsert(doc(Kind::Note, 2, "Gmail direct vanuit", ""));
        assert_eq!(ids(&e, &e.search(&q(r#""gmail direct""#), &all, false)), [2]);
        assert_eq!(e.search(&q(r#""direct vanuit gmail""#), &all, false).total, 0);
    }

    #[test]
    fn proximity_only_for_the_top_documents() {
        // Past the cut a document keeps its plain score, even with the words side by side: it stays
        // behind the boosted top (common-word queries matching every note stay cheap).
        let mut e = Engine::default();
        let filler = "lorem ".repeat(30);
        for i in 0..(PROXIMITY_TOP as i64 + 50) { e.upsert(doc(Kind::Note, i, "x", &format!("alpha {filler} beta"))); }
        e.upsert(doc(Kind::Note, 9999, "x", &format!("{filler} alpha beta {filler}")));
        let r = e.search(&q("alpha beta"), &all, false);
        assert_eq!(r.total, PROXIMITY_TOP + 51);
        let mut all_hits = q("alpha beta");
        all_hits.limit = 300;
        assert_eq!(*ids(&e, &e.search(&all_hits, &all, false)).last().unwrap(), 9999);
        // Within the cut it is lifted to the top.
        for i in 100..(PROXIMITY_TOP as i64 + 50) { e.remove(Kind::Note, i); }
        assert_eq!(ids(&e, &e.search(&q("alpha beta"), &all, false))[0], 9999);
    }

    #[test]
    fn first_letter_typo_costs_two() {
        let mut e = Engine::default();
        e.upsert(doc(Kind::Note, 1, "Mailboxen", "mail"));
        e.upsert(doc(Kind::Note, 2, "Gmail", ""));
        assert_eq!(ids(&e, &e.search(&q("gmail"), &all, false)), [2]);
        assert_eq!(ids(&e, &e.search(&q("gmsil"), &all, false)), [2], "later typos still match");
        // Long words (2 typos allowed) still forgive the first letter.
        e.upsert(doc(Kind::Note, 3, "Plumbing", ""));
        assert_eq!(ids(&e, &e.search(&q("blumbing"), &all, false)), [3]);
        assert_eq!(e.search(&q("blumbinh"), &all, false).total, 0, "first letter + one more = 3 typos");
        // Prefix path too: `gmai` is no typo-start of `mailbox`.
        e.upsert(doc(Kind::Note, 4, "Mailbox", ""));
        assert!(!ids(&e, &e.search(&q("gmai"), &all, false)).contains(&4));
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
        // Different words beat repeats of one word; multibyte text is cut on char boundaries.
        let terms: HashSet<String> = ["een".to_string(), "gmail".to_string(), "ete".to_string()].into();
        let text = format!("een een een een een {} été gmail een {}", "word ".repeat(60), "tail ".repeat(60));
        let snip: String = snippet(&text, &terms, 40).iter().map(|s| s.text.as_str()).collect();
        assert!(snip.contains("été gmail"), "{snip}");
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
