//! LLVM's lexer over any line of a module (#509's re-check), for the
//! module's text rules (`crate::gate_text`): every line is lexed to its
//! end (after its `;` comment is cut), the lines of every function body
//! included, so no line holds text the rules did not classify. Total: a
//! character that starts no token of these classes is refused by name. A
//! `/` starts none, so no block comment (`/* */`) can open, whatever an
//! LLVM version reads. recant-smt lexes apart (`llvm_lex_line`). This
//! module uses `std` alone (the gates' fuzzer compiles it as it is).

/// A token of a module line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum T {
    /// A label `name:` at column 0.
    Label,
    /// `%`, `@`, `$` or `!` and a name (quoted or not); a `!` with no name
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

/// The tokens of the module line `text` (its comment cut); `indented`
/// lines have no label. `Err` names the character no token starts with.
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
            out.push(T::Label);
            i = j + 1;
        }
    }
    while i < c.len() {
        let x = c[i];
        let start = i;
        i += 1;
        match x {
            ' ' => {}
            '%' | '@' | '$' | '!' if c.get(i) == Some(&'"') => {
                i += 1;
                span(&mut i, &|ch| ch != '"');
                if i == c.len() {
                    return Err("an unclosed quoted name".to_string());
                }
                i += 1;
                out.push(T::Name(x));
            }
            '%' | '@' | '$' | '!' => {
                span(&mut i, &name_char);
                match (i > start + 1, x) {
                    (true, _) => out.push(T::Name(x)),
                    // a bare `!` opens a metadata tuple `!{`: no other
                    // (`! 0 = ...` is a standalone metadata entity in LLVM)
                    (false, '!') if c.get(i) == Some(&'{') => out.push(T::Punct('!')),
                    (false, _) => return Err(format!("a `{x}` with no name")),
                }
            }
            '#' => {
                span(&mut i, &|ch| ch.is_ascii_alphanumeric() || ch == '_');
                if i == start + 1 {
                    return Err("a `#` with no group".to_string());
                }
                out.push(T::Group(c[start..i].iter().collect()));
            }
            '"' => {
                span(&mut i, &|ch| ch != '"');
                if i == c.len() {
                    return Err("an unclosed string".to_string());
                }
                i += 1;
                out.push(T::Str(c[start..i].iter().collect()));
            }
            '0'..='9' | '+' | '-'
                if x.is_ascii_digit() || c.get(i).is_some_and(|d| d.is_ascii_alphanumeric()) =>
            {
                while i < c.len() {
                    let exp = matches!(c[i], '+' | '-') && matches!(c[i - 1], 'e' | 'E');
                    if !(c[i].is_ascii_alphanumeric() || "_.".contains(c[i]) || exp) {
                        break;
                    }
                    i += 1;
                }
                out.push(T::Num);
            }
            _ if x.is_ascii_alphabetic() || x == '_' => {
                span(&mut i, &|ch| {
                    ch.is_ascii_alphanumeric() || "_.".contains(ch)
                });
                out.push(T::Word(c[start..i].iter().collect()));
            }
            '.' if c.get(i) == Some(&'.') && c.get(i + 1) == Some(&'.') => {
                i += 2;
                out.push(T::Ellipsis);
            }
            '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | '=' | ':' | '*' | '|' => {
                out.push(T::Punct(x))
            }
            _ => return Err(format!("a character outside LLVM's tokens: `{x}`")),
        }
    }
    Ok(out)
}
