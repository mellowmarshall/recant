#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Code,
    Text,
    Comment,
}

struct Char {
    at: usize,
    ch: char,
    depth: i64,
    kind: Kind,
}

struct Scan {
    chars: Vec<Char>,
    depth: i64,
}

fn scan(text: &str) -> Scan {
    let mut chars = Vec::new();
    let mut depth = 0i64;
    let mut it = text.char_indices().peekable();
    let (mut line, mut quote, mut escape) = (false, None, false);
    while let Some((at, ch)) = it.next() {
        let kind = if line {
            line = ch != '\n';
            if line { Kind::Comment } else { Kind::Code }
        } else if let Some(q) = quote {
            quote = (escape || ch != q).then_some(q).filter(|_| ch != '\n');
            escape = !escape && ch == '\\';
            Kind::Text
        } else if ch == '/' && it.peek().is_some_and(|(_, c)| *c == '/') {
            line = true;
            Kind::Comment
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            Kind::Text
        } else {
            Kind::Code
        };
        let before = depth;
        if kind == Kind::Code {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        chars.push(Char {
            at,
            ch,
            depth: before.min(depth),
            kind,
        });
    }
    Scan { chars, depth }
}

fn word<'a>(h: &'a str, kw: &str) -> Option<&'a str> {
    h.strip_prefix(kw)
        .filter(|r| r.starts_with(char::is_whitespace))
        .map(str::trim_start)
}

fn type_header(rest: &str) -> bool {
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let after = rest[end..].trim();
    end > 0
        && (after.is_empty()
            || after.starts_with('<') && (after.ends_with('>') || !after.contains('>')))
}

fn open(text: &str) -> bool {
    let c = code(text);
    if c.trim().is_empty() {
        return false;
    }
    let h = attributes(&c).trim();
    if h.is_empty() {
        return true;
    }
    let closed = scan(h)
        .chars
        .iter()
        .any(|c| c.kind == Kind::Code && c.depth == 0 && matches!(c.ch, '{' | ';'));
    if closed {
        return false;
    }
    let konst = word(h, "const");
    if word(h, "fn").is_some()
        || konst.and_then(|r| word(r, "fn")).is_some()
        || word(h, "impl").is_some()
        || h.starts_with("impl<")
    {
        return true;
    }
    if let Some(rest) = word(h, "struct").or_else(|| word(h, "enum")) {
        return type_header(rest);
    }
    (konst.is_some() || word(h, "type").is_some()) && h.ends_with('=')
}

fn is_quit_line(line: &str) -> bool {
    matches!(line.trim(), ":quit" | ":q")
}

#[doc = "The first standalone `:quit` or `:q` line that an unclosed delimiter holds. A line starts outside any string or comment, so the depth `scan` records on the newline before it is the depth the line starts at: one scan serves every line."]
fn held_quit(text: &str) -> Option<(usize, usize)> {
    let scanned = scan(text);
    let mut ends = scanned.chars.iter().filter(|c| c.ch == '\n');
    let (mut at, mut depth) = (0, 0);
    for line in text.split_inclusive('\n') {
        if depth > 0 && is_quit_line(line) {
            return Some((at, at + line.len()));
        }
        at += line.len();
        depth = ends.next().map_or(depth, |c| c.depth);
    }
    None
}

pub(super) fn complete(text: &str) -> bool {
    let last = text.lines().map(str::trim).rfind(|l| !l.is_empty());
    if last.is_some_and(is_quit_line) {
        return true;
    }
    if scan(text).depth > 0 {
        return false;
    }
    let c = code(text);
    let last = c.lines().map(str::trim).rfind(|l| !l.is_empty());
    last.is_some_and(|l| l.starts_with(':'))
        || !split_top(text, ';').last().is_some_and(|t| open(t))
}

pub(super) fn split_top(text: &str, at: char) -> Vec<String> {
    split_at(text, |c| c == at)
}

fn split_at(text: &str, cut: impl Fn(char) -> bool) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0;
    for c in scan(text).chars {
        if c.kind == Kind::Code && c.depth == 0 && cut(c.ch) {
            parts.push(text[start..c.at].to_owned());
            start = c.at + c.ch.len_utf8();
        }
    }
    parts.push(text[start..].to_owned());
    parts
}

pub(super) fn commands(text: &str) -> Vec<String> {
    if let Some((from, to)) = held_quit(text) {
        let mut out = commands(&text[..from]);
        out.push(text[from..to].trim().to_owned());
        return out;
    }
    let cuts = scan(text)
        .chars
        .into_iter()
        .filter(|c| c.kind == Kind::Code && c.depth == 0 && matches!(c.ch, ';' | '\n'))
        .map(|c| (c.at, c.ch));
    let (mut out, mut held, mut start) = (Vec::new(), String::new(), 0);
    for (end, cut) in cuts.chain([(text.len(), ';')]) {
        let chunk = text[start..end].trim();
        start = end + 1;
        if chunk.starts_with(':') {
            if !held.is_empty() {
                out.push(std::mem::take(&mut held).trim_end().to_owned());
            }
            out.push(chunk.to_owned());
        } else if held.is_empty() && code(chunk).trim().is_empty() {
            if !chunk.is_empty() {
                out.push(chunk.to_owned());
            }
        } else if !chunk.is_empty() {
            held += chunk;
            held.push('\n');
            if !open(&held) && !code(&held).trim().is_empty() {
                out.push(std::mem::take(&mut held).trim_end().to_owned());
            }
        }
        if cut == ';' && !held.is_empty() {
            out.push(std::mem::take(&mut held).trim_end().to_owned());
        }
    }
    out
}

pub(super) fn code(text: &str) -> String {
    scan(text)
        .chars
        .iter()
        .filter(|c| c.kind != Kind::Comment)
        .map(|c| c.ch)
        .collect()
}

fn attributes(code: &str) -> &str {
    let mut rest = code.trim_start();
    while rest.starts_with("#[") {
        let close = scan(rest)
            .chars
            .into_iter()
            .find(|c| c.kind == Kind::Code && c.ch == ']' && c.depth == 0);
        match close {
            Some(c) => rest = rest[c.at + 1..].trim_start(),
            None => return "",
        }
    }
    rest
}

pub(super) fn head(text: &str) -> String {
    attributes(&code(text)).to_owned()
}

pub(super) fn items(text: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut pending = String::new();
    for piece in split_at(text, |c| c == '\n') {
        pending.push_str(&piece);
        pending.push('\n');
        if !code(&pending).trim().is_empty() && !open(&pending) {
            items.push(std::mem::take(&mut pending).trim().to_owned());
        }
    }
    if !code(&pending).trim().is_empty() {
        items.push(pending.trim().to_owned());
    }
    items
}
