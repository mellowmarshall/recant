//! LLVM's lexer, as the lifter's gate reads a line (#503's fourth
//! re-check, #509): a local or global name, a label, metadata, an
//! attribute group `#N`, an integer, a word, a string, punctuation. A name
//! may hold only `[-$._A-Za-z0-9]`, quoted or not; any other name, and any
//! character LLVM has no token for, is refused by name. Total: it never
//! panics. Each token ends where LLVM 23's lexer ends it (#516): a
//! numbered name at its digits, which must be LLVM's printing of the id,
//! a type `iN` at its digits, a keyword at its last letter, digit or `_`;
//! a word glued after another token then fails the printing rule
//! (`crate::gate::printed`). recant-smt lexes apart (`llvm_lex`). This
//! module uses `std` alone (the differential fuzzer of the two gates
//! compiles it as it is).

/// A token of LLVM's lexer, in the form both gates print it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    /// `%name` (`%"name"` too: the quotes dropped).
    Local(String),
    /// `@name`.
    Global(String),
    /// A label `name:` at the start of a line.
    Label(String),
    /// `!name` or `!N`.
    Meta(String),
    /// An attribute group `#N`.
    Group(String),
    /// An integer.
    Int(String),
    /// A keyword, a type or an attribute.
    Word(String),
    /// `"..."`.
    Str(String),
    /// Punctuation.
    Punct(char),
}

impl Tok {
    /// The token as both gates print it.
    pub(crate) fn show(&self) -> String {
        match self {
            Tok::Local(n) => format!("%{n}"),
            Tok::Global(n) => format!("@{n}"),
            Tok::Label(n) => format!("{n}:"),
            Tok::Meta(n) => format!("!{n}"),
            Tok::Group(n) => format!("#{n}"),
            Tok::Int(n) | Tok::Word(n) => n.clone(),
            Tok::Str(s) => format!("\"{s}\""),
            Tok::Punct(c) => c.to_string(),
        }
    }
}

pub(crate) fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-$._".contains(c)
}

#[inline]
fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'$' | b'.' | b'_')
}

/// `n` (digits) if it is LLVM's printing of an id (a `u32`, no leading
/// zero: LLVM reads `%03` as `%3`, #516), else `Err` naming it.
fn id(n: &str) -> Result<String, String> {
    if (n.len() > 1 && n.starts_with('0')) || n.parse::<u32>().is_err() {
        return Err(format!(
            "a number of a name or label not as LLVM prints it: `{n}`"
        ));
    }
    Ok(n.to_string())
}

fn take<'a>(text: &'a str, i: &mut usize, ok: fn(u8) -> bool) -> &'a str {
    let b = text.as_bytes();
    let s = *i;
    while *i < b.len() && ok(b[*i]) {
        *i += 1;
    }
    &text[s..*i]
}

/// The tokens of `text` and whether it is indented; `Err` naming a name
/// outside the alphabet or a character LLVM has no token for.
pub(crate) fn lex(text: &str) -> Result<(bool, Vec<Tok>), String> {
    let b = text.as_bytes();
    let indented = text.chars().next().is_some_and(char::is_whitespace);
    let mut out = Vec::with_capacity((b.len() / 4).min(32));
    let mut i = 0;
    if !indented {
        let mut j = 0;
        let name = take(text, &mut j, name_byte);
        if !name.is_empty() && b.get(j) == Some(&b':') {
            let name = if name.bytes().all(|x| x.is_ascii_digit()) {
                id(name)?
            } else {
                name.to_string()
            };
            out.push(Tok::Label(name));
            i = j + 1;
        }
    }
    while i < b.len() {
        let c = b[i];
        match c {
            _ if c.is_ascii_whitespace() => i += 1,
            b'%' | b'@' => {
                i += 1;
                let name = if b.get(i) == Some(&b'"') {
                    i += 1;
                    let n = take(text, &mut i, |x| x != b'"');
                    if b.get(i) != Some(&b'"') {
                        return Err(format!("an unclosed quoted name `{}\"{n}`", c as char));
                    }
                    i += 1;
                    n.to_string()
                } else if b.get(i).is_some_and(u8::is_ascii_digit) {
                    id(take(text, &mut i, |x| x.is_ascii_digit()))?
                } else {
                    take(text, &mut i, name_byte).to_string()
                };
                if name.is_empty() || !name.bytes().all(name_byte) {
                    return Err(format!(
                        "a name outside [-$._A-Za-z0-9]: `{}\"{name}\"`",
                        c as char
                    ));
                }
                out.push(if c == b'%' {
                    Tok::Local(name)
                } else {
                    Tok::Global(name)
                });
            }
            b'!' => {
                i += 1;
                let n = match b.get(i) {
                    Some(d) if d.is_ascii_digit() => {
                        id(take(text, &mut i, |x| x.is_ascii_digit()))?
                    }
                    _ => take(text, &mut i, name_byte).to_string(),
                };
                out.push(if n.is_empty() {
                    Tok::Punct('!')
                } else {
                    Tok::Meta(n)
                });
            }
            b'#' => {
                i += 1;
                let n = take(text, &mut i, |x| x.is_ascii_digit());
                if !n.is_empty() {
                    out.push(Tok::Group(id(n)?));
                } else {
                    let w = take(text, &mut i, |x| x.is_ascii_alphanumeric() || x == b'_');
                    if !w.starts_with("dbg_") {
                        return Err("a `#` with no attribute group number".to_string());
                    }
                    out.push(Tok::Word(format!("#{w}")));
                }
            }
            b'"' => {
                i += 1;
                let s = take(text, &mut i, |x| x != b'"');
                if b.get(i) != Some(&b'"') {
                    return Err("an unclosed string".to_string());
                }
                i += 1;
                out.push(Tok::Str(s.to_string()));
            }
            b'-' if b.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                let s = i;
                i += 1;
                take(text, &mut i, |x| x.is_ascii_digit());
                out.push(Tok::Int(text[s..i].to_string()));
            }
            _ if c.is_ascii_digit() => {
                let n = take(text, &mut i, |x| x.is_ascii_digit());
                out.push(Tok::Int(n.to_string()));
            }
            b'i' | b'b' if b.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                let s = i;
                i += 1;
                take(text, &mut i, |x| x.is_ascii_digit());
                out.push(Tok::Word(text[s..i].to_string()));
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                let w = take(text, &mut i, |x| x.is_ascii_alphanumeric() || x == b'_');
                out.push(Tok::Word(w.to_string()));
            }
            b'.' if b.get(i..i + 3) == Some(b"...") => {
                out.push(Tok::Word("...".to_string()));
                i += 3;
            }
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b'=' | b':' | b'*' | b'<' | b'>' => {
                out.push(Tok::Punct(c as char));
                i += 1;
            }
            _ => {
                let ch = text[i..].chars().next().unwrap_or(c as char);
                return Err(format!("a character outside LLVM's tokens: `{ch}`"));
            }
        }
    }
    Ok((indented, out))
}
