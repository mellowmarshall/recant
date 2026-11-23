//! The checker's lexer of a line (#503's fourth re-check, #509), written
//! apart from the lifter's (`recant_lift::lex`). Trusted code, with
//! [`crate::llvm_gate`]. A token is its printed text and its shape: each
//! local name `%`, each global but the named ones `@`, each integer `N`,
//! each numbered metadata `!N`. A name holds only `[-$._A-Za-z0-9]`
//! (quoted or not); any other name and any character with no token is
//! refused by name. Total over any text. A token ends where LLVM 23's
//! lexer ends it (#516): a numbered name after its digits (LLVM's printing
//! of the id, else refused), a type `iN` after its digits, a keyword after
//! its last letter, digit or `_`; the printing rule then refuses a word
//! glued to another token. This module uses `std` alone (the gates'
//! differential fuzzer compiles it as it is).

/// The globals a shape names: each is written in full in a shape.
pub(crate) const NAMED: [&str; 7] = [
    "llvm.memcpy.p0.p0.i64",
    "llvm.memcpy.p0.p0.i32",
    "llvm.memset.p0.i64",
    "llvm.memset.p0.i32",
    "llvm.lifetime.start.p0",
    "llvm.lifetime.end.p0",
    "rust_eh_personality",
];

/// A token: its printed form (as both gates print it) and its shape form.
pub(crate) type Token = (String, String);

/// `Err` unless `digits` is LLVM's printing of an id: a `u32` with no
/// leading zero (LLVM reads `%03` as `%3` and wraps above `2^32 - 1`).
fn printed_id(digits: &str) -> Result<(), String> {
    match digits.parse::<u32>() {
        Ok(v) if v.to_string() == digits => Ok(()),
        _ => Err(format!(
            "a number of a name or label not as LLVM prints it: `{digits}`"
        )),
    }
}

/// The tokens of `line` and whether it is indented, or why LLVM's lexer
/// would read it otherwise than any shape (a name outside the alphabet, a
/// character with no token). Total over any text.
pub(crate) fn tokens(line: &str) -> Result<(bool, Vec<Token>), String> {
    let alpha = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '$' | '.' | '_');
    let indented = line.starts_with(char::is_whitespace);
    let mut rest: &str = line;
    let mut out: Vec<Token> = Vec::new();
    if !indented {
        let n = rest.find(|c: char| !alpha(c)).unwrap_or(rest.len());
        if n > 0 && rest[n..].starts_with(':') {
            if rest[..n].bytes().all(|b| b.is_ascii_digit()) {
                printed_id(&rest[..n])?;
            }
            out.push((format!("{}:", &rest[..n]), "L:".to_string()));
            rest = &rest[n + 1..];
        }
    }
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let Some(c) = rest.chars().next() else {
            return Ok((indented, out));
        };
        let span = |ok: &dyn Fn(char) -> bool, from: usize| {
            from + rest[from..]
                .find(|c: char| !ok(c))
                .unwrap_or(rest.len() - from)
        };
        let (len, tok): (usize, Token) = match c {
            '%' | '@' => {
                let (len, name) = if rest[1..].starts_with('"') {
                    let close = rest[2..]
                        .find('"')
                        .ok_or(format!("an unclosed quoted name `{rest}`"))?;
                    (close + 3, &rest[2..close + 2])
                } else {
                    // a numbered name ends at its digits (LLVM's `%N`)
                    let numbered = rest[1..].starts_with(|d: char| d.is_ascii_digit());
                    let e = span(
                        if numbered {
                            &|d: char| d.is_ascii_digit()
                        } else {
                            &alpha
                        },
                        1,
                    );
                    if numbered {
                        printed_id(&rest[1..e])?;
                    }
                    (e, &rest[1..e])
                };
                if name.is_empty() || !name.chars().all(alpha) {
                    return Err(format!("a name outside [-$._A-Za-z0-9]: `{c}\"{name}\"`"));
                }
                let shape = match c {
                    '%' => "%".to_string(),
                    _ if NAMED.contains(&name) => format!("@{name}"),
                    _ => "@".to_string(),
                };
                (len, (format!("{c}{name}"), shape))
            }
            '!' => {
                let numbered = rest[1..].starts_with(|d: char| d.is_ascii_digit());
                let e = span(
                    if numbered {
                        &|d: char| d.is_ascii_digit()
                    } else {
                        &alpha
                    },
                    1,
                );
                let name = &rest[1..e];
                if numbered {
                    printed_id(name)?;
                }
                let shape = match name {
                    "" => "!",
                    _ if name.chars().all(|d| d.is_ascii_digit()) => "!N",
                    _ => rest[..e].as_ref(),
                };
                (e, (rest[..e].to_string(), shape.to_string()))
            }
            '#' => {
                let e = span(&|c| c.is_ascii_digit(), 1);
                if e > 1 {
                    printed_id(&rest[1..e])?;
                    (e, (rest[..e].to_string(), "#".to_string()))
                } else if rest[1..].starts_with("dbg_") {
                    // a debug record: its word, `#` and all
                    let e = span(&|c| c.is_ascii_alphanumeric() || c == '_', 1);
                    (e, (rest[..e].to_string(), rest[..e].to_string()))
                } else {
                    return Err("a `#` with no attribute group number".to_string());
                }
            }
            '"' => {
                let close = rest[1..].find('"').ok_or("an unclosed string")?;
                (
                    close + 2,
                    (rest[..close + 2].to_string(), "STRING".to_string()),
                )
            }
            '-' | '0'..='9' if c != '-' || rest[1..].starts_with(|d: char| d.is_ascii_digit()) => {
                let e = span(&|c| c.is_ascii_digit(), 1);
                (e, (rest[..e].to_string(), "N".to_string()))
            }
            // LLVM ends a type `iN` (`bN`) after its digits and a keyword
            // after its last letter, digit or `_`
            'i' | 'b' if rest[1..].starts_with(|d: char| d.is_ascii_digit()) => {
                let e = span(&|c| c.is_ascii_digit(), 1);
                (e, (rest[..e].to_string(), rest[..e].to_string()))
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let e = span(&|c| c.is_ascii_alphanumeric() || c == '_', 1);
                (e, (rest[..e].to_string(), rest[..e].to_string()))
            }
            '.' if rest.starts_with("...") => (3, ("...".to_string(), "...".to_string())),
            '(' | ')' | '[' | ']' | '{' | '}' | ',' | '=' | ':' | '*' | '<' | '>' => {
                (1, (c.to_string(), c.to_string()))
            }
            _ => return Err(format!("a character outside LLVM's tokens: `{c}`")),
        };
        out.push(tok);
        rest = &rest[len..];
    }
}
