//! The integer reading of the bit-vector terms of [`crate::llvm_bv`] (#241):
//! each `w`-bit word read as the natural number `bv2nat` gives (0 to
//! `2^w - 1`), each function by its definition in SMT-LIB's theory of
//! fixed-size bit-vectors (`FixedSizeBitVectors`, and the logic `QF_BV`,
//! which fixes division by 0). The bound's per-step facts
//! (`crate::lift_steps`) are queries in this reading: Z3 decides a Newton
//! step in 0.02 s here, and no answer in 300 s in bit-vectors.
//!
//! **The table** (`meaning`, the one statement of each reading; `a`, `b`
//! the operands' numbers, `w` their width, `pow2(b)` = `2^b` for `b < w`
//! and `2^w` for `b >= w`):
//!
//! | function | integer meaning |
//! |---|---|
//! | `bvadd` | `(a + b) mod 2^w` |
//! | `bvsub` | `(a - b + 2^w) mod 2^w` |
//! | `bvmul`, `mulW` (`crate::smtlib::mul`) | `(a * b) mod 2^w` |
//! | `bvudiv` | `2^w - 1` when `b = 0`, else `a div b` |
//! | `bvurem` | `a` when `b = 0`, else `a mod b` |
//! | `bvshl` | `(a * pow2(b)) mod 2^w` |
//! | `bvlshr` | `a div pow2(b)` |
//! | `bvult` `bvule` `bvugt` `bvuge` | `<` `<=` `>` `>=` |
//! | `bvslt` `bvsle` `bvsgt` `bvsge` | the same on `s(a)`, `s(b)`: `s(a) = a - 2^w` when `a >= 2^(w-1)`, else `a` |
//! | `bvand`, `bvor` with a constant `c` | `sum over the set bits j of c of 2^j * bit_j(a)`; `a + sum of 2^j * (1 - bit_j(a))`, with `bit_j(a) = (a div 2^j) mod 2` |
//! | `concat` | `a * 2^(width of b) + b` |
//! | `(_ extract i j)` | `(a div 2^j) mod 2^(i - j + 1)` |
//! | `(_ zero_extend k)` | `a` |
//! | `=`, `ite`, `not`, `and`, `or`, `=>` | the same, on numbers and `Bool`s |
//!
//! Anything else is refused ([`Refused`]): bitwise operators of two
//! run-time words, `bvashr`, sign extension, any other function, and any
//! word wider than [`MAX_WIDTH`]. Each entry the facts read is proved by
//! Z3 at each width they read it at ([`lemmas`]: one query per function
//! and width, a shift split by its amount); the bound by steps rests on
//! those lemmas. A differential test against concrete words
//! (`tests/certs/lift_steps.rs`) checks the table with no solver too; it
//! is a test, not a proof.
//!
//! Poison is not read: a value is its bits, as `crate::llvm_bv` computes
//! them, whatever its flag. A fact proved in this reading holds on every
//! run that follows the bits, so on each run of the function (the
//! module doc of `crate::lift_steps`).

use std::collections::HashMap;

/// An integer or `Bool` term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum T {
    /// A number.
    Num(i128),
    /// A `Bool` constant.
    Bool(bool),
    /// A name of the query (an `Int` or `Bool`), or any term text.
    Var(String),
    /// A function of SMT-LIB's `Ints` and `Core`: `+ - * div mod ite < <= > >= = not and or =>`.
    App(&'static str, Vec<T>),
}

/// The sort of a read term: a `w`-bit word, as its number, or a `Bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S {
    /// A word of this width.
    W(u32),
    /// A `Bool`.
    B,
}

/// Why a term is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A function the table does not have, with its operands' sorts.
    Function(String),
    /// The text is not a term.
    Syntax(String),
    /// A word wider than [`MAX_WIDTH`].
    Width(u32),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Function(m) => write!(f, "the integer reading has no `{m}`"),
            Refused::Syntax(m) => write!(f, "not a term: {m}"),
            Refused::Width(w) => write!(f, "a {w}-bit word, wider than the reading's {MAX_WIDTH}"),
        }
    }
}

fn app(f: &'static str, a: Vec<T>) -> T {
    T::App(f, a)
}

/// `2^k`.
fn two(k: u32) -> T {
    T::Num(1i128 << k)
}

/// `2^b` for `b < w`, `2^w` for `b >= w` (the table's `pow2`).
fn pow2(b: &T, w: u32) -> T {
    match b {
        T::Num(k) => two((*k).clamp(0, i128::from(w)) as u32),
        _ => (0..w).rev().fold(two(w), |e, k| {
            app(
                "ite",
                vec![app("=", vec![b.clone(), T::Num(k.into())]), two(k), e],
            )
        }),
    }
}

/// `bit_j(a)`.
fn bit(a: &T, j: u32) -> T {
    app("mod", vec![app("div", vec![a.clone(), two(j)]), T::Num(2)])
}

/// `s(a)`, the signed number of the `w`-bit word `a`.
fn signed(a: &T, w: u32) -> T {
    let neg = app(">=", vec![a.clone(), two(w - 1)]);
    app(
        "ite",
        vec![neg, app("-", vec![a.clone(), two(w)]), a.clone()],
    )
}

/// The table (the module doc): the integer meaning of function `f`, with
/// indices `idx`, on the read operands `args`.
fn meaning(f: &str, idx: &[u32], args: &[(T, S)]) -> Result<(T, S), Refused> {
    let (t, s) = table(f, idx, args)?;
    match s {
        S::W(w) if w > MAX_WIDTH => Err(Refused::Width(w)),
        _ => Ok((t, s)),
    }
}

/// [`meaning`], before the result's width is checked.
fn table(f: &str, idx: &[u32], args: &[(T, S)]) -> Result<(T, S), Refused> {
    if let Some(w) = args.iter().find_map(|(_, s)| match s {
        S::W(w) if *w > MAX_WIDTH => Some(*w),
        _ => None,
    }) {
        return Err(Refused::Width(w));
    }
    let refuse = || {
        let sorts: Vec<String> = args.iter().map(|(_, s)| format!("{s:?}")).collect();
        Refused::Function(format!("{f}{idx:?} on {}", sorts.join(" ")))
    };
    let modw = |t: T, w: u32| app("mod", vec![t, two(w)]);
    let cmp = |op: &'static str, a: T, b: T| Ok((app(op, vec![a, b]), S::B));
    Ok(match (f, idx, args) {
        ("bvadd", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            (modw(app("+", vec![a.clone(), b.clone()]), *w), S::W(*w))
        }
        ("bvsub", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            let d = app("+", vec![app("-", vec![a.clone(), b.clone()]), two(*w)]);
            (modw(d, *w), S::W(*w))
        }
        ("bvmul", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            (modw(app("*", vec![a.clone(), b.clone()]), *w), S::W(*w))
        }
        ("bvudiv", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            let zero = app("=", vec![b.clone(), T::Num(0)]);
            let all = T::Num((1i128 << w) - 1);
            let q = app("div", vec![a.clone(), b.clone()]);
            (app("ite", vec![zero, all, q]), S::W(*w))
        }
        ("bvurem", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            let zero = app("=", vec![b.clone(), T::Num(0)]);
            let r = app("mod", vec![a.clone(), b.clone()]);
            (app("ite", vec![zero, a.clone(), r]), S::W(*w))
        }
        ("bvshl", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            (modw(app("*", vec![a.clone(), pow2(b, *w)]), *w), S::W(*w))
        }
        ("bvlshr", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            (app("div", vec![a.clone(), pow2(b, *w)]), S::W(*w))
        }
        ("bvult", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => cmp("<", a.clone(), b.clone())?,
        ("bvule", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => cmp("<=", a.clone(), b.clone())?,
        ("bvugt", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => cmp(">", a.clone(), b.clone())?,
        ("bvuge", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => cmp(">=", a.clone(), b.clone())?,
        ("bvslt" | "bvsle" | "bvsgt" | "bvsge", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            let op = match f {
                "bvslt" => "<",
                "bvsle" => "<=",
                "bvsgt" => ">",
                _ => ">=",
            };
            cmp(op, signed(a, *w), signed(b, *w))?
        }
        ("bvand" | "bvor", [], [(a, S::W(w)), (b, S::W(v))]) if w == v => {
            let (x, c) = match (a, b) {
                (x, T::Num(c)) | (T::Num(c), x) => (x, *c),
                _ => return Err(refuse()),
            };
            let set: Vec<u32> = (0..*w).filter(|j| c >> j & 1 == 1).collect();
            let terms: Vec<T> = set
                .iter()
                .map(|&j| match f {
                    "bvand" => app("*", vec![two(j), bit(x, j)]),
                    _ => app("*", vec![two(j), app("-", vec![T::Num(1), bit(x, j)])]),
                })
                .collect();
            let sum = match f {
                "bvand" => app("+", [vec![T::Num(0)], terms].concat()),
                _ => app("+", [vec![x.clone()], terms].concat()),
            };
            (sum, S::W(*w))
        }
        ("concat", [], [(a, S::W(w)), (b, S::W(v))]) => {
            let hi = app("*", vec![a.clone(), two(*v)]);
            (app("+", vec![hi, b.clone()]), S::W(w + v))
        }
        ("extract", [i, j], [(a, S::W(w))]) if i >= j && i < w => {
            let lo = app("div", vec![a.clone(), two(*j)]);
            (modw(lo, i - j + 1), S::W(i - j + 1))
        }
        ("zero_extend", [k], [(a, S::W(w))]) => (a.clone(), S::W(w + k)),
        ("=", [], [(a, x), (b, y)]) if x == y => cmp("=", a.clone(), b.clone())?,
        ("ite", [], [(c, S::B), (a, x), (b, y)]) if x == y => {
            (app("ite", vec![c.clone(), a.clone(), b.clone()]), *x)
        }
        ("not", [], [(a, S::B)]) => (app("not", vec![a.clone()]), S::B),
        ("and" | "or" | "=>", [], _) if args.iter().all(|(_, s)| *s == S::B) && args.len() >= 2 => {
            let op = match f {
                "and" => "and",
                "or" => "or",
                _ => "=>",
            };
            (app(op, args.iter().map(|(t, _)| t.clone()).collect()), S::B)
        }
        _ => return Err(refuse()),
    })
}

/// An s-expression.
#[derive(Debug)]
enum Sx {
    Atom(String),
    List(Vec<Sx>),
}

fn parse(text: &str) -> Result<Sx, Refused> {
    let spaced = text.replace('(', " ( ").replace(')', " ) ");
    let mut toks = spaced.split_whitespace();
    let mut stack: Vec<Vec<Sx>> = vec![Vec::new()];
    for t in toks.by_ref() {
        match t {
            "(" => stack.push(Vec::new()),
            ")" => {
                let l = stack.pop().filter(|_| !stack.is_empty());
                let l = l.ok_or_else(|| Refused::Syntax(text.to_string()))?;
                stack.last_mut().expect("outer").push(Sx::List(l));
            }
            a => stack
                .last_mut()
                .expect("outer")
                .push(Sx::Atom(a.to_string())),
        }
    }
    match (stack.pop(), stack.is_empty()) {
        (Some(mut top), true) if top.len() == 1 => Ok(top.remove(0)),
        _ => Err(Refused::Syntax(text.to_string())),
    }
}

/// The bit-vector or `Bool` term `text`, read: its names from `env`
/// (each an integer term and its sort). Every function it applies is
/// one of the table's, or it is refused; `used` collects each
/// function and width read (the lemmas the reading rests on, [`lemma`]).
pub fn read(
    text: &str,
    env: &HashMap<String, (T, S)>,
    used: &mut Vec<(String, u32)>,
) -> Result<(T, S), Refused> {
    term(&parse(text)?, env, used)
}

fn term(
    e: &Sx,
    env: &HashMap<String, (T, S)>,
    used: &mut Vec<(String, u32)>,
) -> Result<(T, S), Refused> {
    let syntax = || Refused::Syntax(format!("{e:?}"));
    match e {
        Sx::Atom(a) => match a.as_str() {
            "true" => Ok((T::Bool(true), S::B)),
            "false" => Ok((T::Bool(false), S::B)),
            _ => env.get(a).cloned().ok_or_else(syntax),
        },
        Sx::List(l) => match l.as_slice() {
            // `(_ bvN w)`
            [Sx::Atom(u), Sx::Atom(n), Sx::Atom(w)] if u == "_" && n.starts_with("bv") => {
                let v: i128 = n[2..].parse().map_err(|_| syntax())?;
                let w: u32 = w.parse().map_err(|_| syntax())?;
                match w > MAX_WIDTH {
                    true => Err(Refused::Width(w)),
                    false => Ok((T::Num(v), S::W(w))),
                }
            }
            [head, rest @ ..] => {
                let (f, idx) = match head {
                    Sx::Atom(f) => (f.clone(), Vec::new()),
                    Sx::List(h) => match h.as_slice() {
                        [Sx::Atom(u), Sx::Atom(f), ix @ ..] if u == "_" => {
                            let idx: Result<Vec<u32>, _> = ix
                                .iter()
                                .map(|i| match i {
                                    Sx::Atom(i) => i.parse().map_err(|_| syntax()),
                                    _ => Err(syntax()),
                                })
                                .collect();
                            (f.clone(), idx?)
                        }
                        _ => return Err(syntax()),
                    },
                };
                let args = rest
                    .iter()
                    .map(|a| term(a, env, used))
                    .collect::<Result<Vec<_>, _>>()?;
                // `mulW` is `bvmul` at width W (`crate::smtlib::mul`)
                let f = match f.strip_prefix("mul") {
                    Some(w) if w.parse::<u32>().is_ok() => "bvmul".to_string(),
                    _ => f,
                };
                if let Some((_, S::W(w))) = args.first() {
                    let key = (key(&f, &idx, &args), *w);
                    if !used.contains(&key) {
                        used.push(key);
                    }
                }
                meaning(&f, &idx, &args)
            }
            [] => Err(syntax()),
        },
    }
}

/// The lemma key of a function application: its name and indices, for
/// `bvand`/`bvor` its constant, and for `concat` its second operand's
/// width.
fn key(f: &str, idx: &[u32], args: &[(T, S)]) -> String {
    let consts: Vec<String> = match f {
        "bvand" | "bvor" => args
            .iter()
            .filter_map(|(t, _)| match t {
                T::Num(c) => Some(c.to_string()),
                _ => None,
            })
            .collect(),
        // the second operand's width: the lemma's `b`
        "concat" => args.get(1).map_or(Vec::new(), |(_, s)| match s {
            S::W(v) => vec![v.to_string()],
            S::B => Vec::new(),
        }),
        _ => Vec::new(),
    };
    [
        vec![f.to_string()],
        idx.iter().map(u32::to_string).collect(),
        consts,
    ]
    .concat()
    .join(" ")
}

impl T {
    /// The term in SMT-LIB2.
    pub fn text(&self) -> String {
        match self {
            T::Num(n) if *n < 0 => format!("(- {})", -n),
            T::Num(n) => n.to_string(),
            T::Bool(b) => b.to_string(),
            T::Var(v) => v.clone(),
            T::App(f, a) => {
                let args: Vec<String> = a.iter().map(T::text).collect();
                format!("({f} {})", args.join(" "))
            }
        }
    }

    /// The term's value, its names read from `env`: a number, or 0 and 1
    /// for a `Bool`. `div` and `mod` are SMT-LIB's (Euclidean); a
    /// divisor 0 is never reached by the table's terms.
    pub fn eval(&self, env: &HashMap<String, i128>) -> Option<i128> {
        let b = |x: bool| i128::from(x);
        Some(match self {
            T::Num(n) => *n,
            T::Bool(x) => b(*x),
            T::Var(v) => *env.get(v)?,
            T::App("ite", a) => match a[0].eval(env)? {
                0 => a[2].eval(env)?,
                _ => a[1].eval(env)?,
            },
            T::App(f, a) => {
                let v = a.iter().map(|t| t.eval(env)).collect::<Option<Vec<_>>>()?;
                match (*f, v.as_slice()) {
                    ("+", _) => v.iter().sum(),
                    ("*", _) => v.iter().product(),
                    ("-", [x, y]) => x - y,
                    ("div", [x, y]) if *y != 0 => x.div_euclid(*y),
                    ("mod", [x, y]) if *y != 0 => x.rem_euclid(*y),
                    ("<", [x, y]) => b(x < y),
                    ("<=", [x, y]) => b(x <= y),
                    (">", [x, y]) => b(x > y),
                    (">=", [x, y]) => b(x >= y),
                    ("=", [x, y]) => b(x == y),
                    ("not", [x]) => b(*x == 0),
                    ("and", _) => b(v.iter().all(|x| *x != 0)),
                    ("or", _) => b(v.iter().any(|x| *x != 0)),
                    ("=>", [x, y]) => b(*x == 0 || *y != 0),
                    _ => return None,
                }
            }
        })
    }
}

/// The widest word the reading takes: its numbers and their products
/// stay in the evaluator's `i128`, and `2^k` in the table's terms.
pub const MAX_WIDTH: u32 = 64;

/// The lemmas pinning the table's reading of `f` (a [`read`] key: the
/// function, its indices, and its constant or second operand's width) at
/// width `w`, each one query, `(label, declarations, negated claim)`:
/// for every `w`-bit `a` (and `b`), `bv2nat` of the bit-vector function
/// equals its integer meaning on `bv2nat a`, `bv2nat b` (for a
/// comparison, the `Bool`s are equal). Z3 decides each with its integer
/// solver for bit-vectors (`smt.bv.solver` 2), its own reading of the
/// same definitions; the default bit-blasting decides none at 32 bits.
/// A shift (`bvshl`, `bvlshr`) is split by its amount: one query for
/// each `b = k`, `k` below `w`, and one for `b >= w`. These cover every
/// amount, so together they are the whole claim; whole, Z3 decides no
/// `bvshl` lemma at 32 bits (#241 review), and each case decides at
/// once. `None` for a key the table does not read, or past
/// [`MAX_WIDTH`].
pub fn lemmas(f: &str, w: u32) -> Option<Vec<(String, String, String)>> {
    let mut parts = f.split(' ');
    let name = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let wb = match (name, rest.as_slice()) {
        ("concat", [v]) => v.parse().ok()?,
        _ => w,
    };
    if w > MAX_WIDTH || wb > MAX_WIDTH {
        return None;
    }
    let applied = match (name, rest.as_slice()) {
        ("extract" | "zero_extend", ix) => format!("((_ {name} {}) a)", ix.join(" ")),
        ("bvand" | "bvor", [c]) => format!("({name} a (_ bv{c} {w}))"),
        ("concat", [_]) => "(concat a b)".to_string(),
        (_, []) => format!("({name} a b)"),
        _ => return None,
    };
    let mut env = HashMap::new();
    env.insert("a".to_string(), (T::Var("(bv2nat a)".into()), S::W(w)));
    env.insert("b".to_string(), (T::Var("(bv2nat b)".into()), S::W(wb)));
    let (t, s) = read(&applied, &env, &mut Vec::new()).ok()?;
    let lhs = match s {
        S::B => applied.clone(),
        S::W(_) => format!("(bv2nat {applied})"),
    };
    let decl = format!(
        "(set-option :sat.smt true)\n(set-option :smt.bv.solver 2)\n(declare-const a (_ BitVec {w}))\n(declare-const b (_ BitVec {wb}))\n"
    );
    let differs = format!("(not (= {lhs} {}))", t.text());
    Some(match name {
        "bvshl" | "bvlshr" => (0..w)
            .map(|k| (format!("b = {k}"), format!("(= b (_ bv{k} {w}))")))
            .chain([(format!("b >= {w}"), format!("(bvuge b (_ bv{w} {w}))"))])
            .map(|(l, case)| (l, decl.clone(), format!("(and {case} {differs})")))
            .collect(),
        _ => vec![(String::new(), decl, differs)],
    })
}
