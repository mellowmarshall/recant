//! The instructions [`crate::llvm_fixed`]'s walk reads (#1031), parsed
//! from their text once, before the walk (a line that does not parse is
//! refused when the walk runs it, not before): trusted code, written
//! apart from the lifter's (`recant_lift::fixed_walk` reads each line as
//! it runs it).

/// An operand as written: a local `%x`, a global `@g`, `null`, `undef`
/// (a `select` arm, #1025), or a literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opnd {
    Local(String),
    Global(String),
    Null,
    Undef,
    Lit(i128),
}

/// A line of a block, parsed.
#[derive(Clone, Debug)]
pub(crate) enum Ins {
    /// `%d = phi T [ v, %l ], ...`: `None` type for `ptr`.
    Phi(String, Option<u32>, Vec<(Opnd, String)>),
    /// `%d = alloca [N x i8], align A`.
    Alloca(String, u32),
    /// `%d = getelementptr [inbounds] [nuw] S, ptr p, IX i`: stride,
    /// flags (inbounds, nuw), base, index type, index.
    Gep(String, i64, (bool, bool), Opnd, String, Opnd),
    /// `%d = load iW, ptr p, align A`.
    Load(String, u32, Opnd),
    /// `store iW v, ptr p, align A`.
    Store(u32, Opnd, Opnd),
    /// An integer instruction `%d = rhs`: opcode, flags, operand width,
    /// result width, operands; `rhs` as written.
    Int(String, Op, String),
    /// `[tail] call void @name(args)`: the callee and its arguments.
    Void(String, Vec<String>),
    /// `ret void` or `ret T v`.
    Ret(Option<(String, Opnd)>),
    /// `br label %l`.
    Jump(String),
    /// `br i1 c, label %t, label %f`.
    Branch(Opnd, String, String),
    /// `unreachable`.
    Unreachable,
}

/// An integer instruction's reading.
#[derive(Clone, Debug)]
pub(crate) struct Op {
    pub(crate) code: String,
    pub(crate) flags: Vec<String>,
    /// `icmp`'s predicate.
    pub(crate) pred: String,
    /// The operands' width (`None`: `ptr`), the result's.
    pub(crate) width: Option<u32>,
    pub(crate) result: u32,
    pub(crate) args: Vec<Opnd>,
}

/// The width of `iN`.
pub(crate) fn int_type(t: &str) -> Option<u32> {
    let w: u32 = t.strip_prefix('i')?.parse().ok()?;
    [1, 8, 16, 32, 64].contains(&w).then_some(w)
}

/// Operand `t` as written (a trailing `,` dropped).
pub(crate) fn opnd(t: &str) -> Result<Opnd, String> {
    let t = t.trim().trim_end_matches(',');
    if let Some(n) = t.strip_prefix('%') {
        return Ok(Opnd::Local(n.to_string()));
    }
    if let Some(g) = t.strip_prefix('@') {
        return Ok(Opnd::Global(g.to_string()));
    }
    match t {
        "null" => Ok(Opnd::Null),
        "undef" => Ok(Opnd::Undef),
        "true" => Ok(Opnd::Lit(1)),
        "false" => Ok(Opnd::Lit(0)),
        _ => t
            .parse()
            .map(Opnd::Lit)
            .map_err(|_| format!("an operand `{t}` the walk does not read")),
    }
}

fn ty(t: &str) -> Result<u32, String> {
    int_type(t.trim_end_matches(',')).ok_or_else(|| format!("a type `{t}`"))
}

fn mem_ty(t: &str) -> Result<u32, String> {
    let t = t.trim_end_matches(',');
    if t == "i128" { Ok(128) } else { ty(t) }
}

const BINARY: [(&str, &[&str]); 10] = [
    ("add", &["nuw", "nsw"]),
    ("sub", &["nuw", "nsw"]),
    ("mul", &["nuw", "nsw"]),
    ("shl", &["nuw", "nsw"]),
    ("lshr", &["exact"]),
    ("ashr", &["exact"]),
    ("sdiv", &["exact"]),
    ("and", &[]),
    ("or", &["disjoint"]),
    ("xor", &[]),
];

const CASTS: [(&str, &[&str]); 3] = [
    ("zext", &["nneg"]),
    ("sext", &[]),
    ("trunc", &["nuw", "nsw"]),
];

/// The flags `ok` names from `w[at]` on, and the words after them.
fn flagged<'a>(w: &'a [&'a str], at: usize, ok: &[&str]) -> (Vec<String>, &'a [&'a str]) {
    let n = w[at..].iter().take_while(|x| ok.contains(x)).count();
    (
        w[at..at + n].iter().map(|s| s.to_string()).collect(),
        &w[at + n..],
    )
}

/// The integer instruction of words `w`, or `None` for another kind.
fn int(w: &[&str]) -> Result<Option<Op>, String> {
    let op = |code: &str, flags, pred: &str, width, result, args| Op {
        code: code.to_string(),
        flags,
        pred: pred.to_string(),
        width,
        result,
        args,
    };
    if let Some((c, ok)) = BINARY.iter().find(|(c, _)| *c == w[0]) {
        let (fl, r) = flagged(w, 1, ok);
        let [t, a, b] = r else {
            return Err(format!("`{c}` of another shape"));
        };
        if *t == "i128" {
            let wide = [
                "add", "mul", "lshr", "ashr", "shl", "and", "or", "sub", "sdiv",
            ];
            if !wide.contains(c) {
                return Err(format!("an instruction the walk does not take: `{c} i128`"));
            }
            return Ok(Some(op(
                c,
                fl,
                "",
                Some(128),
                128,
                vec![opnd(a)?, opnd(b)?],
            )));
        }
        let x = ty(t)?;
        return Ok(Some(op(c, fl, "", Some(x), x, vec![opnd(a)?, opnd(b)?])));
    }
    if let Some((c, ok)) = CASTS.iter().find(|(c, _)| *c == w[0]) {
        let (fl, r) = flagged(w, 1, ok);
        let [j, a, "to", k] = r else {
            return Err(format!("`{c}` of another shape"));
        };
        if *j == "i128" || *k == "i128" {
            let (jw, kw) = match (*c, *j, *k) {
                ("zext", "i64", "i128") => (64, 128),
                ("zext", "i32", "i128") => (32, 128),
                ("zext", "i1", "i128") => (1, 128),
                ("sext", "i64", "i128") => (64, 128),
                ("sext", "i32", "i128") => (32, 128),
                ("trunc", "i128", "i64") => (128, 64),
                ("trunc", "i128", "i32") => (128, 32),
                _ => return Err(format!("an instruction the walk does not take: `{c} i128`")),
            };
            return Ok(Some(op(c, fl, "", Some(jw), kw, vec![opnd(a)?])));
        }
        return Ok(Some(op(c, fl, "", Some(ty(j)?), ty(k)?, vec![opnd(a)?])));
    }
    match w[0] {
        "freeze" => {
            let [t, a] = &w[1..] else {
                return Err("`freeze` of another shape".into());
            };
            let x = ty(t)?;
            Ok(Some(op(
                "freeze",
                Vec::new(),
                "",
                Some(x),
                x,
                vec![opnd(a)?],
            )))
        }
        "icmp" => {
            let (fl, r) = flagged(w, 1, &["samesign"]);
            let [p, t, a, b] = r else {
                return Err("`icmp` of another shape".into());
            };
            if *t == "i128" {
                if ["ult", "slt", "sge"].contains(p) && fl.is_empty() {
                    return Ok(Some(op(
                        "icmp",
                        fl,
                        p,
                        Some(128),
                        1,
                        vec![opnd(a)?, opnd(b)?],
                    )));
                }
                return Err(format!(
                    "an instruction the walk does not take: `icmp {p} i128`"
                ));
            }
            let width = if *t == "ptr" { None } else { Some(ty(t)?) };
            Ok(Some(op("icmp", fl, p, width, 1, vec![opnd(a)?, opnd(b)?])))
        }
        "extractvalue" => {
            let ["{", "i32,", "i1", "}", agg, idx] = &w[1..] else {
                return Err("`extractvalue` of another shape".into());
            };
            let res = match *idx {
                "0" => 32,
                "1" => 1,
                _ => return Err("`extractvalue` of another shape".into()),
            };
            Ok(Some(op(
                "extractvalue",
                Vec::new(),
                "",
                Some(33),
                res,
                vec![opnd(agg)?],
            )))
        }
        "select" => {
            let ["i1", c, t, a, u, b] = &w[1..] else {
                return Err("`select` of another shape".into());
            };
            if t != u {
                return Err("a `select` of two types".into());
            }
            let width = if *t == "ptr" { None } else { Some(mem_ty(t)?) };
            let args = vec![opnd(c)?, opnd(a)?, opnd(b)?];
            Ok(Some(op(
                "select",
                Vec::new(),
                "",
                width,
                width.unwrap_or(0),
                args,
            )))
        }
        _ => Ok(None),
    }
}

/// The arguments between the parentheses after the callee of `t`.
fn args(t: &str) -> Result<(String, Vec<String>), String> {
    let at = t.find('@').ok_or("no callee")?;
    let open = at + t[at..].find('(').ok_or("no arguments")?;
    let inner = crate::llvm_ir::parens(t, open)?;
    let parts = crate::llvm_ir::split_top(inner)
        .into_iter()
        .map(str::to_string)
        .collect();
    Ok((t[at + 1..open].to_string(), parts))
}

/// Line `t` (an instruction, comment and attachments cut) parsed.
pub(crate) fn parse(t: &str) -> Result<Ins, String> {
    let w: Vec<&str> = t.split_whitespace().collect();
    let Some((d, rhs)) = t.split_once(" = ") else {
        return match w.as_slice() {
            ["ret", "void"] => Ok(Ins::Ret(None)),
            ["ret", t, v] => Ok(Ins::Ret(Some((t.to_string(), opnd(v)?)))),
            ["br", "label", l] => Ok(Ins::Jump(l.trim_start_matches('%').to_string())),
            ["br", "i1", c, "label", a, "label", b] => Ok(Ins::Branch(
                opnd(c)?,
                a.trim_end_matches(',').trim_start_matches('%').to_string(),
                b.trim_start_matches('%').to_string(),
            )),
            ["unreachable"] => Ok(Ins::Unreachable),
            ["store", t, v, "ptr", p, "align", _] => Ok(Ins::Store(mem_ty(t)?, opnd(v)?, opnd(p)?)),
            ["call" | "tail", ..] if t.contains("call void @") => {
                let (name, a) = args(t)?;
                Ok(Ins::Void(name, a))
            }
            _ => Err(format!("the walk reaches `{t}`")),
        };
    };
    let d = d
        .trim()
        .strip_prefix('%')
        .ok_or("a definition")?
        .to_string();
    let r: Vec<&str> = rhs.split_whitespace().collect();
    match r[0] {
        "phi" => {
            let width = if r[1] == "ptr" { None } else { Some(ty(r[1])?) };
            let edges = crate::llvm_trip_fold::edges(rhs);
            let edges = edges
                .into_iter()
                .map(|(v, l)| Ok((opnd(&v)?, l)))
                .collect::<Result<_, String>>()?;
            Ok(Ins::Phi(d, width, edges))
        }
        "alloca" => {
            let n = rhs
                .strip_prefix("alloca [")
                .and_then(|s| s.split_once(" x i8]"))
                .map(|p| p.0);
            Ok(Ins::Alloca(
                d,
                n.and_then(|n| n.parse().ok())
                    .ok_or_else(|| format!("`{rhs}`"))?,
            ))
        }
        "getelementptr" => {
            let inb = r.get(1) == Some(&"inbounds");
            let rest = &r[1 + usize::from(inb)..];
            let nuw = rest.first() == Some(&"nuw");
            let rest = &rest[usize::from(nuw)..];
            let (stride, rest) = match rest {
                ["i8,", rest @ ..] => (1, rest),
                [n, "x", "i8],", rest @ ..] => {
                    let n = n.strip_prefix('[').and_then(|n| n.parse().ok());
                    (n.ok_or_else(|| format!("`{rhs}`"))?, rest)
                }
                _ => return Err(format!("`{rhs}`")),
            };
            let ["ptr", p, ix, i] = rest else {
                return Err(format!("`{rhs}`"));
            };
            Ok(Ins::Gep(
                d,
                stride,
                (inb, nuw),
                opnd(p)?,
                ix.to_string(),
                opnd(i)?,
            ))
        }
        "load" => {
            let ["load", t, "ptr", p, "align", _] = r.as_slice() else {
                return Err(format!("`{rhs}`"));
            };
            Ok(Ins::Load(d, mem_ty(t)?, opnd(p)?))
        }
        "call" | "tail" => {
            let at = r
                .iter()
                .position(|x| x.starts_with('@'))
                .filter(|&i| i >= 2)
                .ok_or_else(|| format!("`{rhs}`"))?;
            let w = if r[at - 1] == "}" { 33 } else { ty(r[at - 1])? };
            let op = Op {
                code: "call".into(),
                flags: Vec::new(),
                pred: String::new(),
                width: Some(w),
                result: w,
                args: Vec::new(),
            };
            Ok(Ins::Int(d, op, rhs.to_string()))
        }
        _ => match int(&r)? {
            Some(op) => Ok(Ins::Int(d, op, rhs.to_string())),
            None => Err(format!("an instruction the walk does not take: `{}`", r[0])),
        },
    }
}
