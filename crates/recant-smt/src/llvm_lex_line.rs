//! The checker's lexer of any module line (#509's re-check), written apart
//! from the lifter's (`recant_lift::lex_line`). Trusted code, with
//! [`crate::llvm_gate_text`]. Every line of the module (its comment cut)
//! is read to its end into tokens of these classes; a byte that starts
//! none is refused by name. `/` starts none: no block comment can open,
//! whatever an LLVM version reads. This module uses `std` alone.

/// A token: its class and its text. Classes: `L` a label `name:` at
/// column 0, `%` `@` `$` `!` a name (a bare `!`, class `p`, only before
/// `{`), `#` a group or a debug record, `"` a
/// string, `0` a number, `w` a word, `.` `...`, `p` punctuation.
pub(crate) type Tok<'a> = (u8, &'a str);

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-$._".contains(&b)
}

/// The tokens of the module line `s` (its comment cut); an `indented`
/// line has no label. `Err` names the byte no token starts with.
pub(crate) fn tokens(s: &str, indented: bool) -> Result<Vec<Tok<'_>>, String> {
    let b = s.as_bytes();
    let end_of = |from: usize, ok: &dyn Fn(u8) -> bool| {
        from + b[from..].iter().take_while(|x| ok(**x)).count()
    };
    let mut out = Vec::new();
    let mut at = 0;
    if !indented {
        let e = end_of(0, &name_byte);
        if e > 0 && b.get(e) == Some(&b':') {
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
            b'%' | b'@' | b'$' | b'!' if next == Some(b'"') => {
                let close = s[at + 2..].find('"').ok_or("an unclosed quoted name")?;
                at + 3 + close
            }
            b'%' | b'@' | b'$' | b'!' => {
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
            b'#' => {
                let e = end_of(at + 1, &|x| x.is_ascii_alphanumeric() || x == b'_');
                if e == at + 1 {
                    return Err("a `#` with no group".to_string());
                }
                e
            }
            b'"' => at + 2 + s[at + 1..].find('"').ok_or("an unclosed string")?,
            b'0'..=b'9' => number(b, at),
            b'+' | b'-' if next.is_some_and(|x| x.is_ascii_alphanumeric()) => number(b, at),
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => end_of(at + 1, &|x| {
                x.is_ascii_alphanumeric() || x == b'_' || x == b'.'
            }),
            b'.' if s[at..].starts_with("...") => at + 3,
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>' | b',' | b'=' | b':' | b'*'
            | b'|' => at + 1,
            _ => {
                return Err(format!(
                    "a character outside LLVM's tokens: `{}`",
                    c as char
                ));
            }
        };
        let class = match c {
            b'%' | b'@' | b'$' | b'!' | b'#' | b'"' | b'.' => c,
            b'0'..=b'9' | b'+' | b'-' => b'0',
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => b'w',
            _ => b'p',
        };
        out.push((class, &s[at..e]));
        at = e;
    }
    Ok(out)
}

/// The end of the number at `from`: digits, letters, `_` and `.`, and a
/// sign after an exponent's `e`.
fn number(b: &[u8], from: usize) -> usize {
    let mut e = from + 1;
    while e < b.len() {
        let sign = matches!(b[e], b'+' | b'-') && matches!(b[e - 1], b'e' | b'E');
        if !(b[e].is_ascii_alphanumeric() || b[e] == b'_' || b[e] == b'.' || sign) {
            break;
        }
        e += 1;
    }
    e
}
