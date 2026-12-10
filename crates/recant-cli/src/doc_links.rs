//! Intra-doc links of `recant doc`: `` [`Name`] ``, `` [`Type::Item`] `` and
//! `` [`alias::Item`] `` in `//!` and `///` comments, resolved against the
//! item anchors of the modules in a [`DocSet`] and rewritten as Markdown or
//! HTML links.

use crate::doc::{DocSet, EnumDoc, ModuleDoc};
use crate::doc_html::html_escape;
use crate::doc_render::{mod_file, rel_href};
use crate::doc_search::anchors;
use std::collections::HashMap;

/// What one doc line is to Markdown: prose, or a part of a code block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Open,
    Body,
    Close,
    Indented,
}

/// One line of a `//!` or `///` comment.
pub(crate) struct DocLine<'a> {
    pub(crate) line: u32,
    pub(crate) inner: bool,
    pub(crate) block: u32,
    pub(crate) text: &'a str,
    pub(crate) kind: Kind,
}

/// A CommonMark fence opener of `text`: its character, run length and info
/// string. At most 3 spaces may precede it; a backtick info string has no
/// backtick.
pub(crate) fn opener(text: &str) -> Option<(u8, usize, &str)> {
    let lead = text.len() - text.trim_start_matches(' ').len();
    let rest = &text[lead..];
    let ch = *rest.as_bytes().first()?;
    let len = rest.len() - rest.trim_start_matches(char::from(ch)).len();
    let info = rest[len..].trim();
    let ok = lead <= 3 && len >= 3 && (ch == b'~' || (ch == b'`' && !info.contains('`')));
    ok.then_some((ch, len, info))
}

fn closes(open: (u8, usize), text: &str) -> bool {
    let lead = text.len() - text.trim_start_matches(' ').len();
    let rest = &text[lead..];
    let len = rest.len() - rest.trim_start_matches(char::from(open.0)).len();
    lead <= 3 && len >= open.1 && rest[len..].trim_matches([' ', '\t']).is_empty()
}

/// The fence state of one doc-comment block, fed one line at a time.
#[derive(Default)]
pub(crate) struct Fences {
    open: Option<(u8, usize)>,
}

impl Fences {
    /// The kind of `text`, the next line of the block.
    pub(crate) fn kind(&mut self, text: &str) -> Kind {
        if let Some(open) = self.open {
            if closes(open, text) {
                self.open = None;
                return Kind::Close;
            }
            return Kind::Body;
        }
        if let Some((ch, len, _)) = opener(text) {
            self.open = Some((ch, len));
            Kind::Open
        } else if text.starts_with("    ") || text.starts_with('\t') {
            Kind::Indented
        } else {
            Kind::Text
        }
    }
}

/// The doc-comment lines of `src`, numbered from 1, grouped in blocks of
/// adjacent lines of one kind, each with its Markdown [`Kind`].
pub(crate) fn comment_lines(src: &str) -> Vec<DocLine<'_>> {
    let mut out: Vec<DocLine<'_>> = Vec::new();
    let mut block = 0;
    let mut fences = Fences::default();
    for (i, raw) in src.lines().enumerate() {
        let line = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let t = raw.trim_start();
        let (inner, rest) = match (t.strip_prefix("//!"), t.strip_prefix("///")) {
            (Some(rest), _) => (true, rest),
            (_, Some(rest)) if !rest.starts_with('/') => (false, rest),
            _ => continue,
        };
        let text = rest.strip_prefix(' ').unwrap_or(rest);
        let joined = out
            .last()
            .is_some_and(|p| p.line + 1 == line && p.inner == inner);
        if !joined {
            block += 1;
            fences = Fences::default();
        }
        out.push(DocLine {
            line,
            inner,
            block,
            text,
            kind: fences.kind(text),
        });
    }
    out
}

fn valid(target: &str) -> bool {
    target.split("::").all(|part| {
        let mut chars = part.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn run_len(b: &[u8], at: usize) -> usize {
    b[at..].iter().take_while(|&&c| c == b'`').count()
}

/// The end of the code span opened by the backtick run at `at`: past the
/// next run of the same length, or past the opening run when none closes it.
fn span_end(b: &[u8], at: usize) -> usize {
    let n = run_len(b, at);
    let mut j = at + n;
    while j < b.len() {
        if b[j] == b'`' {
            let m = run_len(b, j);
            if m == n {
                return j + m;
            }
            j += m;
        } else {
            j += 1;
        }
    }
    at + n
}

/// The intra-doc links of one prose line, as `(start, end, target)`
/// byte ranges; inline code spans and `` [`x`](url) `` links are skipped.
pub(crate) fn links(line: &str) -> Vec<(usize, usize, &str)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' && b.get(i + 1) == Some(&b'`') {
            if let Some(close) = line[i + 2..].find('`') {
                let target = &line[i + 2..i + 2 + close];
                let after = i + 3 + close;
                if b.get(after) == Some(&b']') && b.get(after + 1) != Some(&b'(') && valid(target) {
                    out.push((i, after + 1, target));
                    i = after + 1;
                    continue;
                }
            }
            i += 1;
        } else if b[i] == b'`' {
            i = span_end(b, i);
        } else {
            i += 1;
        }
    }
    out
}

/// The anchor of every linkable item of `m`, by name; the first kind wins.
pub(crate) fn symbols(m: &ModuleDoc) -> HashMap<String, String> {
    let mut table = HashMap::new();
    let mut add = |kind: &str, names: Vec<String>| {
        for (name, id) in names.iter().zip(anchors(kind, &names)) {
            table.entry(name.clone()).or_insert(id);
        }
    };
    let names = |it: &mut dyn Iterator<Item = &String>| it.cloned().collect::<Vec<_>>();
    add("struct", names(&mut m.structs.iter().map(|s| &s.name)));
    add("enum", names(&mut m.enums.iter().map(|e| &e.name)));
    add("variant", m.enums.iter().flat_map(variant_names).collect());
    add("type", names(&mut m.aliases.iter().map(|a| &a.name)));
    add("const", names(&mut m.consts.iter().map(|c| &c.name)));
    add("array", names(&mut m.arrays.iter().map(|a| &a.name)));
    add("global", names(&mut m.globals.iter().map(|g| &g.name)));
    add("constfn", names(&mut m.const_fns.iter().map(|f| &f.name)));
    add("fn", names(&mut m.procs.iter().map(|p| &p.name)));
    table
}

/// The `Enum::Variant` names of `e`.
pub(crate) fn variant_names(e: &EnumDoc) -> Vec<String> {
    e.variants
        .iter()
        .map(|v| {
            let end = v
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(v.len());
            format!("{}::{}", e.name, &v[..end])
        })
        .collect()
}

/// Resolves intra-doc links for the pages of one module.
pub(crate) struct Linker<'a> {
    set: &'a DocSet,
    from: usize,
    tables: Vec<HashMap<String, String>>,
}

impl<'a> Linker<'a> {
    pub(crate) fn new(set: &'a DocSet, m: &ModuleDoc) -> Self {
        Self {
            set,
            from: set
                .modules
                .iter()
                .position(|x| x.path == m.path)
                .unwrap_or(0),
            tables: set.modules.iter().map(symbols).collect(),
        }
    }

    /// The module index and anchor `target` names, seen from this module.
    pub(crate) fn resolve(&self, target: &str) -> Option<(usize, &str)> {
        let here = self.set.modules.get(self.from)?;
        if let Some((head, rest)) = target.split_once("::")
            && let Some(path) = here
                .imports
                .iter()
                .find(|imp| imp.alias.as_deref() == Some(head))
                .and_then(|imp| imp.target.as_deref())
            && let Some(idx) = self.set.modules.iter().position(|x| x.path == path)
            && let Some(id) = self.tables[idx].get(rest)
        {
            return Some((idx, id));
        }
        if let Some(id) = self.tables[self.from].get(target) {
            return Some((self.from, id));
        }
        here.imports
            .iter()
            .filter(|imp| imp.alias.is_none())
            .filter_map(|imp| imp.target.as_deref())
            .filter_map(|path| self.set.modules.iter().position(|x| x.path == path))
            .find_map(|idx| self.tables[idx].get(target).map(|id| (idx, id.as_str())))
    }

    fn href(&self, target: &str, ext: &str) -> Option<String> {
        let (idx, id) = self.resolve(target)?;
        if idx == self.from {
            return Some(format!("#{id}"));
        }
        let from = mod_file(&self.set.modules[self.from].path, ext);
        let to = mod_file(&self.set.modules[idx].path, ext);
        Some(format!("{}#{id}", rel_href(&from, &to)))
    }

    fn rewrite(
        &self,
        doc: &str,
        text: impl Fn(&str) -> String,
        link: impl Fn(&str) -> Option<String>,
    ) -> String {
        let mut fences = Fences::default();
        let mut out = Vec::new();
        for line in doc.split('\n') {
            if fences.kind(line) != Kind::Text {
                out.push(text(line));
                continue;
            }
            let mut o = String::new();
            let mut at = 0;
            for (start, end, target) in links(line) {
                o.push_str(&text(&line[at..start]));
                o.push_str(&link(target).unwrap_or_else(|| text(&line[start..end])));
                at = end;
            }
            o.push_str(&text(&line[at..]));
            out.push(o);
        }
        out.join("\n")
    }

    /// `doc` with each resolved link as `` [`Target`](href) ``.
    pub(crate) fn md(&self, doc: &str) -> String {
        self.rewrite(doc, str::to_owned, |t| {
            self.href(t, "md").map(|h| format!("[`{t}`]({h})"))
        })
    }

    /// `doc` escaped for HTML, with each resolved link as an anchor.
    pub(crate) fn html(&self, doc: &str) -> String {
        self.rewrite(doc, html_escape, |t| {
            self.href(t, "html").map(|h| {
                format!(
                    "<a href=\"{}\"><code>{}</code></a>",
                    html_escape(&h),
                    html_escape(t)
                )
            })
        })
    }
}

/// Markdown anchor lines for `names` of one `kind`, then a blank line.
pub(crate) fn md_anchors<S: AsRef<str>>(o: &mut String, kind: &str, names: &[S]) {
    for id in anchors(kind, names.iter().map(AsRef::as_ref)) {
        o.push_str("<a id=\"");
        o.push_str(&id);
        o.push_str("\"></a>\n");
    }
    if !names.is_empty() {
        o.push('\n');
    }
}

/// One Markdown anchor line, then a blank line.
pub(crate) fn md_anchor(o: &mut String, id: &str) {
    o.push_str("<a id=\"");
    o.push_str(id);
    o.push_str("\"></a>\n\n");
}
