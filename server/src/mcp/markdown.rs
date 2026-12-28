//! Markdown ⇄ TipTap JSON for the MCP tools (docs/NOTES_SPEC.md §1 schema).
//!
//! * `to_doc` parses CommonMark + GFM strikethrough / task lists / tables (pulldown-cmark) into a
//!   TipTap document string: headings (levels clamped to 1–3), paragraphs, bold / italic / strike /
//!   code marks, links (http/https/mailto only — anything else stays plain text), bullet / ordered
//!   lists, `- [ ]` / `- [x]` task lists (`taskList`/`taskItem`, so checklist progress works),
//!   blockquotes, code blocks, horizontal rules, hard breaks (a single newline inside a paragraph
//!   is kept as a line break) and, with `tables`, GFM tables (notes only). `#tags` and `@names`
//!   stay plain text; raw HTML is kept as literal text; images become plain links.
//! * `to_markdown` renders a stored TipTap string (or legacy plain text) back to Markdown;
//!   mentions come out as `@Name`, file chips / images as links.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_json::{json, Map, Value};

use crate::security::safe_url;

// ---------------------------------------------------------------------------------------------
// Markdown → TipTap
// ---------------------------------------------------------------------------------------------

/// Deepest block nesting kept; the content of anything deeper goes into the last kept block. JSON
/// is written and read recursively: thousands of `>` in a row would overflow the stack (and take
/// the server down), and serde_json refuses to read back more than 128 levels (2 per block).
const MAX_DEPTH: usize = 40;

/// Markdown → TipTap JSON string (`""` for blank input). `tables`: allow GFM tables (the notes
/// schema has them, task descriptions and comments don't — there they stay text).
pub fn to_doc(markdown: &str, tables: bool) -> String {
    let content = to_blocks(markdown, tables);
    if content.is_empty() { return String::new(); }
    json!({"type": "doc", "content": content}).to_string()
}

/// The top-level blocks of `markdown` (used to append to an existing document).
pub fn to_blocks(markdown: &str, tables: bool) -> Vec<Value> {
    if markdown.trim().is_empty() { return Vec::new(); }
    let mut options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    if tables { options |= Options::ENABLE_TABLES; }
    let mut b = Builder { stack: vec![node("doc")], too_deep: 0, marks: Vec::new(), repeated: Vec::new(), links: Vec::new(), in_code: false, in_head: false };
    for event in Parser::new_ext(markdown, options) { b.event(event); }
    while b.stack.len() > 1 { b.close(); }
    let doc = b.stack.pop().unwrap_or_else(|| node("doc"));
    doc.get("content").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn node(kind: &str) -> Value { json!({"type": kind}) }
fn kind(v: &Value) -> &str { v.get("type").and_then(Value::as_str).unwrap_or_default() }
fn children(v: &Value) -> &[Value] { v.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) }
fn push_child(parent: &mut Value, child: Value) {
    let obj = parent.as_object_mut().expect("node object");
    obj.entry("content").or_insert_with(|| Value::Array(Vec::new())).as_array_mut().expect("content array").push(child);
}
/// Containers whose inline content must be wrapped in a paragraph.
fn is_container(k: &str) -> bool { matches!(k, "doc" | "listItem" | "taskItem" | "blockquote" | "tableCell" | "tableHeader") }

struct Builder {
    /// Open nodes, innermost last (the bottom is the doc).
    stack: Vec<Value>,
    /// Open containers left out because of `MAX_DEPTH`.
    too_deep: usize,
    /// Active inline marks (bold/italic/strike), outermost first, each once.
    marks: Vec<Value>,
    /// Per open emphasis: whether its mark was active already (`*a *b* c*`).
    repeated: Vec<bool>,
    /// Open links: `Some(mark)` for a safe href, `None` for a dropped one.
    links: Vec<Option<Value>>,
    in_code: bool,
    in_head: bool,
}

impl Builder {
    fn top(&mut self) -> &mut Value { self.stack.last_mut().expect("doc on the stack") }
    fn top_kind(&self) -> &str { self.stack.last().map(kind).unwrap_or_default() }

    fn open(&mut self, v: Value) { self.close_implicit(); self.stack.push(v); }

    /// Pops the innermost node into its parent, fixing it up to satisfy the schema.
    fn close(&mut self) {
        let Some(mut done) = self.stack.pop() else { return };
        match kind(&done).to_string().as_str() {
            "listItem" | "taskItem" | "tableCell" | "tableHeader" => {
                // `paragraph block*` / `block+`: must start with a paragraph.
                if children(&done).first().map(kind) != Some("paragraph") {
                    let mut items = children(&done).to_vec();
                    items.insert(0, node("paragraph"));
                    done["content"] = Value::Array(items);
                }
            }
            "blockquote" => { if children(&done).is_empty() { push_child(&mut done, node("paragraph")); } }
            "bulletList" | "orderedList" => {
                if children(&done).is_empty() { return; }
                // A list with any `[ ]` item becomes a task list (every item a taskItem).
                if children(&done).iter().any(|c| kind(c) == "taskItem") {
                    let items: Vec<Value> = children(&done).iter().map(|c| {
                        let mut c = c.clone();
                        if kind(&c) == "listItem" { c["type"] = json!("taskItem"); c["attrs"] = json!({"checked": false}); }
                        c
                    }).collect();
                    done = json!({"type": "taskList", "content": items});
                }
            }
            "codeBlock" => {
                // The fence's final newline is not part of the code.
                let text = children(&done).iter().filter_map(|t| t.get("text").and_then(Value::as_str)).collect::<String>();
                let text = text.strip_suffix('\n').unwrap_or(&text).to_string();
                done.as_object_mut().expect("node").remove("content");
                if !text.is_empty() { done["content"] = json!([{"type": "text", "text": text}]); }
            }
            "tableRow" | "table" if children(&done).is_empty() => return,
            _ => {}
        }
        if let Some(parent) = self.stack.last_mut() { push_child(parent, done); }
    }

    /// Closes an implicit paragraph (inline content directly inside a list item) before a block.
    fn close_implicit(&mut self) {
        if self.top_kind() == "paragraph" && self.stack.last().and_then(|p| p.get("implicit")).is_some() {
            if let Some(p) = self.stack.last_mut().and_then(Value::as_object_mut) { p.remove("implicit"); }
            self.close();
        }
    }

    /// Makes sure inline content has a textblock to go into.
    fn ensure_inline(&mut self) {
        if is_container(self.top_kind()) { self.stack.push(json!({"type": "paragraph", "implicit": true})); }
    }

    fn marks_for(&self, code: bool) -> Vec<Value> {
        let mut marks = Vec::new();
        if code {
            marks.push(json!({"type": "code"})); // `code` excludes every other mark in TipTap
            return marks;
        }
        marks.extend(self.marks.iter().cloned());
        if let Some(Some(link)) = self.links.iter().rev().find(|l| l.is_some()) { marks.push(link.clone()); }
        marks
    }

    fn text(&mut self, text: &str, code: bool) {
        if text.is_empty() { return; }
        if self.in_code {
            self.top_push(json!({"type": "text", "text": text}));
            return;
        }
        self.ensure_inline();
        let marks = self.marks_for(code);
        let mut t = json!({"type": "text", "text": text});
        if !marks.is_empty() { t["marks"] = Value::Array(marks); }
        self.top_push(t);
    }
    /// Appends inline content; adjacent text with the same marks is merged into one text node.
    fn top_push(&mut self, v: Value) {
        let top = self.top();
        if kind(&v) == "text" {
            if let Some(last) = top.get_mut("content").and_then(Value::as_array_mut).and_then(|c| c.last_mut()) {
                if kind(last) == "text" && last.get("marks") == v.get("marks") {
                    let merged = format!("{}{}", last["text"].as_str().unwrap_or_default(), v["text"].as_str().unwrap_or_default());
                    last["text"] = json!(merged);
                    return;
                }
            }
        }
        push_child(top, v);
    }

    fn hard_break(&mut self) {
        if self.in_code { return; }
        self.ensure_inline();
        self.top_push(node("hardBreak"));
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.text(&t, false),
            Event::Code(t) => self.text(&t, true),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.text(&t, true),
            Event::Html(t) | Event::InlineHtml(t) => {
                // Raw HTML is never interpreted: keep it as literal text (without the block's final newline).
                self.text(t.trim_end_matches('\n'), false)
            }
            Event::FootnoteReference(t) => self.text(&format!("[^{t}]"), false),
            Event::SoftBreak | Event::HardBreak => self.hard_break(),
            Event::Rule => { self.open(node("horizontalRule")); self.close(); }
            Event::TaskListMarker(checked) => {
                // Converts the enclosing list item into a task item.
                self.close_implicit();
                if let Some(item) = self.stack.iter_mut().rev().find(|n| kind(n) == "listItem") {
                    item["type"] = json!("taskItem");
                    item["attrs"] = json!({"checked": checked});
                }
            }
        }
    }

    fn mark(&mut self, kind: &str) {
        let mark = json!({"type": kind});
        let active = self.marks.contains(&mark);
        self.repeated.push(active);
        if !active { self.marks.push(mark); }
    }

    fn start(&mut self, tag: Tag) {
        let nests = matches!(tag, Tag::BlockQuote(_) | Tag::List(_) | Tag::Item | Tag::Table(_) | Tag::TableHead | Tag::TableRow | Tag::TableCell);
        if nests && (self.too_deep > 0 || self.stack.len() >= MAX_DEPTH) { self.too_deep += 1; return; }
        match tag {
            Tag::Paragraph => { self.close_implicit(); self.ensure_block_parent(); self.stack.push(node("paragraph")); }
            Tag::Heading { level, .. } => {
                self.close_implicit();
                self.ensure_block_parent();
                let level = (level as usize).clamp(1, 3);
                self.stack.push(json!({"type": "heading", "attrs": {"level": level}}));
            }
            Tag::BlockQuote(_) => self.open(node("blockquote")),
            Tag::CodeBlock(k) => {
                let language = match k { CodeBlockKind::Fenced(lang) => lang.split_whitespace().next().unwrap_or_default().chars().take(32).collect::<String>(), CodeBlockKind::Indented => String::new() };
                let language = if language.is_empty() { Value::Null } else { json!(language) };
                self.open(json!({"type": "codeBlock", "attrs": {"language": language}}));
                self.in_code = true;
            }
            Tag::List(Some(start)) => self.open(json!({"type": "orderedList", "attrs": {"start": start.min(1_000_000)}})),
            Tag::List(None) => self.open(node("bulletList")),
            Tag::Item => self.open(node("listItem")),
            Tag::Emphasis => self.mark("italic"),
            Tag::Strong => self.mark("bold"),
            Tag::Strikethrough => self.mark("strike"),
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                let href = dest_url.trim();
                self.links.push(safe_url(href).then(|| json!({"type": "link", "attrs": {"href": href, "target": "_blank", "rel": "noopener noreferrer nofollow", "class": null}})));
            }
            Tag::Table(_) => self.open(node("table")),
            Tag::TableHead => { self.in_head = true; self.open(node("tableRow")); }
            Tag::TableRow => self.open(node("tableRow")),
            Tag::TableCell => {
                let cell = if self.in_head { "tableHeader" } else { "tableCell" };
                self.open(json!({"type": cell, "attrs": {"colspan": 1, "rowspan": 1, "colwidth": null}}));
            }
            // Footnote definitions, metadata, definition lists, super/subscript: content only.
            _ => {}
        }
    }

    /// A paragraph/heading directly in a list item that already holds an implicit paragraph.
    fn ensure_block_parent(&mut self) {
        while matches!(self.top_kind(), "paragraph" | "heading") { self.close(); }
    }

    fn end(&mut self, tag: TagEnd) {
        let nests = matches!(tag, TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow | TagEnd::TableCell);
        if nests && self.too_deep > 0 { self.too_deep -= 1; return; }
        match tag {
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => { if self.repeated.pop() == Some(false) { self.marks.pop(); } }
            TagEnd::Link | TagEnd::Image => { self.links.pop(); }
            TagEnd::Paragraph | TagEnd::Heading(_) => { self.close_implicit(); if matches!(self.top_kind(), "paragraph" | "heading") { self.close(); } }
            TagEnd::CodeBlock => { self.in_code = false; self.close_to("codeBlock"); }
            TagEnd::BlockQuote(_) => self.close_to("blockquote"),
            TagEnd::Item => self.close_to_any(&["listItem", "taskItem"]),
            TagEnd::List(_) => self.close_to_any(&["bulletList", "orderedList"]),
            TagEnd::TableHead => { self.in_head = false; self.close_to("tableRow"); }
            TagEnd::TableRow => self.close_to("tableRow"),
            TagEnd::TableCell => self.close_to_any(&["tableCell", "tableHeader"]),
            TagEnd::Table => self.close_to("table"),
            _ => {}
        }
    }

    fn close_to(&mut self, k: &str) { self.close_to_any(&[k]); }
    /// Closes nodes up to and including the innermost node of one of these kinds.
    fn close_to_any(&mut self, kinds: &[&str]) {
        if !self.stack.iter().skip(1).any(|n| kinds.contains(&kind(n))) { return; }
        loop {
            let k = self.top_kind().to_string();
            if let Some(p) = self.stack.last_mut().and_then(Value::as_object_mut) { p.remove("implicit"); }
            self.close();
            if kinds.contains(&k.as_str()) { break; }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// TipTap → Markdown
// ---------------------------------------------------------------------------------------------

/// Stored rich text (TipTap JSON string, `''`, or legacy plain text) → Markdown.
pub fn to_markdown(stored: &str) -> String {
    let trimmed = stored.trim();
    if trimmed.is_empty() { return String::new(); }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(doc) if doc.is_object() && doc.get("type").is_some() => blocks(children(&doc)).join("\n\n"),
        _ => stored.to_string(), // legacy plain text
    }
}

/// Renders sibling blocks, one string per block (may contain newlines).
fn blocks(nodes: &[Value]) -> Vec<String> {
    nodes.iter().map(block).collect()
}

fn block(n: &Value) -> String {
    let attr = |name: &str| n.get("attrs").and_then(|a| a.get(name));
    match kind(n) {
        "paragraph" => inline(children(n)),
        "heading" => {
            let level = attr("level").and_then(Value::as_u64).unwrap_or(1).clamp(1, 6) as usize;
            format!("{} {}", "#".repeat(level), inline(children(n)).replace('\n', " "))
        }
        "blockquote" => prefix_lines(&blocks(children(n)).join("\n\n"), "> ", ">"),
        "codeBlock" => {
            let text: String = children(n).iter().filter_map(|t| t.get("text").and_then(Value::as_str)).collect();
            let lang = attr("language").and_then(Value::as_str).unwrap_or_default();
            let fence = if text.contains("```") { "~~~~" } else { "```" };
            format!("{fence}{lang}\n{text}\n{fence}")
        }
        "horizontalRule" => "---".into(),
        "bulletList" => list(children(n), |_| "- ".to_string()),
        "orderedList" => {
            let start = attr("start").and_then(Value::as_u64).unwrap_or(1);
            list(children(n), |i| format!("{}. ", start + i as u64))
        }
        "taskList" => list(children(n), |_| "- ".to_string()),
        "image" => {
            let src = attr("src").and_then(Value::as_str).unwrap_or_default();
            let alt = attr("alt").and_then(Value::as_str).unwrap_or_default();
            format!("![{}]({})", escape(alt), src)
        }
        "table" => table(n),
        _ if !children(n).is_empty() => {
            // Unknown block: its children, blocks or inline.
            if children(n).iter().all(|c| is_inline(kind(c))) { inline(children(n)) } else { blocks(children(n)).join("\n\n") }
        }
        _ => String::new(),
    }
}

fn is_inline(k: &str) -> bool { matches!(k, "text" | "hardBreak" | "mention" | "fileAttachment") }

fn list(items: &[Value], marker: impl Fn(usize) -> String) -> String {
    items.iter().enumerate().map(|(i, item)| {
        let mut m = marker(i);
        if kind(item) == "taskItem" {
            let checked = item.get("attrs").and_then(|a| a.get("checked")).and_then(Value::as_bool).unwrap_or(false);
            m.push_str(if checked { "[x] " } else { "[ ] " });
        }
        let indent = " ".repeat(marker(i).len());
        let body = blocks(children(item)).join("\n");
        let mut out = String::new();
        for (j, line) in body.split('\n').enumerate() {
            if j == 0 { out.push_str(&m); out.push_str(line); }
            else { out.push('\n'); if !line.is_empty() { out.push_str(&indent); out.push_str(line); } }
        }
        if body.is_empty() { out = m.trim_end().to_string(); }
        out
    }).collect::<Vec<_>>().join("\n")
}

fn prefix_lines(text: &str, prefix: &str, empty: &str) -> String {
    text.split('\n').map(|l| if l.is_empty() { empty.to_string() } else { format!("{prefix}{l}") }).collect::<Vec<_>>().join("\n")
}

fn table(n: &Value) -> String {
    let rows: Vec<Vec<String>> = children(n).iter().map(|row| {
        children(row).iter().map(|cell| blocks(children(cell)).join(" ").replace('\n', " ").replace('|', "\\|")).collect()
    }).collect();
    let Some(cols) = rows.iter().map(Vec::len).max().filter(|c| *c > 0) else { return String::new() };
    let line = |cells: &[String]| {
        let mut padded: Vec<String> = cells.to_vec();
        padded.resize(cols, String::new());
        format!("| {} |", padded.join(" | "))
    };
    let mut out = vec![line(&rows[0]), format!("|{}", " --- |".repeat(cols))];
    out.extend(rows[1..].iter().map(|r| line(r)));
    out.join("\n")
}

/// Inline nodes with comment anchors (`commentAnchor` marks, note comments) removed and adjacent
/// text nodes with the same remaining marks merged, so an anchor inside a bold word or a link
/// doesn't split its Markdown delimiters (`**hel****lo**`).
fn without_anchors(nodes: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(nodes.len());
    for n in nodes {
        let mut n = n.clone();
        if kind(&n) == "text" {
            if let Some(marks) = n.get_mut("marks").and_then(Value::as_array_mut) {
                marks.retain(|m| m.get("type").and_then(Value::as_str) != Some("commentAnchor"));
                if marks.is_empty() { n.as_object_mut().map(|o| o.remove("marks")); }
            }
            if let Some(last) = out.last_mut() {
                if kind(last) == "text" && last.get("marks") == n.get("marks") {
                    let joined = format!("{}{}", last["text"].as_str().unwrap_or_default(), n["text"].as_str().unwrap_or_default());
                    last["text"] = Value::String(joined);
                    continue;
                }
            }
        }
        out.push(n);
    }
    out
}

fn inline(nodes: &[Value]) -> String {
    let mut out = String::new();
    for n in &without_anchors(nodes) {
        let attr = |name: &str| n.get("attrs").and_then(|a| a.get(name)).and_then(Value::as_str).unwrap_or_default();
        match kind(n) {
            "text" => out.push_str(&text_node(n)),
            "hardBreak" => out.push('\n'),
            "mention" => { out.push('@'); out.push_str(attr("label")); }
            "fileAttachment" => out.push_str(&format!("[{}]({})", escape(attr("name")), attr("src"))),
            "image" => out.push_str(&format!("![{}]({})", escape(attr("alt")), attr("src"))),
            _ => out.push_str(&inline(children(n))),
        }
    }
    out
}

fn text_node(n: &Value) -> String {
    let text = n.get("text").and_then(Value::as_str).unwrap_or_default();
    let marks: Vec<&Map<String, Value>> = n.get("marks").and_then(Value::as_array).map(|m| m.iter().filter_map(Value::as_object).collect()).unwrap_or_default();
    let has = |k: &str| marks.iter().any(|m| m.get("type").and_then(Value::as_str) == Some(k));
    if has("code") {
        let ticks = if text.contains('`') { "``" } else { "`" };
        let pad = if text.starts_with('`') || text.ends_with('`') { " " } else { "" };
        return format!("{ticks}{pad}{text}{pad}{ticks}");
    }
    // Delimiters hug the text: surrounding whitespace goes outside them.
    let core = text.trim();
    if core.is_empty() { return text.to_string(); }
    let lead = &text[..text.len() - text.trim_start().len()];
    let trail = &text[text.trim_end().len()..];
    let mut s = escape(core);
    if has("bold") { s = format!("**{s}**"); }
    if has("italic") { s = format!("*{s}*"); }
    if has("strike") { s = format!("~~{s}~~"); }
    if let Some(href) = marks.iter().find(|m| m.get("type").and_then(Value::as_str) == Some("link"))
        .and_then(|m| m.get("attrs")).and_then(|a| a.get("href")).and_then(Value::as_str) {
        if safe_url(href) { s = format!("[{s}]({})", href.replace(' ', "%20").replace(')', "%29")); }
    }
    format!("{lead}{s}{trail}")
}

/// Escapes Markdown punctuation in plain text so it reads back as the same text. `#tags`, `@names`
/// and intraword underscores (snake_case) are left alone.
fn escape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let prev = if i > 0 { chars[i - 1] } else { ' ' };
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        let at_line_start = i == 0 || prev == '\n';
        let needs = match c {
            '\\' | '*' | '`' | '[' | ']' | '<' | '~' => true,
            '_' => !(prev.is_alphanumeric() && next.is_alphanumeric()),
            '#' => at_line_start && (next == ' ' || next == '#'),
            '>' | '+' | '-' | '=' => at_line_start && (next == ' ' || c == '=' || (c == '-' && next == '-')),
            _ => false,
        };
        if needs { out.push('\\'); }
        out.push(c);
        // "1. " / "1) " at the start of a line would start a list.
        if (c == '.' || c == ')') && i > 0 {
            let start = chars[..i].iter().rposition(|d| !d.is_ascii_digit()).map(|p| p + 1).unwrap_or(0);
            let line_start = start == 0 || chars[start - 1] == '\n';
            if line_start && start < i && next == ' ' {
                out.pop();
                out.push('\\');
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(md: &str) -> Value { serde_json::from_str(&to_doc(md, false)).unwrap() }

    #[test]
    fn parses_blocks_marks_and_task_lists() {
        let d = doc("# Title\n\nSome **bold**, *it*, ~~gone~~ and `code` with a [link](https://x.io) #tag.\n\n- [ ] open\n- [x] done\n\n1. one\n2. two\n\n> quote\n\n```rust\nfn main() {}\n```\n\n---");
        let c = d["content"].as_array().unwrap();
        let kinds: Vec<&str> = c.iter().map(kind).collect();
        assert_eq!(kinds, vec!["heading", "paragraph", "taskList", "orderedList", "blockquote", "codeBlock", "horizontalRule"]);
        assert_eq!(c[0]["attrs"]["level"], 1);
        let p = c[1]["content"].as_array().unwrap();
        assert!(p.iter().any(|t| t["text"] == "bold" && t["marks"][0]["type"] == "bold"));
        assert!(p.iter().any(|t| t["text"] == "gone" && t["marks"][0]["type"] == "strike"));
        assert!(p.iter().any(|t| t["text"] == "code" && t["marks"] == json!([{"type":"code"}])));
        assert!(p.iter().any(|t| t["text"] == "link" && t["marks"][0]["attrs"]["href"] == "https://x.io"));
        assert!(p.iter().any(|t| t["text"].as_str().unwrap_or_default().contains("#tag")), "tags stay plain text");
        assert_eq!(c[2]["content"][0]["type"], "taskItem");
        assert_eq!(c[2]["content"][0]["attrs"]["checked"], false);
        assert_eq!(c[2]["content"][1]["attrs"]["checked"], true);
        assert_eq!(c[2]["content"][1]["content"][0]["type"], "paragraph", "taskItem starts with a paragraph");
        assert_eq!(c[3]["attrs"]["start"], 1);
        assert_eq!(c[4]["content"][0]["type"], "paragraph");
        assert_eq!(c[5]["attrs"]["language"], "rust");
        assert_eq!(c[5]["content"][0]["text"], "fn main() {}");
    }

    #[test]
    fn never_produces_unsafe_links() {
        for md in ["[x](javascript:alert(1))", "[x](data:text/html,hi)", "![img](javascript:alert(1))", "<a href=\"javascript:x\">y</a>", "[x](vbscript:msgbox)"] {
            let s = to_doc(md, false);
            assert!(!s.contains("\"href\""), "{md} → {s}");
        }
        let s = to_doc("[mail](mailto:a@b.co) <https://auto.link>", false);
        assert!(s.contains("mailto:a@b.co") && s.contains("https://auto.link"));
    }

    #[test]
    fn heading_levels_clamped_and_nested_lists() {
        let d = doc("#### Deep\n\n- a\n  - b\n    - [ ] c\n- d");
        assert_eq!(d["content"][0]["attrs"]["level"], 3);
        let outer = &d["content"][1];
        assert_eq!(outer["type"], "bulletList");
        let first = &outer["content"][0];
        assert_eq!(first["content"][0]["type"], "paragraph");
        assert_eq!(first["content"][1]["type"], "bulletList");
        assert_eq!(first["content"][1]["content"][0]["content"][1]["type"], "taskList");
        assert_eq!(to_doc("  \n ", false), "");
    }

    #[test]
    fn round_trips() {
        let samples = [
            "# Title\n\nSome **bold**, *it*, ~~gone~~ and `code` with a [link](https://x.io) #tag.",
            "- [ ] open\n- [x] done",
            "1. one\n2. two\n   - nested",
            "> quote\n>\n> second",
            "```js\nconst a = 1\n```",
            "---",
            "snake_case stays, 5 * 3 = 15, [brackets] and \\ backslash",
            "line one\nline two",
            "## Sub\n\n- a\n- b",
        ];
        for md in samples {
            let once = to_markdown(&to_doc(md, false));
            let twice = to_markdown(&to_doc(&once, false));
            assert_eq!(once, twice, "stable: {md}");
            assert_eq!(to_doc(&once, false), to_doc(md, false), "same doc: {md}");
        }
        assert_eq!(to_markdown(&to_doc("- [ ] open\n- [x] done", false)), "- [ ] open\n- [x] done");
        assert_eq!(to_markdown(&to_doc("# Title\n\nText **b**", false)), "# Title\n\nText **b**");
    }

    #[test]
    fn renders_mentions_legacy_text_and_tables() {
        let stored = json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Hi "},{"type":"mention","attrs":{"id":"3","label":"Ann"}},{"type":"text","text":" see"},{"type":"hardBreak"},{"type":"fileAttachment","attrs":{"src":"/api/note-attachments/1","name":"a.pdf"}}]}]}).to_string();
        assert_eq!(to_markdown(&stored), "Hi @Ann see\n[a.pdf](/api/note-attachments/1)");
        assert_eq!(to_markdown("legacy *plain*"), "legacy *plain*");
        assert_eq!(to_markdown(""), "");
        let t = to_doc("| a | b |\n| --- | --- |\n| 1 | 2 |", true);
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["content"][0]["type"], "table");
        assert_eq!(v["content"][0]["content"][0]["content"][0]["type"], "tableHeader");
        assert_eq!(v["content"][0]["content"][1]["content"][1]["content"][0]["content"][0]["text"], "2");
        assert_eq!(to_markdown(&t), "| a | b |\n| --- | --- |\n| 1 | 2 |");
        assert!(!to_doc("| a | b |\n| --- | --- |", false).contains("table"), "no tables outside notes");
    }

    #[test]
    fn comment_anchors_keep_their_text_and_never_split_delimiters() {
        let a = json!({"type":"commentAnchor","attrs":{"id":"c_abc123"}});
        let stored = json!({"type":"doc","content":[{"type":"paragraph","content":[
            {"type":"text","text":"hel","marks":[{"type":"bold"}]},
            {"type":"text","text":"lo","marks":[{"type":"bold"}, a]},
            {"type":"text","text":" plain ","marks":[a]},
            {"type":"text","text":"end"},
        ]}]}).to_string();
        assert_eq!(to_markdown(&stored), "**hello** plain end");
    }

    #[test]
    fn deep_nesting_does_not_overflow_the_stack() {
        let lists = (0..300).map(|i| format!("{}- x{i}\n", "  ".repeat(i))).collect::<String>();
        let emphasis = format!("{}b{}", "*a ".repeat(15_000), "*".repeat(15_000));
        for (md, last) in [(format!("{} deep", ">".repeat(50_000)), "deep"), (lists, "x299"), (emphasis, "b")] {
            // Tokio's worker / blocking threads have 2 MB.
            let doc = std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(move || to_doc(&md, true)).unwrap().join().unwrap();
            assert!(serde_json::from_str::<Value>(&doc).is_ok(), "readable again: {}", &doc[..200.min(doc.len())]);
            assert!(doc.contains(last) && doc.len() < 1_000_000, "the text is kept, without a pile of marks: {}", doc.len());
        }
    }
}
