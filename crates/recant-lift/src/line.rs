//! One line of a function's IR as LLVM's grammar reads it (#503's second
//! re-check): the instruction, then its tail. Every reading of a line goes
//! through [`text`]: the reader's (`crate::parse`), the local arrays'
//! (`crate::local`) and the slice pointers' (`crate::slice_ptr`).
//!
//! - **The comment** starts at the first `;` outside a quoted string
//!   (`"..."`, as in a name `%"a;b"` or a metadata string `!"a;b"`).
//! - **The tail** starts at the first `,` outside quotes and brackets that
//!   `!` follows (after white space, or none). It must be one or more
//!   metadata attachments `, !kind !N` or `, !kind !{...}` (balanced braces,
//!   quote-aware), then the end of the line. Anything else there is a
//!   second instruction LLVM would read (`, !noalias !3 store ...`), and the
//!   line is refused by name. The tail's attachments are dropped: they only
//!   add undefined behaviour or describe the code.
//!
//! Attribute groups (`#N`) are the call's own text, before the tail: the
//! instruction's reader takes them. recant-smt reads the same grammar apart
//! (`llvm_tail`).

/// Why a line's tail is refused.
pub(crate) const REFUSED: &str = "text after a metadata attachment";

/// The instruction text of `raw` (its leading white space kept), without
/// its comment and its attachments; `Err` naming the rest when the tail is
/// not attachments alone.
pub(crate) fn text(raw: &str) -> Result<&str, String> {
    let mut quoted = false;
    let end = raw
        .char_indices()
        .find(|&(_, c)| {
            quoted ^= c == '"';
            c == ';' && !quoted
        })
        .map_or(raw.len(), |(i, _)| i);
    let line = &raw[..end];
    let (mut depth, mut quoted) = (0i32, false);
    for (i, c) in line.char_indices() {
        if c == '"' {
            quoted = !quoted;
        }
        if quoted {
            continue;
        }
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 && line[i + 1..].trim_start().starts_with('!') => {
                attachments(&line[i..])?;
                return Ok(line[..i].trim_end());
            }
            _ => {}
        }
    }
    Ok(line.trim_end())
}

/// `s` is attachments `, !kind !N` or `, !kind !{...}` and white space only.
fn attachments(tail: &str) -> Result<(), String> {
    let refuse = |rest: &str| format!("{REFUSED} (`{}`)", rest.trim());
    let mut s = tail;
    loop {
        s = s.trim_start();
        if s.is_empty() {
            return Ok(());
        }
        let rest = s;
        let kind = s
            .strip_prefix(',')
            .map(str::trim_start)
            .and_then(|s| s.strip_prefix('!'));
        let Some(kind) = kind else {
            return Err(refuse(rest));
        };
        let k = kind
            .find(|c: char| !(c.is_ascii_alphanumeric() || "-$._".contains(c)))
            .unwrap_or(kind.len());
        // a kind's name, then its node `!N` or `!{...}`
        let node = kind[k..].trim_start().strip_prefix('!').filter(|_| k > 0);
        let Some(node) = node else {
            return Err(refuse(rest));
        };
        s = match node.strip_prefix('{') {
            Some(inner) => &inner[braced(inner).ok_or_else(|| refuse(rest))?..],
            None => {
                let n = node
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(node.len());
                if n == 0 {
                    return Err(refuse(rest));
                }
                &node[n..]
            }
        };
    }
}

/// The byte after the `}` that closes a `{` just before `inner`
/// (quote-aware), if any.
fn braced(inner: &str) -> Option<usize> {
    let (mut depth, mut quoted) = (1i32, false);
    for (i, c) in inner.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Why a line with a string that is no name is refused (#503's third
/// re-check).
pub(crate) const NOT_A_NAME: &str = "a quoted string that is not a name";

/// A name of an instruction's text: `%` or `@`, and the name as LLVM means
/// it (the quotes of `%"a b"` dropped).
pub(crate) type Name = (char, String);

/// The names of instruction text `s` (after [`text`]), in order, by LLVM's
/// rule for quotes: a `"` opens a name only right after `%` or `@`, and
/// the name ends at the next `"`. Any other `"` (a string attribute
/// `"x"="y"`, a constant `c"..."`, a quoted label) is `Err`: a reader of a
/// function the local arrays' pass rewrites refuses it, so that no string
/// can hide a name from a scan.
pub(crate) fn names(s: &str) -> Result<Vec<Name>, String> {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            sigil @ (b'%' | b'@') if b.get(i + 1) == Some(&b'"') => {
                let close = s[i + 2..].find('"').map(|e| i + 2 + e);
                let close = close.ok_or_else(|| format!("{NOT_A_NAME}: `{}`", &s[i..]))?;
                out.push((char::from(sigil), s[i + 2..close].to_string()));
                i = close + 1;
            }
            sigil @ (b'%' | b'@') => {
                let n = b[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || b"$._-".contains(c))
                    .count();
                out.push((char::from(sigil), s[i + 1..i + 1 + n].to_string()));
                i += 1 + n;
            }
            b'"' => return Err(format!("{NOT_A_NAME}: `{}`", &s[i..])),
            _ => i += 1,
        }
    }
    Ok(out)
}

/// The value an instruction text defines (`%v = ...`) and its right-hand
/// side, by [`names`]' rule.
pub(crate) fn assignment(s: &str) -> Option<(String, &str)> {
    let t = s.trim_start();
    // `%` first (ASCII): no byte slice of `t` before that check
    let after = t.strip_prefix('%')?;
    let (sigil, name) = names(t).ok()?.into_iter().next()?;
    let len = if after.starts_with('"') {
        name.len() + 3
    } else {
        name.len() + 1
    };
    let rhs = t.get(len..)?.trim_start().strip_prefix('=')?;
    (sigil == '%' && t.starts_with('%')).then(|| (name, rhs.trim()))
}

/// The last `%` or `@` name of operand `t` (`ptr ... %q`), by [`names`].
pub(crate) fn operand(t: &str) -> Option<Name> {
    names(t).ok()?.pop()
}

/// `raw` with each `%` name of `map` (plain or quoted, as [`names`] reads
/// it) replaced by its text: a forwarded value (`crate::local_word`) or a
/// word loaded again (`crate::memory_layout`).
pub(crate) fn renamed(raw: &str, map: &std::collections::HashMap<String, String>) -> String {
    let b = raw.as_bytes();
    let (mut out, mut i, mut last) = (String::new(), 0, 0);
    while i < b.len() {
        if b[i] != b'%' && b[i] != b'@' {
            i += 1;
            continue;
        }
        let (name, end) = if b.get(i + 1) == Some(&b'"') {
            match raw[i + 2..].find('"') {
                Some(e) => (&raw[i + 2..i + 2 + e], i + 3 + e),
                None => break,
            }
        } else {
            let n = b[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || b"$._-".contains(c))
                .count();
            (&raw[i + 1..i + 1 + n], i + 1 + n)
        };
        if let Some(to) = map.get(name).filter(|_| b[i] == b'%') {
            out.push_str(&raw[last..i]);
            out.push_str(to);
            last = end;
        }
        i = end.max(i + 1);
    }
    out.push_str(&raw[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn tails_are_attachments_or_refused() {
        let ok = [
            (
                "  %x = load i32, ptr %p, align 4, !noundef !5",
                "  %x = load i32, ptr %p, align 4",
            ),
            (
                "  store i32 %a, ptr %p, align 4, !noalias !1, !alias.scope !2 ; c",
                "  store i32 %a, ptr %p, align 4",
            ),
            (
                "  call void @f(ptr %p) #7, !noalias !3",
                "  call void @f(ptr %p) #7",
            ),
            (
                "  call void @f(metadata !3), !x !{!\"a;b\", !{!4}}",
                "  call void @f(metadata !3)",
            ),
            (
                "  %y = add i32 %a, %b ; preds = %x, !5",
                "  %y = add i32 %a, %b",
            ),
            ("bb2.i:   ; preds = %start", "bb2.i:"),
            ("  %\"a;b\" = add i32 1, 2", "  %\"a;b\" = add i32 1, 2"),
            ("  br label %b,!prof !9", "  br label %b"),
        ];
        for (raw, want) in ok {
            assert_eq!(text(raw), Ok(want), "{raw}");
        }
        let refused = [
            "  call void @f(ptr %p), !noalias !3 store i32 %a, ptr %p, align 4",
            "  call void @f(ptr %p) #7, !noalias !3 store i32 %a, ptr %p",
            "  store i32 %a, ptr %p, !x !{!\"q\"} store i32 %b, ptr %p",
            "  %x = add i32 %a, %b, !x !5 br label %bb",
            "  %x = load i32, ptr %p, !x !\"a;b\" ; ok",
            "  %x = load i32, ptr %p, !x",
            "  %x = load i32, ptr %p, !x !{!3",
            "  %x = load i32, ptr %p, ! !3",
        ];
        for raw in refused {
            assert!(text(raw).unwrap_err().starts_with(super::REFUSED), "{raw}");
        }
    }

    #[test]
    fn quotes_open_names_only() {
        use super::{NOT_A_NAME, assignment, names};
        let n = |s: &str| {
            names(s).map(|v| {
                v.into_iter()
                    .map(|(c, x)| format!("{c}{x}"))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            n("%\"a b\" = add i32 %c, @\"g;h\""),
            Ok(vec!["%a b".into(), "%c".into(), "@g;h".into()])
        );
        assert_eq!(
            n("i32 %\"memcpy.12.0\", i32 %memcpy.12.0"),
            Ok(vec!["%memcpy.12.0".into(); 2])
        );
        for bad in [
            "i32 \"x\"=\"%\" %c",
            "store [1 x i8] c\"a\", ptr %p",
            "\"lab\":",
            "%\"open",
        ] {
            assert!(names(bad).unwrap_err().starts_with(NOT_A_NAME), "{bad}");
        }
        assert_eq!(
            assignment("  %\"x = y\" = add i32 1, 2"),
            Some(("x = y".into(), "add i32 1, 2"))
        );
        assert_eq!(
            assignment("  %v = load i32, ptr %p"),
            Some(("v".into(), "load i32, ptr %p"))
        );
        assert_eq!(assignment("  store i32 %v, ptr %p"), None);
    }
}
