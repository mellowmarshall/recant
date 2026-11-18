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

/// `n` (digits) if it is LLVM's printing of an id (a `u32`, no leading
/// zero: LLVM reads `%03` as `%3`, #516), else `Err` naming it.
fn id(n: String) -> Result<String, String> {
    if (n.len() > 1 && n.starts_with('0')) || n.parse::<u32>().is_err() {
        return Err(format!(
            "a number of a name or label not as LLVM prints it: `{n}`"
        ));
    }
    Ok(n)
}

/// The tokens of `text` and whether it is indented; `Err` naming a name
/// outside the alphabet or a character LLVM has no token for. Total: it
/// reads characters, never a byte slice before a check.
pub(crate) fn lex(text: &str) -> Result<(bool, Vec<Tok>), String> {
    let chars: Vec<char> = text.chars().collect();
    let indented = chars.first().is_some_and(|c| c.is_whitespace());
    let mut out = Vec::new();
    let mut i = 0;
    let take = |i: &mut usize, ok: &dyn Fn(char) -> bool| -> String {
        let s = *i;
        while *i < chars.len() && ok(chars[*i]) {
            *i += 1;
        }
        chars[s..*i].iter().collect()
    };
    if !indented {
        let mut j = 0;
        let name = take(&mut j, &name_char);
        if !name.is_empty() && chars.get(j) == Some(&':') {
            let name = match name.bytes().all(|b| b.is_ascii_digit()) {
                true => id(name)?,
                false => name,
            };
            out.push(Tok::Label(name));
            i = j + 1;
        }
    }
    while i < chars.len() {
        let c = chars[i];
        match c {
            _ if c.is_ascii_whitespace() => i += 1,
            '%' | '@' => {
                i += 1;
                let name = if chars.get(i) == Some(&'"') {
                    i += 1;
                    let n = take(&mut i, &|c| c != '"');
                    if chars.get(i) != Some(&'"') {
                        return Err(format!("an unclosed quoted name `{c}\"{n}`"));
                    }
                    i += 1;
                    n
                } else if chars.get(i).is_some_and(char::is_ascii_digit) {
                    // LLVM ends a numbered name at its digits
                    id(take(&mut i, &|c| c.is_ascii_digit()))?
                } else {
                    take(&mut i, &name_char)
                };
                if name.is_empty() || !name.chars().all(name_char) {
                    return Err(format!("a name outside [-$._A-Za-z0-9]: `{c}\"{name}\"`"));
                }
                out.push(if c == '%' {
                    Tok::Local(name)
                } else {
                    Tok::Global(name)
                });
            }
            '!' => {
                i += 1;
                let n = match chars.get(i) {
                    Some(d) if d.is_ascii_digit() => id(take(&mut i, &|c| c.is_ascii_digit()))?,
                    _ => take(&mut i, &name_char),
                };
                out.push(if n.is_empty() {
                    Tok::Punct('!')
                } else {
                    Tok::Meta(n)
                });
            }
            '#' => {
                i += 1;
                let n = take(&mut i, &|c| c.is_ascii_digit());
                if !n.is_empty() {
                    out.push(Tok::Group(id(n)?));
                } else {
                    // a debug record (`#dbg_value`): a word with its `#`
                    let w = take(&mut i, &|c| c.is_ascii_alphanumeric() || c == '_');
                    if !w.starts_with("dbg_") {
                        return Err("a `#` with no attribute group number".to_string());
                    }
                    out.push(Tok::Word(format!("#{w}")));
                }
            }
            '"' => {
                i += 1;
                let s = take(&mut i, &|c| c != '"');
                if chars.get(i) != Some(&'"') {
                    return Err("an unclosed string".to_string());
                }
                i += 1;
                out.push(Tok::Str(s));
            }
            '-' if chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()) => {
                i += 1;
                out.push(Tok::Int(format!(
                    "-{}",
                    take(&mut i, &|c| c.is_ascii_digit())
                )));
            }
            _ if c.is_ascii_digit() => out.push(Tok::Int(take(&mut i, &|c| c.is_ascii_digit()))),
            // a type `iN` (`bN`) ends at its digits, a keyword at its last
            // letter, digit or `_`, as in LLVM's lexer
            'i' | 'b' if chars.get(i + 1).is_some_and(char::is_ascii_digit) => {
                i += 1;
                let n = take(&mut i, &|c| c.is_ascii_digit());
                out.push(Tok::Word(format!("{c}{n}")));
            }
            _ if c.is_ascii_alphabetic() || c == '_' => out.push(Tok::Word(take(&mut i, &|c| {
                c.is_ascii_alphanumeric() || c == '_'
            }))),
            '.' if chars.get(i..i + 3) == Some(&['.', '.', '.']) => {
                out.push(Tok::Word("...".to_string()));
                i += 3;
            }
            '(' | ')' | '[' | ']' | '{' | '}' | ',' | '=' | ':' | '*' | '<' | '>' => {
                out.push(Tok::Punct(c));
                i += 1;
            }
            _ => return Err(format!("a character outside LLVM's tokens: `{c}`")),
        }
    }
    Ok((indented, out))
}
