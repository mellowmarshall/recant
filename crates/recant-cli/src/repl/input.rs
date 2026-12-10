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

fn dangling(text: &str) -> bool {
    let c = code(text);
    !c.trim().is_empty() && attributes(&c).is_empty()
}

pub(super) fn complete(text: &str) -> bool {
    scan(text).depth <= 0 && !dangling(text)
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
    let cuts = scan(text)
        .chars
        .into_iter()
        .filter(|c| c.kind == Kind::Code && c.depth == 0 && matches!(c.ch, ';' | '\n'))
        .map(|c| (c.at, c.ch));
    let (mut out, mut held, mut start) = (Vec::new(), String::new(), 0);
    for (end, cut) in cuts.chain([(text.len(), ';')]) {
        let chunk = text[start..end].trim();
        start = end + 1;
        if !chunk.is_empty()
            && (dangling(chunk) || !held.is_empty() && code(chunk).trim().is_empty())
        {
            held += chunk;
            held.push('\n');
        } else if !chunk.is_empty() {
            if !held.is_empty() && chunk.starts_with(':') {
                out.push(std::mem::take(&mut held).trim_end().to_owned());
                out.push(chunk.to_owned());
            } else {
                out.push(std::mem::take(&mut held) + chunk);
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
        let code = code(&pending);
        if !code.trim().is_empty() && !attributes(&code).is_empty() {
            items.push(std::mem::take(&mut pending).trim().to_owned());
        }
    }
    items
}
