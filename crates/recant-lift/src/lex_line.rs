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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum T {
    /// A label `name:` at column 0.
    Label,
    /// `%`, `@` or `!` and a name (quoted or not); a `!` with no name
    /// is [`T::Punct`] and must open a tuple (`!{`).
    Name(char),
    /// An attribute group `#N`, or a debug record `#dbg_...`.
    Group(String),
    /// A string `"..."`.
    Str(String),
    /// A number: an integer, a float (`1.0e+00`, `0x7FF8...`), `+inf`.
    Num,
    /// A keyword, a type or a field name.
    Word(String),
    /// `...` (a variadic parameter list).
    Ellipsis,
    /// Punctuation: `()[]{}<>,=:*|`.
    Punct(char),
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-$._".contains(c)
}

fn punct(c: char) -> bool {
    "()[]{}<>,=:*|".contains(c)
}

/// The end of the digits from `i`, which must be a number as LLVM prints
/// an id: no leading zero, at most `2^32 - 1` (LLVM wraps a larger one).
fn id(c: &[char], i: usize) -> Result<usize, String> {
    let e = i + c[i..].iter().take_while(|d| d.is_ascii_digit()).count();
    let n: String = c[i..e].iter().collect();
    if (n.len() > 1 && n.starts_with('0')) || n.parse::<u32>().is_err() {
        return Err(format!("{ID}: `{n}`"));
    }
    Ok(e)
}

/// The end of the number at `i` as LLVM ends it: `-`? digits, then a
/// fraction and an exponent (`e` only before a digit), or a hex `0x`
/// with one kind letter of `KLMHR` at most; `+inf` and `-inf`.
fn number(c: &[char], i: usize) -> Result<usize, String> {
    let digits = |from: usize, hex: bool| {
        from + c[from..]
            .iter()
            .take_while(|d| {
                if hex {
                    d.is_ascii_hexdigit()
                } else {
                    d.is_ascii_digit()
                }
            })
            .count()
    };
    let signed = usize::from(matches!(c[i], '+' | '-'));
    let at = i + signed;
    if c[at..].starts_with(&['i', 'n', 'f']) && signed == 1 {
        return Ok(at + 3);
    }
    if c[i] == '+' || !c.get(at).is_some_and(char::is_ascii_digit) {
        return Err(format!("a `{}` that starts no number", c[i]));
    }
    if signed == 0 && c[at..].starts_with(&['0', 'x']) {
        let kind = usize::from(c.get(at + 2).is_some_and(|k| "KLMHR".contains(*k)));
        let e = digits(at + 2 + kind, true);
        return if e > at + 2 + kind {
            Ok(e)
        } else {
            Err("a `0x` with no hex digit".to_string())
        };
    }
    let mut e = digits(at, false);
    if c.get(e) == Some(&'.') {
        e = digits(e + 1, false);
        let sign = usize::from(c.get(e + 1).is_some_and(|s| "+-".contains(*s)));
        if matches!(c.get(e), Some('e' | 'E'))
            && c.get(e + 1 + sign).is_some_and(char::is_ascii_digit)
        {
            e = digits(e + 1 + sign, false);
        }
    }
    Ok(e)
}

/// The tokens of the module line `text` (its comment cut); `indented`
/// lines have no label. `Err` names the character no token starts with,
/// two tokens glued, or an id not as LLVM prints it.
pub(crate) fn line(text: &str, indented: bool) -> Result<Vec<T>, String> {
    let c: Vec<char> = text.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    let span = |i: &mut usize, ok: &dyn Fn(char) -> bool| {
        while *i < c.len() && ok(c[*i]) {
            *i += 1;
        }
    };
    if !indented {
        let mut j = 0;
        span(&mut j, &name_char);
        if j > 0 && c.get(j) == Some(&':') {
            if c[..j].iter().all(char::is_ascii_digit) {
                id(&c, 0)?;
            }
            out.push(T::Label);
            i = j + 1;
        }
    }
    while i < c.len() {
        let x = c[i];
        let start = i;
        i += 1;
        let tok = match x {
            ' ' => continue,
            '%' | '@' | '!' if c.get(i) == Some(&'"') => {
                let open = i + 1;
                i = open;
                span(&mut i, &|ch| ch != '"');
                if i == c.len() {
                    return Err("an unclosed quoted name".to_string());
                }
                if x == '@' && i == open {
                    return Err("a `@` with no name".to_string());
                }
                if x != '!' {
                    let mut k = open;
                    while k < i {
                        if c[k] == '\\' && c.get(k + 1) == Some(&'\\') {
                            k += 2;
                        } else if c[k] == '\\' && c.get(k + 1..k + 3) == Some(&['0', '0']) {
                            return Err("a NUL byte in a quoted name".to_string());
                        } else {
                            k += 1;
                        }
                    }
                }
                i += 1;
                T::Name(x)
            }
            '%' | '@' | '!' if c.get(i).is_some_and(char::is_ascii_digit) => {
                i = id(&c, i)?;
                T::Name(x)
            }
            '%' | '@' | '!' => {
                span(&mut i, &name_char);
                match (i > start + 1, x) {
                    (true, _) => T::Name(x),
                    // a bare `!` opens a metadata tuple `!{`: no other
                    // (`! 0 = ...` is a standalone metadata entity in LLVM)
                    (false, '!') if c.get(i) == Some(&'{') => T::Punct('!'),
                    (false, _) => return Err(format!("a `{x}` with no name")),
                }
            }
            '#' if c.get(i).is_some_and(char::is_ascii_digit) => {
                i = id(&c, i)?;
                T::Group(c[start..i].iter().collect())
            }
            '#' if c[i..].starts_with(&['d', 'b', 'g', '_']) => {
                span(&mut i, &|ch| ch.is_ascii_alphanumeric() || ch == '_');
                T::Group(c[start..i].iter().collect())
            }
            '#' => return Err("a `#` with no group".to_string()),
            '"' => {
                span(&mut i, &|ch| ch != '"');
                if i == c.len() {
                    return Err("an unclosed string".to_string());
                }
                i += 1;
                if c.get(i) == Some(&':') {
                    return Err("a quoted label (LLVM reads `\"...\":` as one)".to_string());
                }
                T::Str(c[start..i].iter().collect())
            }
            '0'..='9' | '+' | '-' => {
                i = number(&c, start)?;
                T::Num
            }
            _ if x.is_ascii_alphabetic() || x == '_' => {
                let typed = matches!(x, 'i' | 'b') && c.get(i).is_some_and(char::is_ascii_digit);
                if typed {
                    span(&mut i, &|ch| ch.is_ascii_digit());
                } else {
                    span(&mut i, &|ch| ch.is_ascii_alphanumeric() || ch == '_');
                }
                let w: String = c[start..i].iter().collect();
                if w.starts_with("cc") && w != "cc" && w != "ccc" {
                    return Err(format!("a word LLVM cuts after `cc`: `{w}`"));
                }
                T::Word(w)
            }
            '.' if c.get(i) == Some(&'.') && c.get(i + 1) == Some(&'.') => {
                i += 2;
                T::Ellipsis
            }
            '$' => return Err("a `$` (a comdat name or label: rustc writes none)".to_string()),
            _ if punct(x) => T::Punct(x),
            _ => return Err(format!("a character outside LLVM's tokens: `{x}`")),
        };
        let glued = !matches!(tok, T::Punct(_))
            && c.get(i).is_some_and(|n| *n != ' ' && !punct(*n))
            && !(tok == T::Word("c".into()) && c[i] == '"');
        if glued {
            let to = (i + 12).min(c.len());
            let around: String = c[start..to].iter().collect();
            return Err(format!("{GLUE}: `{around}`"));
        }
        out.push(tok);
    }
    Ok(out)
}
