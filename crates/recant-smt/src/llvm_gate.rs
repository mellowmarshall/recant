//! The checker's gate of a function `crate::llvm_alloca` rewrites (#503's
//! fourth re-check), written apart from the lifter's (`recant_lift::gate`).
//! Trusted code, with [`crate::llvm_ir`]. An allow list: each line of such
//! a function (the `define` line, each label, each body line, the `}`),
//! after the comment cut and the tail parser (`crate::llvm_tail::text`),
//! lexes into LLVM's tokens ([`tokens`]) and must be one of [`SHAPES`]
//! whole. A line's shape is its tokens with each local name written `%`,
//! each global but the named ones `@`, each integer `N` and each numbered
//! metadata `!N`; the shape must equal an allowed one, so no token is
//! skipped and an operand is one value token (a `(` where a value goes,
//! as in a constant expression, is no allowed shape). In such a function a
//! name holds only `[-$._A-Za-z0-9]`, and a line of an allowed shape must
//! be LLVM's printing of its tokens byte for byte (one space apart, no
//! quotes on a name), so every split of the line's text after the gate
//! cuts it between this gate's tokens.
//!
//! The shapes are the lines rustc writes in the real functions this form
//! lifts (`chacha20::initial_state`, three copies), and no more; #509 will
//! grow the list. This module uses `std` alone (the gates' differential
//! fuzzer compiles it as it is).

/// The globals a shape names: each is written in full in a shape.
const NAMED: [&str; 4] = [
    "llvm.memcpy.p0.p0.i64",
    "llvm.lifetime.start.p0",
    "llvm.lifetime.end.p0",
    "rust_eh_personality",
];

/// The opcodes of LLVM's constant expressions (they name a refusal).
const EXPRESSIONS: [&str; 18] = [
    "getelementptr",
    "bitcast",
    "ptrtoint",
    "inttoptr",
    "addrspacecast",
    "trunc",
    "zext",
    "sext",
    "icmp",
    "select",
    "add",
    "sub",
    "mul",
    "shl",
    "lshr",
    "ashr",
    "and",
    "or",
];

const SIDE_L: &str = "ptr noundef nonnull align N dereferenceable ( N ) %";
const SIDE_G: &str = "ptr noundef nonnull align N dereferenceable ( N ) @";

/// rustc's three parameter shapes.
const PARAMS: [&str; 3] = [
    "ptr dead_on_unwind noalias nofree noundef writable writeonly sret ( [ N x i8 ] ) align N captures ( none ) dereferenceable ( N ) initializes ( ( N , N ) ) %",
    "ptr noalias nofree noundef readonly captures ( none ) dereferenceable ( N ) %",
    "i32 noundef %",
];

/// The allowed shapes of an indented line: (production, shape).
const SHAPES: [(&str, &str); 7] = [
    ("alloca", "% = alloca [ N x i8 ] , align N"),
    (
        "lifetime",
        "call void @llvm.lifetime.start.p0 ( ptr nonnull % )",
    ),
    (
        "lifetime",
        "call void @llvm.lifetime.end.p0 ( ptr nonnull % )",
    ),
    (
        "getelementptr",
        "% = getelementptr inbounds nuw i8 , ptr % , i64 N",
    ),
    ("store", "store i32 % , ptr % , align N"),
    ("ret", "ret void"),
    ("memcpy", "MEMCPY"),
];

/// A token: its printed form (as both gates print it) and its shape form.
type Token = (String, String);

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
                    let e = span(&alpha, 1);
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
                let e = span(&alpha, 1);
                let name = &rest[1..e];
                let shape = match name {
                    "" => "!",
                    _ if name.chars().all(|d| d.is_ascii_digit()) => "!N",
                    _ => rest[..e].as_ref(),
                };
                (e, (rest[..e].to_string(), shape.to_string()))
            }
            '#' => {
                let e = span(&|c| c.is_ascii_digit(), 1);
                if e == 1 {
                    return Err("a `#` with no attribute group number".to_string());
                }
                (e, (rest[..e].to_string(), "#".to_string()))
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
            'a'..='z' | 'A'..='Z' | '_' => {
                let e = span(&|c| c.is_ascii_alphanumeric() || c == '_' || c == '.', 1);
                (e, (rest[..e].to_string(), rest[..e].to_string()))
            }
            '(' | ')' | '[' | ']' | '{' | '}' | ',' | '=' | ':' | '*' | '<' | '>' => {
                (1, (c.to_string(), c.to_string()))
            }
            _ => return Err(format!("a character outside LLVM's tokens: `{c}`")),
        };
        out.push(tok);
        rest = &rest[len..];
    }
}

/// Does the define line's shape `s` hold rustc's parameters and frame?
fn define(s: &str) -> bool {
    let Some(mid) = s.strip_prefix("define void @ ( ").and_then(|m| {
        m.strip_suffix(" ) unnamed_addr # personality ptr @rust_eh_personality !guid !N {")
    }) else {
        return false;
    };
    let mut left = mid;
    loop {
        let Some(after) = PARAMS.iter().find_map(|p| left.strip_prefix(p)) else {
            return false;
        };
        match after.strip_prefix(" , ") {
            Some(more) => left = more,
            None => return after.is_empty(),
        }
    }
}

/// Is `s` a copy's shape (`[tail] call ... memcpy (SIDE , SIDE , i64 N , i1 false )`)?
fn memcpy(s: &str) -> bool {
    let s = s.strip_prefix("tail ").unwrap_or(s);
    let Some(mid) = s
        .strip_prefix("call void @llvm.memcpy.p0.p0.i64 ( ")
        .and_then(|m| m.strip_suffix(" , i64 N , i1 false )"))
    else {
        return false;
    };
    [SIDE_L, SIDE_G].iter().any(|d| {
        mid.strip_prefix(d)
            .and_then(|r| r.strip_prefix(" , "))
            .is_some_and(|r| r == SIDE_L || r == SIDE_G)
    })
}

/// The text LLVM's printer writes for printed tokens `words`: a body line
/// indented by two spaces, the tokens apart by one space, except that
/// `(`, `)`, `]` and `,` follow the token before them and a token follows
/// `(` or `[` directly.
fn llvm_printed(indented: bool, words: &[&str]) -> String {
    let mut text = String::new();
    if indented {
        text.push_str("  ");
    }
    for (k, w) in words.iter().enumerate() {
        let tight =
            matches!(*w, "(" | ")" | "]" | ",") || (k > 0 && matches!(words[k - 1], "(" | "["));
        if k > 0 && !tight {
            text.push(' ');
        }
        text.push_str(w);
    }
    text
}

/// The production `line` (after `crate::llvm_tail::text`) is, and its
/// tokens printed; `Err` naming why it is none. A line of a production
/// must be LLVM's printing of its tokens byte for byte
/// ([`llvm_printed`]): then the checker's text splits after the gate
/// (`" = "`, `' '`, `'@'`, `'('`, [`crate::llvm_ir::split_top`]) cut the
/// line between the tokens this gate read.
pub(crate) fn gate(line: &str) -> Result<(&'static str, Vec<String>), String> {
    let (indented, toks) = tokens(line)?;
    let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
    let as_printed = llvm_printed(indented, &words) == line;
    let shape: Vec<&str> = toks.iter().map(|t| t.1.as_str()).collect();
    let shape = shape.join(" ");
    let found = match indented {
        false if shape == "L:" => Some("label"),
        false if shape == "}" => Some("end"),
        false if define(&shape) => Some("define"),
        false => None,
        true => SHAPES.iter().find_map(|(p, s)| {
            let hit = match *s {
                "MEMCPY" => memcpy(&shape),
                _ => shape == *s,
            };
            hit.then_some(*p)
        }),
    };
    match found {
        Some(_) if !as_printed => {
            return Err(format!(
                "a line not as LLVM prints its tokens: `{}`",
                line.trim()
            ));
        }
        Some(p) => return Ok((p, toks.into_iter().map(|t| t.0).collect())),
        None => {}
    }
    let names: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
    // an opcode, then its flag words (a word starts with a letter or `_`),
    // then `(`: a constant expression
    let word = |n: &&str| n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let opcode = (0..names.len()).find(|&i| {
        EXPRESSIONS.contains(&names[i])
            && names[i + 1..]
                .iter()
                .find(|n| !word(n))
                .is_some_and(|n| *n == "(")
    });
    match opcode.map(|i| names[i]) {
        Some(w) => Err(format!(
            "a constant expression operand (`{w} (`): `{}`",
            line.trim()
        )),
        None => Err(format!("a line of no allowed shape: `{}`", line.trim())),
    }
}

#[cfg(test)]
mod tests {
    use super::gate;

    #[test]
    fn a_line_is_an_allowed_shape_whole() {
        for (line, p) in [
            ("start:", "label"),
            ("}", "end"),
            ("  %a = alloca [48 x i8], align 4", "alloca"),
            (
                "  call void @llvm.lifetime.start.p0(ptr nonnull %a)",
                "lifetime",
            ),
            (
                "  call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(16) %a, ptr noundef nonnull align 4 dereferenceable(16) @g, i64 16, i1 false)",
                "memcpy",
            ),
            (
                "  %q = getelementptr inbounds nuw i8, ptr %a, i64 16",
                "getelementptr",
            ),
            ("  store i32 %c, ptr %q, align 4", "store"),
            ("  ret void", "ret"),
            (
                "define void @f(ptr noalias nofree noundef readonly captures(none) dereferenceable(32) %key, i32 noundef %c) unnamed_addr #14 personality ptr @rust_eh_personality !guid !328 {",
                "define",
            ),
        ] {
            assert_eq!(gate(line).map(|g| g.0), Ok(p), "{line}");
        }
        for (line, why) in [
            ("  ret void void", "no allowed shape"),
            ("  store i32 %c, ptr %q", "no allowed shape"),
            (
                "  call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(16) %a, ptr noundef nonnull align 4 dereferenceable(16) getelementptr inbounds (i8, ptr @g, i64 4), i64 16, i1 false)",
                "constant expression",
            ),
            (
                "  %\"x = y\" = getelementptr inbounds nuw i8, ptr %a, i64 1",
                "a name outside",
            ),
            ("\u{e9}ret void", "outside LLVM's tokens"),
            (
                "  %a = alloca [48 x i8], align 4, addrspace(5)",
                "no allowed shape",
            ),
            ("  %\"x = alloca [4 x i8]", "unclosed"),
            (
                "  %q =  getelementptr inbounds nuw i8, ptr %a, i64 16",
                "not as LLVM prints",
            ),
            ("  %\"a\" = alloca [48 x i8], align 4", "not as LLVM prints"),
            ("   ret void", "not as LLVM prints"),
            ("start :", "no allowed shape"),
            ("  store i32 %c , ptr %q, align 4", "not as LLVM prints"),
        ] {
            assert!(gate(line).unwrap_err().contains(why), "{line}");
        }
    }
}
