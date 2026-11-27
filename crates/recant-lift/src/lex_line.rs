//! LLVM's lexer over any line of a module (#509's re-check, #516), for the
//! module's text rules (`crate::gate_text`): every line is lexed to its
//! end (after its `;` comment is cut), the lines of every function body
//! included, so no line holds text the rules did not classify. Total: a
//! character that starts no token of these classes is refused by name. A
//! `/` starts none, so no block comment (`/* */`) can open, whatever an
//! LLVM version reads. recant-smt lexes apart (`llvm_lex_line`). This
//! module uses `std` alone (the gates' fuzzer compiles it as it is).
//!
//! Each token ends where LLVM 23.1.1's `LLLexer` ends it (#516): a
//! numbered name (`%N`, `@N`, `!N`, `#N`) and an integer at their digits,
//! a type `iN` at its digits, a keyword at its last letter, digit or `_`.
//! Two tokens of which neither is punctuation must have a space between
//! them ([`GLUE`]; rustc's `c"..."` is the one pair it writes glued), so
//! no word hides after a number or a name (`!7define`, `4store`). A
//! numbered name or label is LLVM's printing of its number ([`ID`]): LLVM
//! reads `#03` and `#4294967299` as `#3`.

/// Why two tokens with no space between them are refused.
pub(crate) const GLUE: &str = "two tokens with no space between them";
/// Why a numbered name or label not as LLVM prints its number is refused.
pub(crate) const ID: &str = "a number of a name or label not as LLVM prints it";

/// A token of a module line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum T<'a> {
    /// A label `name:` at column 0.
    Label,
    /// `%`, `@` or `!` and a name (quoted or not); a `!` with no name
    /// is [`T::Punct`] and must open a tuple (`!{`).
    Name(char),
    /// An attribute group `#N`, or a debug record `#dbg_...`.
    Group(&'a str),
    /// A string `"..."`.
    Str(&'a str),
    /// A number: an integer, a float (`1.0e+00`, `0x7FF8...`), `+inf`.
    Num,
    /// A keyword, a type or a field name.
    Word(&'a str),
    /// `...` (a variadic parameter list).
    Ellipsis,
    /// Punctuation: `()[]{}<>,=:*|`.
    Punct(char),
}

#[inline]
fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'$' | b'.' | b'_')
}

#[inline]
fn punct_byte(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>' | b',' | b'=' | b':' | b'*' | b'|'
    )
}

/// The end of the digits from `i`, which must be a number as LLVM prints
/// an id: no leading zero, at most `2^32 - 1` (LLVM wraps a larger one).
fn id(text: &str, i: usize) -> Result<usize, String> {
    let b = text.as_bytes();
    let mut e = i;
    while e < b.len() && b[e].is_ascii_digit() {
        e += 1;
    }
    let n = &text[i..e];
    if (n.len() > 1 && n.starts_with('0')) || n.parse::<u32>().is_err() {
        return Err(format!("{ID}: `{n}`"));
    }
    Ok(e)
}

/// The end of the number at `i` as LLVM ends it: `-`? digits, then a
/// fraction and an exponent (`e` only before a digit), or a hex `0x`
/// with one kind letter of `KLMHR` at most; `+inf` and `-inf`.
fn number(b: &[u8], i: usize) -> Result<usize, String> {
    let digits = |mut from: usize, hex: bool| {
        if hex {
            while from < b.len() && b[from].is_ascii_hexdigit() {
                from += 1;
            }
        } else {
            while from < b.len() && b[from].is_ascii_digit() {
                from += 1;
            }
        }
        from
    };
    let signed = usize::from(matches!(b[i], b'+' | b'-'));
    let at = i + signed;
    if signed == 1 && b[at..].starts_with(b"inf") {
        return Ok(at + 3);
    }
    if b[i] == b'+' || !b.get(at).is_some_and(u8::is_ascii_digit) {
        return Err(format!("a `{}` that starts no number", b[i] as char));
    }
    if signed == 0 && b[at..].starts_with(b"0x") {
        let kind = usize::from(
            b.get(at + 2)
                .is_some_and(|k| matches!(k, b'K' | b'L' | b'M' | b'H' | b'R')),
        );
        let e = digits(at + 2 + kind, true);
        return if e > at + 2 + kind {
            Ok(e)
        } else {
            Err("a `0x` with no hex digit".to_string())
        };
    }
    let mut e = digits(at, false);
    if b.get(e) == Some(&b'.') {
        e = digits(e + 1, false);
        let sign = usize::from(b.get(e + 1).is_some_and(|s| matches!(s, b'+' | b'-')));
        if matches!(b.get(e), Some(b'e' | b'E'))
            && b.get(e + 1 + sign).is_some_and(u8::is_ascii_digit)
        {
            e = digits(e + 1 + sign, false);
        }
    }
    Ok(e)
}

/// The tokens of the module line `text` (its comment cut); `indented`
/// lines have no label. `Err` names the character no token starts with,
/// two tokens glued, or an id not as LLVM prints it.
pub(crate) fn line(text: &str, indented: bool) -> Result<Vec<T<'_>>, String> {
    let mut out = Vec::new();
    line_into(text, indented, &mut out)?;
    Ok(out)
}

/// [`line`], reusing `out`'s buffer across lines.
pub(crate) fn line_into<'a>(
    text: &'a str,
    indented: bool,
    out: &mut Vec<T<'a>>,
) -> Result<(), String> {
    out.clear();
    let b = text.as_bytes();
    let mut i = 0;
    if !indented {
        let mut j = 0;
        while j < b.len() && name_byte(b[j]) {
            j += 1;
        }
        if j > 0 && b.get(j) == Some(&b':') {
            if b[..j].iter().all(u8::is_ascii_digit) {
                id(text, 0)?;
            }
            out.push(T::Label);
            i = j + 1;
        }
    }
    while i < b.len() {
        let x = b[i];
        let start = i;
        i += 1;
        let tok = match x {
            b' ' => continue,
            b'%' | b'@' | b'!' if b.get(i) == Some(&b'"') => {
                let open = i + 1;
                i = open;
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                if i == b.len() {
                    return Err("an unclosed quoted name".to_string());
                }
                if x != b'!' && i == open {
                    return Err(format!("a `{}` with no name", x as char));
                }
                if x != b'!' {
                    let mut k = open;
                    while k < i {
                        if b[k] == b'\\' && b.get(k + 1) == Some(&b'\\') {
                            k += 2;
                        } else if b[k] == b'\\' && b.get(k + 1..k + 3) == Some(b"00") {
                            return Err("a NUL byte in a quoted name".to_string());
                        } else {
                            k += 1;
                        }
                    }
                }
                i += 1;
                T::Name(x as char)
            }
            b'%' | b'@' | b'!' if b.get(i).is_some_and(u8::is_ascii_digit) => {
                i = id(text, i)?;
                T::Name(x as char)
            }
            b'%' | b'@' | b'!' => {
                while i < b.len() && name_byte(b[i]) {
                    i += 1;
                }
                match (i > start + 1, x) {
                    (true, _) => T::Name(x as char),
                    // a bare `!` opens a metadata tuple `!{`: no other
                    // (`! 0 = ...` is a standalone metadata entity in LLVM)
                    (false, b'!') if b.get(i) == Some(&b'{') => T::Punct('!'),
                    (false, _) => return Err(format!("a `{}` with no name", x as char)),
                }
            }
            b'#' if b.get(i).is_some_and(u8::is_ascii_digit) => {
                i = id(text, i)?;
                T::Group(&text[start..i])
            }
            b'#' if b[i..].starts_with(b"dbg_") => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                T::Group(&text[start..i])
            }
            b'#' => return Err("a `#` with no group".to_string()),
            b'"' => {
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                if i == b.len() {
                    return Err("an unclosed string".to_string());
                }
                i += 1;
                if b.get(i) == Some(&b':') {
                    return Err("a quoted label (LLVM reads `\"...\":` as one)".to_string());
                }
                T::Str(&text[start..i])
            }
            b'0'..=b'9' | b'+' | b'-' => {
                i = number(b, start)?;
                T::Num
            }
            _ if x.is_ascii_alphabetic() || x == b'_' => {
                let typed = matches!(x, b'i' | b'b') && b.get(i).is_some_and(u8::is_ascii_digit);
                if typed {
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                }
                let w = &text[start..i];
                if w.starts_with("cc") && w != "cc" && w != "ccc" {
                    return Err(format!("a word LLVM cuts after `cc`: `{w}`"));
                }
                T::Word(w)
            }
            b'.' if b.get(i) == Some(&b'.') && b.get(i + 1) == Some(&b'.') => {
                i += 2;
                T::Ellipsis
            }
            b'$' => return Err("a `$` (a comdat name or label: rustc writes none)".to_string()),
            _ if punct_byte(x) => T::Punct(x as char),
            _ => {
                let ch = text[start..].chars().next().unwrap_or(x as char);
                return Err(format!("a character outside LLVM's tokens: `{ch}`"));
            }
        };
        let glued = !matches!(tok, T::Punct(_))
            && b.get(i).is_some_and(|n| *n != b' ' && !punct_byte(*n))
            && !(matches!(tok, T::Word("c")) && b[i] == b'"');
        if glued {
            let tail: String = text[i..].chars().take(12).collect();
            return Err(format!("{GLUE}: `{}{tail}`", &text[start..i]));
        }
        out.push(tok);
    }
    Ok(())
}
