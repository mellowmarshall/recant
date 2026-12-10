use super::input::{head, items};
use std::path::{Path, PathBuf};

pub(super) const EXPR: &str = "__repl_expr";
const FILE: &str = "__repl__.rc";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Section {
    Import,
    Decl,
    Item,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Defs {
    pub(super) base: PathBuf,
    pub(super) entries: Vec<Entry>,
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub(super) section: Section,
    pub(super) key: Option<String>,
    pub(super) text: String,
}

const KEYWORDS: &[&str] = &[
    "const", "type", "struct", "enum", "fn", "impl", "import", "secret", "local", "let", "with",
    "if", "for", "match", "cant", "recant", "assert", "edition",
];

fn ident(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    &s[..end]
}

fn word_after<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(prefix)?;
    rest.starts_with(char::is_whitespace)
        .then(|| ident(rest.trim_start()))
}

fn store_decl(h: &str) -> Option<String> {
    let name = ident(h);
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if KEYWORDS.contains(&name) {
        return None;
    }
    let rest = h[name.len()..].trim_start();
    (rest.starts_with(':') && !rest.starts_with("::")).then(|| name.to_owned())
}

fn bare_decl(h: &str) -> Option<String> {
    let trimmed = h.trim().trim_end_matches(';').trim();
    let name = ident(trimmed);
    if !name.is_empty()
        && name.len() == trimmed.len()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !KEYWORDS.contains(&name)
    {
        return Some(name.to_owned());
    }
    for kw in [
        "array", "word", "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "bool",
    ] {
        if let Some(n) = word_after(trimmed, kw)
            && !n.is_empty()
        {
            return Some(n.to_owned());
        }
    }
    None
}

fn legacy_var(rest: &str) -> Option<&str> {
    let mut rest = rest;
    loop {
        let name = ident(rest);
        if name.is_empty() {
            return None;
        }
        rest = &rest[name.len()..];
        match rest.strip_prefix("::") {
            Some(next) => rest = next,
            None => break,
        }
    }
    let var = ident(rest.trim_start());
    (rest.starts_with(char::is_whitespace) && !var.is_empty()).then_some(var)
}

pub(super) fn classify(text: &str) -> Option<(Section, Option<String>)> {
    let h = head(text);
    let h = h.trim();
    let named = |n: Option<&str>| n.filter(|n| !n.is_empty()).map(String::from);
    if word_after(h, "import").is_some() || h.starts_with("import\"") {
        return Some((Section::Import, None));
    }
    if let Some(rest) = h
        .strip_prefix("const")
        .filter(|r| r.starts_with(char::is_whitespace))
    {
        let rest = rest.trim_start();
        return Some(match ident(rest) {
            "fn" => (Section::Decl, named(word_after(rest, "fn"))),
            "assert" => (Section::Decl, None),
            n => (Section::Decl, named(Some(n))),
        });
    }
    let decl = h
        .strip_prefix("secret")
        .filter(|r| r.starts_with(char::is_whitespace))
        .map_or(h, str::trim_start);
    for kw in ["struct", "enum"] {
        if let Some(var) = decl
            .strip_prefix(kw)
            .filter(|r| r.starts_with(char::is_whitespace))
            .and_then(|r| legacy_var(r.trim_start()))
        {
            return Some((Section::Decl, Some(var.to_owned())));
        }
    }
    for kw in ["type", "struct", "enum", "secret"] {
        if let Some(n) = word_after(h, kw) {
            return Some((Section::Decl, named(Some(n))));
        }
    }
    if let Some(n) = word_after(h, "fn") {
        return Some((Section::Item, named(Some(n))));
    }
    if word_after(h, "impl").is_some() || h.starts_with("impl<") {
        return Some((Section::Item, None));
    }
    if text.trim_start().starts_with("#[") {
        return Some((Section::Item, None));
    }
    store_decl(h).map(|n| (Section::Decl, Some(n)))
}

impl Defs {
    pub(super) fn new(base: PathBuf) -> Defs {
        Defs {
            base,
            entries: Vec::new(),
        }
    }

    pub(super) fn path(&self) -> PathBuf {
        self.base.join(FILE)
    }

    pub(super) fn with_entry(&self, section: Section, key: Option<String>, text: &str) -> Defs {
        let mut next = self.clone();
        let entry = Entry {
            section,
            key,
            text: text.trim().to_owned(),
        };
        let same = next.entries.iter().position(|e| {
            (e.key.is_some() && e.key == entry.key) || (e.key.is_none() && e.text == entry.text)
        });
        match same {
            Some(i) => next.entries[i] = entry,
            None => next.entries.push(entry),
        }
        next
    }

    pub(super) fn without(&self, name: &str) -> Option<Defs> {
        let mut next = self.clone();
        let at = next
            .entries
            .iter()
            .position(|e| e.key.as_deref() == Some(name))?;
        next.entries.remove(at);
        Some(next)
    }

    pub(super) fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.key.as_deref() == Some(name))
            .map(|e| e.text.as_str())
    }

    pub(super) fn with(&self, text: &str) -> Result<Defs, String> {
        let (section, key) = classify(text).ok_or("not a definition")?;
        if head(text).trim().is_empty() {
            return Err("an attribute needs an item after it".into());
        }
        Ok(self.with_entry(section, key, text))
    }

    pub(super) fn has_main(&self) -> bool {
        self.entries
            .iter()
            .any(|e| e.section == Section::Item && e.key.as_deref() == Some("main"))
    }

    pub(super) fn source(&self, main: Option<&str>, expr: Option<&str>) -> String {
        let mut src = String::from("edition \"2027\"\n");
        for section in [Section::Import, Section::Decl, Section::Item] {
            if section == Section::Item
                && let Some(e) = expr
            {
                src += &format!("const {EXPR}{e}\n");
            }
            for e in self.entries.iter().filter(|e| e.section == section) {
                if main.is_some() && e.key.as_deref() == Some("main") {
                    continue;
                }
                src += &e.text;
                src.push('\n');
            }
        }
        match main {
            Some(stmt) => src += &format!("fn main() {{\n{stmt}\n}}\n"),
            None if !self.has_main() => src += "fn main() {\n}\n",
            None => {}
        }
        src
    }

    pub(super) fn load(file: &Path, text: &str) -> Result<Defs, String> {
        let base = file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        let mut defs = Defs::new(base);
        let mut edition = None;
        for item in items(text) {
            let h = head(&item);
            if let Some(rest) = h
                .trim()
                .strip_prefix("edition")
                .filter(|r| r.starts_with(char::is_whitespace) || r.starts_with('"'))
            {
                edition = Some(
                    rest.trim()
                        .trim_end_matches(';')
                        .trim()
                        .trim_matches('"')
                        .to_owned(),
                );
                continue;
            }
            if let Ok(next) = defs.with(&item) {
                defs = next;
            } else if let Some(name) = bare_decl(&h) {
                defs = defs.with_entry(Section::Decl, Some(name), &item);
            } else {
                let first = item.lines().find(|l| !l.trim().starts_with("//"));
                return Err(format!("cannot read item `{}`", first.unwrap_or("").trim()));
            }
        }
        match edition.as_deref() {
            Some("2027") => Ok(defs),
            Some(e) => Err(format!(
                "edition \"{e}\": the REPL reads edition \"2027\" files"
            )),
            None => Err("no `edition \"2027\"` line: the REPL reads edition \"2027\" files".into()),
        }
    }
}
