//! The checker's reading of a line's tail, written apart from the lifter's
//! (`recant_lift::line`), #503's second re-check. Trusted code, with
//! [`crate::llvm_ir`]: every line the checker reads goes through [`text`]
//! (`llvm_ir::read_at`, `llvm_alloca`, `llvm_names`, `llvm_slice_ptr`).
//!
//! LLVM's grammar: an instruction, then zero or more metadata attachments
//! `, !kind !node` (LLVM Language Reference, Metadata), then a comment
//! from `;` to the end of the line. A `;` or `,` inside a quoted string
//! (`%"a;b"`, `!"a;b"`) is the string's. So this reading cuts the comment
//! at the first `;` outside quotes, finds the tail at the first `,` outside
//! quotes and brackets with `!` after it (white space between, or none),
//! and requires the tail to be attachments alone: `, !kind !N` or
//! `, !kind !{...}` (braces balanced, quote-aware). Anything after them is
//! a second instruction LLVM reads and the checker would not: the line is
//! refused by name. The attachments are dropped (they add undefined
//! behaviour or describe the code); attribute groups `#N` are part of the
//! instruction before the tail.

/// Why a line's tail is refused.
pub(crate) const REFUSED: &str = "text after a metadata attachment";

/// Where the quoted parts of `s` are: `inside[i]` for each byte.
fn quoted(s: &str) -> Vec<bool> {
    let mut on = false;
    s.bytes()
        .map(|b| {
            let was = on;
            if b == b'"' {
                on = !on;
            }
            was || on
        })
        .collect()
}

/// The text of `raw` as an instruction (leading white space kept, the end
/// trimmed): no comment, no attachments; `Err` when its tail is not
/// attachments alone.
pub(crate) fn text(raw: &str) -> Result<&str, String> {
    let q = quoted(raw);
    let cut = (0..raw.len())
        .find(|&i| raw.as_bytes()[i] == b';' && !q[i])
        .unwrap_or(raw.len());
    let line = &raw[..cut];
    let mut depth = 0i32;
    for (i, b) in line.bytes().enumerate() {
        if q[i] {
            continue;
        }
        depth += match b {
            b'(' | b'[' | b'{' | b'<' => 1,
            b')' | b']' | b'}' | b'>' => -1,
            _ => 0,
        };
        if b == b',' && depth == 0 && line[i + 1..].trim_start().starts_with('!') {
            return match rest(&line[i..]) {
                "" => Ok(line[..i].trim_end()),
                left => Err(format!("{REFUSED}: `{}`", left.trim())),
            };
        }
    }
    Ok(line.trim_end())
}

/// What is left of `tail` after its leading attachments.
fn rest(tail: &str) -> &str {
    let mut s = tail.trim_start();
    while let Some(after) = attachment(s) {
        s = after.trim_start();
    }
    s
}

/// `s` after one attachment `, !kind !N` or `, !kind !{...}` at its start.
fn attachment(s: &str) -> Option<&str> {
    let s = s.strip_prefix(',')?.trim_start().strip_prefix('!')?;
    let name = s
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"-$._".contains(b))
        .count();
    if name == 0 {
        return None;
    }
    let node = s[name..].trim_start().strip_prefix('!')?;
    if let Some(body) = node.strip_prefix('{') {
        let q = quoted(body);
        let mut depth = 1i32;
        for (i, b) in body.bytes().enumerate() {
            match b {
                b'{' if !q[i] => depth += 1,
                b'}' if !q[i] => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Some(&body[i + 1..]);
            }
        }
        return None;
    }
    let digits = node.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0).then(|| &node[digits..])
}

/// Why a line with a string that is no name is refused (#503's third
/// re-check).
pub(crate) const NOT_A_NAME: &str = "a quoted string that is not a name";

/// The names of instruction text `s` (after [`text`]): each `(sigil, name)`,
/// `sigil` `%` or `@`, a quoted name without its quotes. LLVM's rule for
/// quotes: a `"` opens a name only right after `%` or `@`, and the name
/// closes at the next `"`. Any other `"` (a string attribute, `c"..."`, a
/// quoted label) is `Err` when `strict`, else skipped to its closing `"`.
fn scan(s: &str, strict: bool) -> Result<Vec<(char, String)>, String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(at) = rest.find(['%', '@', '"']) {
        let (head, tail) = (rest.as_bytes()[at], &rest[at + 1..]);
        if head == b'"' {
            if strict {
                return Err(format!("{NOT_A_NAME}: `{}`", &rest[at..]));
            }
            rest = tail.find('"').map_or("", |e| &tail[e + 1..]);
            continue;
        }
        let sigil = char::from(head);
        if let Some(q) = tail.strip_prefix('"') {
            let Some(e) = q.find('"') else {
                return Err(format!("{NOT_A_NAME}: `{}`", &rest[at..]));
            };
            out.push((sigil, q[..e].to_string()));
            rest = &q[e + 1..];
        } else {
            let e = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || "$._-".contains(c)))
                .unwrap_or(tail.len());
            out.push((sigil, tail[..e].to_string()));
            rest = &tail[e..];
        }
    }
    Ok(out)
}

/// [`scan`], strict: the names of a line of a function the local arrays'
/// reading rewrites (`crate::llvm_alloca`).
pub(crate) fn names(s: &str) -> Result<Vec<(char, String)>, String> {
    scan(s, true)
}

/// [`scan`], a string that is no name skipped: for the rule of one name on
/// any function (`crate::llvm_names`).
pub(crate) fn names_skipping_strings(s: &str) -> Vec<(char, String)> {
    scan(s, false).unwrap_or_default()
}

/// The name `s` defines (`%v = ...`) and the text after its `=`.
pub(crate) fn assigned(s: &str) -> Option<(String, &str)> {
    let t = s.trim_start().strip_prefix('%')?;
    let (name, after) = match t.strip_prefix('"') {
        Some(q) => q.split_once('"').map(|(n, a)| (n.to_string(), a))?,
        None => {
            let e = t
                .find(|c: char| !(c.is_ascii_alphanumeric() || "$._-".contains(c)))
                .unwrap_or(t.len());
            (t[..e].to_string(), &t[e..])
        }
    };
    let rhs = after.trim_start().strip_prefix('=')?;
    Some((name, rhs.trim()))
}

/// The `%` name operand `t` ends with (`ptr ... %q`), if any.
pub(crate) fn last_local(t: &str) -> Option<String> {
    match names(t).ok()?.pop()? {
        ('%', n) => Some(n),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{REFUSED, text};

    #[test]
    fn a_tail_is_attachments_alone() {
        let read = [
            (
                "  %v = load i8, ptr %p, align 1, !range !7, !noundef !2",
                "  %v = load i8, ptr %p, align 1",
            ),
            (
                "  tail call void @g() #3, !noalias !8 ; done",
                "  tail call void @g() #3",
            ),
            (
                "  call void @h(metadata !1), !m !{!\"x;y\"}",
                "  call void @h(metadata !1)",
            ),
            ("start:                ; preds = %a, !3", "start:"),
            ("  %\"p;q\" = xor i32 0, 1", "  %\"p;q\" = xor i32 0, 1"),
            ("  ret i32 %r,!dbg !4", "  ret i32 %r"),
        ];
        for (raw, want) in read {
            assert_eq!(text(raw), Ok(want), "{raw}");
        }
        for raw in [
            "  call void @g(), !noalias !3 store i32 1, ptr %p",
            "  call void @g() #7, !noalias !3 store i32 1, ptr %p",
            "  %a = load i32, ptr %p, !m !{!\"q\"} store i32 2, ptr %p ; c",
            "  store i32 1, ptr %p, !n !1 br label %x",
            "  %a = add i32 1, 2, !m !\"s;t\"",
            "  %a = add i32 1, 2, !m",
            "  %a = add i32 1, 2, !m !{!1",
            "  %a = add i32 1, 2, ! !1",
        ] {
            assert!(text(raw).unwrap_err().starts_with(REFUSED), "{raw}");
        }
    }

    #[test]
    fn a_quote_opens_a_name_only_after_a_sigil() {
        use super::{NOT_A_NAME, assigned, last_local, names};
        let got = names("%\"p q\" = or i32 %r, ptr @\"s;t\"").expect("names");
        assert_eq!(
            got,
            vec![('%', "p q".into()), ('%', "r".into()), ('@', "s;t".into())]
        );
        let same = names("i32 %\"memcpy.7.0\", i32 %memcpy.7.0").expect("names");
        assert_eq!(same[0], same[1]);
        for bad in [
            "i32 \"x\"=\"%\" %c",
            "store [2 x i8] c\"ab\", ptr %q",
            "\"l\":",
            "%\"unclosed",
        ] {
            assert!(names(bad).unwrap_err().starts_with(NOT_A_NAME), "{bad}");
        }
        assert_eq!(
            assigned("  %\"a = b\" = xor i32 1, 2"),
            Some(("a = b".into(), "xor i32 1, 2"))
        );
        assert_eq!(assigned("  store i32 %v, ptr %p"), None);
        assert_eq!(
            last_local("ptr noundef nonnull %\"s t\""),
            Some("s t".into())
        );
    }
}
