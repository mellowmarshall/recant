//! The checker's lexer of any module line (#509's re-check, #516), written
//! apart from the lifter's (`recant_lift::lex_line`). Trusted code, with
//! [`crate::llvm_gate_text`]. Every line of the module (its comment cut)
//! is read to its end into tokens of these classes; a byte that starts
//! none is refused by name. `/` starts none: no block comment can open,
//! whatever an LLVM version reads. This module uses `std` alone.
//!
//! A token ends where LLVM 23.1.1's `LLLexer` ends it: `%N`, `@N`, `!N`,
//! `#N` and an integer after their digits, a type `iN` (`bN`) after its
//! digits, a keyword after its last letter, digit or `_`. A token that is
//! no punctuation must be followed by a space, punctuation or the line's
//! end ([`GLUE`]), but the word `c` by its string. An id (the digits of
//! `%N`, `@N`, `!N`, `#N` or a label `N:`) has no leading zero and is at
//! most `2^32 - 1` ([`ID`]): LLVM reads `#03`, and wraps `#4294967299`,
//! to `#3`.

/// The refusal of two tokens with no space between them.
pub(crate) const GLUE: &str = "two tokens with no space between them";
/// The refusal of an id not as LLVM prints its number.
pub(crate) const ID: &str = "a number of a name or label not as LLVM prints it";

/// A token: its class and its text. Classes: `L` a label `name:` at
/// column 0, `%` `@` `!` a name (a bare `!`, class `p`, only before
/// `{`), `#` a group or a debug record, `"` a
/// string, `0` a number, `w` a word, `.` `...`, `p` punctuation.
pub(crate) type Tok<'a> = (u8, &'a str);

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-$._".contains(&b)
}

const PUNCT: &[u8] = b"()[]{}<>,=:*|";

/// `digits` read as an id: LLVM's printing of a `u32`.
fn id(digits: &str) -> Result<(), String> {
    let canonical = digits.parse::<u32>().is_ok_and(|v| v.to_string() == digits);
    if canonical {
        Ok(())
    } else {
        Err(format!("{ID}: `{digits}`"))
    }
}

/// The tokens of the module line `s` (its comment cut); an `indented`
/// line has no label. `Err` names the byte no token starts with, a glued
/// pair, or an id not as LLVM prints it.
pub(crate) fn tokens(s: &str, indented: bool) -> Result<Vec<Tok<'_>>, String> {
    let b = s.as_bytes();
    let end_of = |from: usize, ok: &dyn Fn(u8) -> bool| {
        from + b[from..].iter().take_while(|x| ok(**x)).count()
    };
    let digit_at = |at: usize| b.get(at).is_some_and(u8::is_ascii_digit);
    let mut out = Vec::new();
    let mut at = 0;
    if !indented {
        let e = end_of(0, &name_byte);
        if e > 0 && b.get(e) == Some(&b':') {
            if b[..e].iter().all(u8::is_ascii_digit) {
                id(&s[..e])?;
            }
            out.push((b'L', &s[..=e]));
            at = e + 1;
        }
    }
    while at < b.len() {
        let c = b[at];
        let next = b.get(at + 1).copied();
        let e = match c {
            b' ' => {
                at += 1;
                continue;
            }
            b'%' | b'@' | b'!' if next == Some(b'"') => {
                let inner = &s[at + 2..];
                let close = inner.find('"').ok_or("an unclosed quoted name")?;
                if c != b'!' && close == 0 {
                    return Err(format!("a `{}` with no name", c as char));
                }
                if c != b'!' {
                    let mut rem = &inner.as_bytes()[..close];
                    while let Some((&first, tail)) = rem.split_first() {
                        if first == b'\\' {
                            if let Some(after) = tail.strip_prefix(b"\\") {
                                rem = after;
                                continue;
                            }
                            if tail.starts_with(b"00") {
                                return Err("a NUL byte in a quoted name".to_string());
                            }
                        }
                        rem = tail;
                    }
                }
                at + 3 + close
            }
            b'%' | b'@' | b'!' | b'#' if digit_at(at + 1) => {
                let e = end_of(at + 1, &|x| x.is_ascii_digit());
                id(&s[at + 1..e])?;
                e
            }
            b'%' | b'@' | b'!' => {
                let e = end_of(at + 1, &name_byte);
                // a bare `!` opens a metadata tuple `!{` and nothing else
                // (LLVM reads `! 0 = ...` as a standalone metadata entity)
                if e == at + 1 && (c != b'!' || next != Some(b'{')) {
                    return Err(format!("a `{}` with no name", c as char));
                }
                if e == at + 1 {
                    out.push((b'p', &s[at..e]));
                    at = e;
                    continue;
                }
                e
            }
            b'#' if s[at + 1..].starts_with("dbg_") => {
                end_of(at + 1, &|x| x.is_ascii_alphanumeric() || x == b'_')
            }
            b'#' => return Err("a `#` with no group".to_string()),
            b'"' => {
                let e = at + 2 + s[at + 1..].find('"').ok_or("an unclosed string")?;
                if b.get(e) == Some(&b':') {
                    return Err("a quoted label (LLVM reads `\"...\":` as one)".to_string());
                }
                e
            }
            b'0'..=b'9' | b'+' | b'-' => number(s, at)?,
            b'i' | b'b' if digit_at(at + 1) => end_of(at + 1, &|x| x.is_ascii_digit()),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let e = end_of(at + 1, &|x| x.is_ascii_alphanumeric() || x == b'_');
                let w = &s[at..e];
                if w.starts_with("cc") && !matches!(w, "cc" | "ccc") {
                    return Err(format!("a word LLVM cuts after `cc`: `{w}`"));
                }
                e
            }
            b'.' if s[at..].starts_with("...") => at + 3,
            b'$' => return Err("a `$` (a comdat name or label: rustc writes none)".to_string()),
            _ if PUNCT.contains(&c) => at + 1,
            _ => {
                return Err(format!(
                    "a character outside LLVM's tokens: `{}`",
                    c as char
                ));
            }
        };
        let class = match c {
            b'%' | b'@' | b'!' | b'#' | b'"' | b'.' => c,
            b'0'..=b'9' | b'+' | b'-' => b'0',
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => b'w',
            _ => b'p',
        };
        let after = b.get(e).copied();
        let spaced = after.is_none_or(|x| x == b' ' || PUNCT.contains(&x));
        if class != b'p' && !spaced && !(&s[at..e] == "c" && after == Some(b'"')) {
            let to = (e + 12).min(b.len());
            return Err(format!("{GLUE}: `{}`", &s[at..to]));
        }
        out.push((class, &s[at..e]));
        at = e;
    }
    Ok(out)
}

/// The end of the number at `from` as LLVM 23 ends it: `+inf`, `-inf`;
/// `0x`, a kind letter of `KLMHR` or none, hex digits; else `-`? digits,
/// and after a `.` digits and an exponent (`e`, a sign, digits) when a
/// digit follows the `e` or its sign.
fn number(s: &str, from: usize) -> Result<usize, String> {
    let b = s.as_bytes();
    let run = |at: usize, ok: fn(&u8) -> bool| at + b[at..].iter().take_while(|x| ok(x)).count();
    let body = from + usize::from(matches!(b[from], b'+' | b'-'));
    if body > from && s[body..].starts_with("inf") {
        return Ok(body + 3);
    }
    if b[from] == b'+' || !b.get(body).is_some_and(u8::is_ascii_digit) {
        return Err(format!("a `{}` that starts no number", b[from] as char));
    }
    if body == from && s[from..].starts_with("0x") {
        let k = from + 2 + usize::from(b.get(from + 2).is_some_and(|x| b"KLMHR".contains(x)));
        let e = run(k, u8::is_ascii_hexdigit);
        return if e > k {
            Ok(e)
        } else {
            Err("a `0x` with no hex digit".to_string())
        };
    }
    let mut e = run(body, u8::is_ascii_digit);
    if b.get(e) == Some(&b'.') {
        e = run(e + 1, u8::is_ascii_digit);
        if matches!(b.get(e), Some(b'e' | b'E')) {
            let d = e + 1 + usize::from(matches!(b.get(e + 1), Some(b'+' | b'-')));
            if b.get(d).is_some_and(u8::is_ascii_digit) {
                e = run(d, u8::is_ascii_digit);
            }
        }
    }
    Ok(e)
}
