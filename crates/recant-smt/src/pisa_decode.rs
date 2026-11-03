//! The PISA-T encoding read from the ISA spec itself: `spec/isa/isa.bend`'s
//! `encode` function gives, for each instruction constructor, its opcode
//! number and the field helper (`f3`, `fsh`, `fi`, or the raw 26 bits) that
//! places its fields; the helpers' `wcat` bodies give the bit positions.
//! So the opcode table is written once, in the spec; this module only
//! reads it. A word decodes as the constructor whose opcode it holds when
//! it is that constructor's canonical encoding (every bit outside the
//! fields and the opcode is 0, the spec's `decode`), else as `IIllegal`.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The ISA spec.
const ISA: &str = include_str!("../../../spec/isa/isa.bend");

/// One decoded instruction: the spec's constructor name and its fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    /// The constructor (`IAdd`, `IBnz`, ..., `IIllegal`).
    pub name: &'static str,
    /// Each field's name and raw bits.
    pub fields: Vec<(&'static str, u32)>,
}

impl Decoded {
    /// The raw bits of field `f`; 0 when the constructor has no such field.
    pub fn field(&self, f: &str) -> u32 {
        self.fields
            .iter()
            .find(|(n, _)| *n == f)
            .map_or(0, |(_, v)| *v)
    }
}

/// Where one constructor's bits go.
#[derive(Clone, Debug)]
struct Format {
    name: &'static str,
    /// The opcode number, its lowest bit and its width.
    op: (u32, u32, u32),
    /// Each field: its name, lowest bit and width.
    fields: Vec<(&'static str, u32, u32)>,
}

/// An expression of the encoding: `f(args)`, a name, or a number (`11n`).
#[derive(Clone, Debug)]
enum Ex {
    Call(&'static str, Vec<Ex>),
    Name(&'static str),
    Num(u32),
}

fn parse_ex(text: &'static str) -> Result<Ex, String> {
    let (e, rest) = ex_at(text.trim())?;
    match rest.trim().is_empty() {
        true => Ok(e),
        false => Err(format!("trailing `{rest}` in `{text}`")),
    }
}

fn ex_at(t: &'static str) -> Result<(Ex, &'static str), String> {
    let t = t.trim_start();
    let end = t
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(t.len());
    let (word, rest) = t.split_at(end);
    if word.is_empty() {
        return Err(format!("no expression at `{t}`"));
    }
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        let digits = word.trim_end_matches('n');
        let n = digits.parse().map_err(|e| format!("`{word}`: {e}"))?;
        return Ok((Ex::Num(n), rest));
    }
    let Some(mut rest) = rest.strip_prefix('(') else {
        return Ok((Ex::Name(word), rest));
    };
    let mut args = Vec::new();
    loop {
        let (a, r) = ex_at(rest)?;
        args.push(a);
        let r = r.trim_start();
        match (r.strip_prefix(','), r.strip_prefix(')')) {
            (Some(r), _) => rest = r,
            (_, Some(r)) => return Ok((Ex::Call(word, args), r)),
            _ => return Err(format!("`,` or `)` expected at `{r}`")),
        }
    }
}

/// The parameter names and the body of `def name(...)` in the spec.
fn helper(name: &str) -> Result<(Vec<&'static str>, Ex), String> {
    let head = format!("def {name}(");
    let mut lines = ISA.lines().skip_while(|l| !l.starts_with(&head));
    let def = lines
        .next()
        .ok_or_else(|| format!("no `{head}` in isa.bend"))?;
    let params = def[head.len()..]
        .split(") ->")
        .next()
        .unwrap_or_default()
        .split(',')
        .map(|p| p.trim().trim_start_matches('+'))
        .map(|p| p.split(':').next().unwrap_or_default().trim())
        .collect();
    let body = lines
        .next()
        .ok_or_else(|| format!("`{name}` has no body"))?;
    Ok((params, parse_ex(body)?))
}

/// `e` with each name in `env` replaced by its expression.
fn subst(e: &Ex, env: &HashMap<&str, Ex>) -> Ex {
    match e {
        Ex::Name(n) => env.get(n).cloned().unwrap_or(Ex::Name(n)),
        Ex::Call(f, args) => Ex::Call(f, args.iter().map(|a| subst(a, env)).collect()),
        Ex::Num(n) => Ex::Num(*n),
    }
}

/// One placed piece of a word.
enum Leaf {
    Zero,
    Op(u32),
    Field(&'static str),
}

/// Place `e`, `width` bits wide, from bit `lo`: `wcat(n, low, m, high)`
/// puts `low` in the `n` bits from `lo` and `high` in the `m` bits above;
/// `z(k)` is zero bits, `op(k)` the opcode, a name a field of the
/// constructor; any other call is a helper of the spec, expanded.
fn place(e: &Ex, lo: u32, width: u32, out: &mut Vec<(Leaf, u32, u32)>) -> Result<(), String> {
    match e {
        Ex::Call("wcat", a) => match a.as_slice() {
            [Ex::Num(n), low, Ex::Num(m), high] if n + m == width => {
                place(low, lo, *n, out)?;
                place(high, lo + n, *m, out)
            }
            _ => Err(format!("a `wcat` of width {width}: {a:?}")),
        },
        Ex::Call("z", _) => {
            out.push((Leaf::Zero, lo, width));
            Ok(())
        }
        Ex::Call("op", a) => match a.as_slice() {
            [Ex::Num(k)] => {
                out.push((Leaf::Op(*k), lo, width));
                Ok(())
            }
            _ => Err(format!("`op` of {a:?}")),
        },
        Ex::Call(f, args) => {
            let (params, body) = helper(f)?;
            if params.len() != args.len() {
                return Err(format!("`{f}` takes {} arguments", params.len()));
            }
            let env: HashMap<&str, Ex> = params.into_iter().zip(args.iter().cloned()).collect();
            place(&subst(&body, &env), lo, width, out)
        }
        Ex::Name(n) => {
            out.push((Leaf::Field(n), lo, width));
            Ok(())
        }
        Ex::Num(n) => Err(format!("a bare number {n}")),
    }
}

/// The formats of every constructor of `encode`, from the spec.
fn formats() -> Result<Vec<Format>, String> {
    let mut lines = ISA
        .lines()
        .skip_while(|l| !l.starts_with("def encode("))
        .skip(1)
        .take_while(|l| l.starts_with(' ') || l.is_empty());
    let mut out = Vec::new();
    while let Some(l) = lines.next() {
        let Some(case) = l.trim().strip_prefix("case ") else {
            continue;
        };
        let (name, fields) = case
            .trim_end_matches(':')
            .trim_end_matches('}')
            .split_once('{')
            .ok_or_else(|| format!("a case without fields: `{l}`"))?;
        let body = lines
            .next()
            .ok_or_else(|| format!("`{name}` has no body"))?;
        let mut leaves = Vec::new();
        place(&parse_ex(body)?, 0, 32, &mut leaves)?;
        let named: Vec<&str> = fields
            .split(',')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .collect();
        let mut f = Format {
            name,
            op: (0, 0, 0),
            fields: Vec::new(),
        };
        let mut bits = 0u64;
        for (leaf, lo, w) in leaves {
            let mask = ((1u64 << w) - 1) << lo;
            if bits & mask != 0 {
                return Err(format!("{name}: overlapping fields"));
            }
            bits |= mask;
            match leaf {
                Leaf::Zero => {}
                Leaf::Op(k) => f.op = (k, lo, w),
                Leaf::Field(n) if named.contains(&n) => f.fields.push((n, lo, w)),
                Leaf::Field(n) => return Err(format!("{name}: `{n}` is not a field")),
            }
        }
        if bits != u64::from(u32::MAX) || f.op.2 == 0 {
            return Err(format!("{name}: the encoding does not fill 32 bits"));
        }
        out.push(f);
    }
    match out.iter().any(|f| f.name == "IIllegal") && out.len() > 30 {
        true => Ok(out),
        false => Err(format!(
            "isa.bend `encode` gives {} constructors",
            out.len()
        )),
    }
}

fn bits(w: u32, lo: u32, width: u32) -> u32 {
    ((u64::from(w) >> lo) & ((1u64 << width) - 1)) as u32
}

/// The table read from the spec, once per process.
fn table() -> Result<&'static [Format], String> {
    static TABLE: OnceLock<Result<Vec<Format>, String>> = OnceLock::new();
    TABLE
        .get_or_init(formats)
        .as_ref()
        .map(Vec::as_slice)
        .map_err(|e| format!("spec/isa/isa.bend: {e}"))
}

/// Decode a program word (the spec's `decode`): an error only when the
/// spec's encoding cannot be read.
pub fn decode(w: u32) -> Result<Decoded, String> {
    let illegal = Decoded {
        name: "IIllegal",
        fields: Vec::new(),
    };
    for f in table()? {
        let (k, lo, width) = f.op;
        if f.name == "IIllegal" || bits(w, lo, width) != k {
            continue;
        }
        let fields: Vec<(&'static str, u32)> = f
            .fields
            .iter()
            .map(|(n, lo, width)| (*n, bits(w, *lo, *width)))
            .collect();
        let again = f
            .fields
            .iter()
            .zip(&fields)
            .fold(k << lo, |acc, ((_, lo, _), (_, v))| acc | (v << lo));
        return Ok(if again == w {
            Decoded {
                name: f.name,
                fields,
            }
        } else {
            illegal
        });
    }
    Ok(illegal)
}
