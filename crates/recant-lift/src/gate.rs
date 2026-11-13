//! The gate of a function the local arrays' pass rewrites (#503's fourth
//! re-check): an allow list, not a deny list. Every line of such a
//! function (its `define` line, each label, each body line, its `}`),
//! after the comment cut and the tail parser (`crate::line::text`), must
//! lex into LLVM's tokens ([`lex`]) and match ONE production of
//! [`PRODUCTIONS`], token by token, to its end. Nothing is skipped: an
//! operand is a type, its attributes, and exactly one value token (a local
//! name, a global name or an integer); a constant expression (`(` where a
//! value must be) matches no production. In such a function a name may
//! hold only `[-$._A-Za-z0-9]`, and a line that matches must be byte for
//! byte LLVM's printing of its tokens (single spaces, no quotes), so a
//! split at `" = "`, `' '`, `'@'`, `'('` or a comma reads a gate-passed
//! line as its tokens do.
//!
//! The productions are the line shapes rustc writes in the real functions
//! this form lifts (`chacha20::initial_state`, its three copies) and no
//! more; #509 will grow the list for every function. recant-smt has the
//! same gate, written apart (`llvm_gate`). This module uses `std` alone
//! (the differential fuzzer of the two gates compiles it as it is).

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

/// LLVM's constant-expression opcodes: one of them before `(` names the
/// refusal of a line that holds one (no production takes any).
pub(crate) const CONSTANT_EXPRESSIONS: [&str; 18] = [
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

/// The globals the productions name: none of them is a function's symbol
/// or a copy's side.
const NAMED: [&str; 4] = [
    "llvm.memcpy.p0.p0.i64",
    "llvm.lifetime.start.p0",
    "llvm.lifetime.end.p0",
    "rust_eh_personality",
];

/// The names of the productions, in the order they are tried.
pub(crate) const PRODUCTIONS: [&str; 9] = [
    "define",
    "label",
    "end",
    "alloca",
    "lifetime",
    "memcpy",
    "getelementptr",
    "store",
    "ret",
];

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-$._".contains(c)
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
                let n = take(&mut i, &name_char);
                out.push(if n.is_empty() {
                    Tok::Punct('!')
                } else {
                    Tok::Meta(n)
                });
            }
            '#' => {
                i += 1;
                let n = take(&mut i, &|c| c.is_ascii_digit());
                if n.is_empty() {
                    return Err("a `#` with no attribute group number".to_string());
                }
                out.push(Tok::Group(n));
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
            _ if c.is_ascii_alphabetic() || c == '_' => out.push(Tok::Word(take(&mut i, &|c| {
                c.is_ascii_alphanumeric() || "_.".contains(c)
            }))),
            '(' | ')' | '[' | ']' | '{' | '}' | ',' | '=' | ':' | '*' | '<' | '>' => {
                out.push(Tok::Punct(c));
                i += 1;
            }
            _ => return Err(format!("a character outside LLVM's tokens: `{c}`")),
        }
    }
    Ok((indented, out))
}

/// A cursor over a line's tokens.
struct Cur<'t> {
    t: &'t [Tok],
    i: usize,
}

impl Cur<'_> {
    fn next(&mut self, ok: impl Fn(&Tok) -> bool) -> bool {
        let hit = self.t.get(self.i).is_some_and(ok);
        self.i += usize::from(hit);
        hit
    }
    fn w(&mut self, words: &str) -> bool {
        words
            .split(' ')
            .all(|x| self.next(|t| *t == Tok::Word(x.into())))
    }
    fn p(&mut self, c: char) -> bool {
        self.next(|t| *t == Tok::Punct(c))
    }
    fn local(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Local(_)))
    }
    /// A global that is none of the productions' own names (a function's
    /// symbol, a copy's side).
    fn global(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Global(n) if !NAMED.contains(&n.as_str())))
    }
    fn global_is(&mut self, n: &str) -> bool {
        self.next(|t| *t == Tok::Global(n.into()))
    }
    fn int(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Int(_)))
    }
    fn end(&self) -> bool {
        self.i == self.t.len()
    }
    /// `word(N)`.
    fn wn(&mut self, w: &str) -> bool {
        self.w(w) && self.p('(') && self.int() && self.p(')')
    }
    /// One of rustc's three parameter shapes.
    fn param(&mut self) -> bool {
        let at = self.i;
        let sret = self.w("ptr dead_on_unwind noalias nofree noundef writable writeonly sret")
            && self.p('(')
            && self.p('[')
            && self.int()
            && self.w("x i8")
            && self.p(']')
            && self.p(')')
            && self.w("align")
            && self.int()
            && self.w("captures")
            && self.p('(')
            && self.w("none")
            && self.p(')')
            && self.wn("dereferenceable")
            && self.w("initializes")
            && self.p('(')
            && self.p('(')
            && self.int()
            && self.p(',')
            && self.int()
            && self.p(')')
            && self.p(')')
            && self.local();
        if sret {
            return true;
        }
        self.i = at;
        let read = self.w("ptr noalias nofree noundef readonly captures")
            && self.p('(')
            && self.w("none")
            && self.p(')')
            && self.wn("dereferenceable")
            && self.local();
        if read {
            return true;
        }
        self.i = at;
        self.w("i32 noundef") && self.local()
    }
    /// A copy's side: `ptr noundef nonnull align N dereferenceable(N) v`.
    fn side(&mut self) -> bool {
        self.w("ptr noundef nonnull align")
            && self.int()
            && self.wn("dereferenceable")
            && (self.local() || self.global())
    }
}

/// Does `t` (its line `indented` or not) match production `p`, to its end?
fn production(p: &str, indented: bool, t: &[Tok]) -> bool {
    let mut c = Cur { t, i: 0 };
    let shape = match (p, indented) {
        ("define", false) => {
            let head = c.w("define void") && c.global() && c.p('(') && c.param();
            let mut ok = head;
            while ok && c.p(',') {
                ok = c.param();
            }
            ok && c.p(')')
                && c.w("unnamed_addr")
                && c.next(|t| matches!(t, Tok::Group(_)))
                && c.w("personality ptr")
                && c.global_is("rust_eh_personality")
                && c.next(|t| *t == Tok::Meta("guid".into()))
                && c.next(|t| matches!(t, Tok::Meta(n) if n.chars().all(|d| d.is_ascii_digit())))
                && c.p('{')
        }
        ("label", false) => c.next(|t| matches!(t, Tok::Label(_))),
        ("end", false) => c.p('}'),
        ("alloca", true) => {
            c.local()
                && c.p('=')
                && c.w("alloca")
                && c.p('[')
                && c.int()
                && c.w("x i8")
                && c.p(']')
                && c.p(',')
                && c.w("align")
                && c.int()
        }
        ("lifetime", true) => {
            c.w("call void")
                && (c.global_is("llvm.lifetime.start.p0") || c.global_is("llvm.lifetime.end.p0"))
                && c.p('(')
                && c.w("ptr nonnull")
                && c.local()
                && c.p(')')
        }
        ("memcpy", true) => {
            let _ = c.w("tail");
            c.w("call void")
                && c.global_is("llvm.memcpy.p0.p0.i64")
                && c.p('(')
                && c.side()
                && c.p(',')
                && c.side()
                && c.p(',')
                && c.w("i64")
                && c.int()
                && c.p(',')
                && c.w("i1 false")
                && c.p(')')
        }
        ("getelementptr", true) => {
            c.local()
                && c.p('=')
                && c.w("getelementptr inbounds nuw i8")
                && c.p(',')
                && c.w("ptr")
                && c.local()
                && c.p(',')
                && c.w("i64")
                && c.int()
        }
        ("store", true) => {
            c.w("store i32")
                && c.local()
                && c.p(',')
                && c.w("ptr")
                && c.local()
                && c.p(',')
                && c.w("align")
                && c.int()
        }
        ("ret", true) => c.w("ret void"),
        _ => false,
    };
    shape && c.end()
}

/// Why a line whose tokens match a production is refused when its text is
/// not as LLVM prints them.
pub(crate) const NOT_PRINTED: &str = "a line not as LLVM prints its tokens";

/// The line LLVM's printer writes for `toks`: two spaces before a body
/// line, one space between tokens, none before `(`, `)`, `]` or `,` and
/// none after `(` or `[` (a name unquoted: the alphabet needs no quotes).
fn printed(indented: bool, toks: &[Tok]) -> String {
    let mut out = String::from(if indented { "  " } else { "" });
    let mut glued = true;
    for t in toks {
        if !glued && !matches!(t, Tok::Punct('(' | ')' | ']' | ',')) {
            out.push(' ');
        }
        out.push_str(&t.show());
        glued = matches!(t, Tok::Punct('(' | '['));
    }
    out
}

/// The production line `text` (after `crate::line::text`) matches, and its
/// tokens as both gates print them; `Err` naming why it matches none. A
/// line that matches must also be byte for byte LLVM's printing of its
/// tokens ([`printed`]), so every text split after the gate (`" = "`,
/// `' '`, `'@'`, `'('`, the commas) cuts exactly between the gate's tokens.
pub(crate) fn gate(text: &str) -> Result<(&'static str, Vec<String>), String> {
    let (indented, toks) = lex(text)?;
    if let Some(p) = PRODUCTIONS.iter().find(|p| production(p, indented, &toks)) {
        if text != printed(indented, &toks) {
            return Err(format!("{NOT_PRINTED}: `{}`", text.trim()));
        }
        return Ok((p, toks.iter().map(Tok::show).collect()));
    }
    // an opcode, its flag words, then `(`: a constant expression
    let expr = toks.iter().enumerate().find_map(|(i, t)| match t {
        Tok::Word(x) if CONSTANT_EXPRESSIONS.contains(&x.as_str()) => {
            let next = toks[i + 1..].iter().find(|t| !matches!(t, Tok::Word(_)));
            (next == Some(&Tok::Punct('('))).then(|| x.clone())
        }
        _ => None,
    });
    Err(match expr {
        Some(x) => format!("a constant expression operand (`{x} (`): `{}`", text.trim()),
        None => format!("a line of no allowed shape: `{}`", text.trim()),
    })
}

#[cfg(test)]
mod tests {
    use super::gate;

    #[test]
    fn the_allowed_shapes_and_no_more() {
        let ok = [
            ("start:", "label"),
            ("}", "end"),
            ("  %s = alloca [48 x i8], align 4", "alloca"),
            (
                "  call void @llvm.lifetime.end.p0(ptr nonnull %s)",
                "lifetime",
            ),
            (
                "  tail call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(12) %d, ptr noundef nonnull align 1 dereferenceable(12) @g, i64 12, i1 false)",
                "memcpy",
            ),
            (
                "  %p = getelementptr inbounds nuw i8, ptr %_0, i64 48",
                "getelementptr",
            ),
            ("  store i32 %counter, ptr %p, align 4", "store"),
            ("  ret void", "ret"),
            (
                "define void @f(i32 noundef %c, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %n) unnamed_addr #1 personality ptr @rust_eh_personality !guid !2 {",
                "define",
            ),
        ];
        for (line, p) in ok {
            assert_eq!(gate(line).map(|g| g.0), Ok(p), "{line}");
        }
        for (line, why) in [
            ("  ret void i32", "no allowed shape"),
            ("  ret", "no allowed shape"),
            ("ret void", "no allowed shape"),
            (
                "  store i32 %c, ptr getelementptr inbounds (i8, ptr %p, i64 4), align 4",
                "constant expression",
            ),
            (
                "  %\"a = b\" = getelementptr inbounds nuw i8, ptr %_0, i64 48",
                "a name outside",
            ),
            ("é  ret void", "outside LLVM's tokens"),
            ("  store i32 %c, ptr %p, align", "no allowed shape"),
            ("  %\"open = alloca [4 x i8], align 4", "unclosed"),
            (
                "  %p=getelementptr inbounds nuw i8, ptr %_0, i64 48",
                "not as LLVM prints",
            ),
            ("  %\"s\" = alloca [48 x i8], align 4", "not as LLVM prints"),
            ("\tret void", "not as LLVM prints"),
            ("  ret  void", "not as LLVM prints"),
            (
                "  call void @llvm.lifetime.end.p0 (ptr nonnull %s)",
                "not as LLVM prints",
            ),
        ] {
            assert!(gate(line).unwrap_err().contains(why), "{line}");
        }
    }
}
