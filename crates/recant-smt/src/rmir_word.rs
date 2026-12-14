//! R-MIR's words in QF_BV: expressions and the update operators on 32-bit
//! bit-vectors, read from the operators' definitions in the R-MIR
//! documentation (core.bend `eval` and `apply`), not from the
//! interpreter's code.
//!
//! A product with a factor that is 0 or 1 (a compare, a logical not, or a
//! word known to hold one: `0 ^ flag`, or a join of two) is encoded as a
//! choice, `ite(factor = 1, other, 0)`: the same word, without a multiplier
//! for the solver to bit-blast. Likewise, constant-arm selects lowered to
//! `0 - flag`, `flag << k`, `kb ^ flag_scaled`, or `!!x` are encoded as
//! direct `ite` choices. The lifter builds `select` and the variable shifts
//! from these forms.

use crate::rmir::EncodeError;
use crate::smtlib::{Script, Sort, app, eq, ite, lit, mul, not};
use recant_mir::ir::{BinOp, Expr, Instr, Lane, ShiftOp, UpdateOp, Value, WideOp};
use std::collections::HashMap;

/// The words a block's expressions read.
pub(crate) struct Words<'r> {
    /// The procedure, for errors.
    pub(crate) proc: &'r str,
    /// The live values' words.
    pub(crate) env: &'r HashMap<Value, String>,
    /// The words known to be 0 or 1, each with the `Bool` that it is 1.
    pub(crate) flags: &'r HashMap<String, String>,
}

impl Words<'_> {
    /// The word of live value `v`.
    pub(crate) fn read(&self, v: Value) -> Result<String, EncodeError> {
        self.env
            .get(&v)
            .cloned()
            .ok_or_else(|| EncodeError::Malformed {
                proc: self.proc.to_string(),
                msg: format!("%{} is not live", v.0),
            })
    }

    /// The word of an expression.
    pub(crate) fn expr(&self, x: &Expr) -> Result<String, EncodeError> {
        self.term(x, false)
    }

    #[doc = "The word of an update's operand: a 64-bit division lane is encoded too, as the update's `SAssert` event ([`Words::stops`]) covers its stops."]
    pub(crate) fn operand(&self, x: &Expr) -> Result<String, EncodeError> {
        self.term(x, true)
    }

    #[doc = "[`Words::flag`] of an update's operand ([`Words::operand`])."]
    pub(crate) fn operand_flag(&self, x: &Expr) -> Result<Option<String>, EncodeError> {
        self.flag_in(x, true)
    }

    #[doc = "A `Bool`: evaluating the operand `x` stops with `SAssert` (a zero divisor of a 64-bit lane, or the signed minimum divided by -1)."]
    pub(crate) fn stops(&self, x: &Expr) -> Result<String, EncodeError> {
        let mut out = Vec::new();
        self.stops_in(x, &mut out)?;
        Ok(crate::machine::any(&out))
    }

    fn stops_in(&self, x: &Expr, out: &mut Vec<String>) -> Result<(), EncodeError> {
        match x {
            Expr::Lit(_) | Expr::Val(_) => {}
            Expr::Bin(_, a, b) => {
                self.stops_in(a, out)?;
                self.stops_in(b, out)?;
            }
            Expr::Not(a) | Expr::Shift(_, a, _) => self.stops_in(a, out)?,
            Expr::Wide(lane, args) => {
                for a in args.iter() {
                    self.stops_in(a, out)?;
                }
                if lane.op.is_partial() {
                    let (a, b) = self.pairs(args, true)?;
                    let zero = eq(&b, &lit(64, 0));
                    out.push(match lane.op.is_signed() {
                        true => crate::smtlib::or(&[
                            zero,
                            crate::smtlib::and(&[
                                eq(&a, &lit(64, 1 << 63)),
                                eq(&b, &lit(64, u64::MAX)),
                            ]),
                        ]),
                        false => zero,
                    });
                }
            }
        }
        Ok(())
    }

    fn pairs(&self, args: &[Expr; 4], stops: bool) -> Result<(String, String), EncodeError> {
        let [a0, a1, b0, b1] = args;
        let join = |lo: &Expr, hi: &Expr| -> Result<String, EncodeError> {
            Ok(app(
                "concat",
                &[&self.term(hi, stops)?, &self.term(lo, stops)?],
            ))
        };
        Ok((join(a0, a1)?, join(b0, b1)?))
    }

    fn wide(&self, lane: Lane, args: &[Expr; 4], stops: bool) -> Result<String, EncodeError> {
        if lane.op.is_partial() && !stops {
            return Err(EncodeError::Unencoded {
                proc: self.proc.to_string(),
                what: "arithmetic assertion",
            });
        }
        let (a, b) = self.pairs(args, stops)?;
        let wide = |ext: &str| {
            let ext = format!("(_ {ext} 64)");
            let product = app("bvmul", &[&app(&ext, &[&a]), &app(&ext, &[&b])]);
            app("(_ extract 127 64)", &[&product])
        };
        let r = match lane.op {
            WideOp::Div => app("bvudiv", &[&a, &b]),
            WideOp::Rem => app("bvurem", &[&a, &b]),
            WideOp::SDiv => app("bvsdiv", &[&a, &b]),
            WideOp::SRem => app("bvsrem", &[&a, &b]),
            WideOp::MulHi => wide("zero_extend"),
            WideOp::SMulHi => wide("sign_extend"),
        };
        let at = if lane.hi {
            "(_ extract 63 32)"
        } else {
            "(_ extract 31 0)"
        };
        Ok(app(at, &[&r]))
    }

    fn term(&self, x: &Expr, stops: bool) -> Result<String, EncodeError> {
        Ok(match x {
            Expr::Wide(lane, args) => self.wide(*lane, args, stops)?,
            Expr::Lit(v) => lit(32, u64::from(*v)),
            Expr::Val(v) => self.read(*v)?,
            Expr::Bin(BinOp::Xor, xa, xb) => {
                if let Some(t) = self.select_ite(xa, xb, stops)? {
                    return Ok(t);
                }
                if let Some(t) = self.select_ite(xb, xa, stops)? {
                    return Ok(t);
                }
                app("bvxor", &[&self.term(xa, stops)?, &self.term(xb, stops)?])
            }
            Expr::Bin(BinOp::Sub, xa, xb) => {
                if matches!(xa.as_ref(), Expr::Lit(0))
                    && let Some(f) = self.flag_in(xb, stops)?
                {
                    return Ok(ite(&f, &lit(32, u64::from(u32::MAX)), &lit(32, 0)));
                }
                app("bvsub", &[&self.term(xa, stops)?, &self.term(xb, stops)?])
            }
            Expr::Bin(op, xa, xb) => {
                let (a, b) = (self.term(xa, stops)?, self.term(xb, stops)?);
                match op {
                    BinOp::Add => app("bvadd", &[&a, &b]),
                    BinOp::Sub | BinOp::Xor => unreachable!(),
                    BinOp::And => app("bvand", &[&a, &b]),
                    BinOp::Or => app("bvor", &[&a, &b]),
                    BinOp::Mul => match (self.flag_in(xa, stops)?, self.flag_in(xb, stops)?) {
                        (Some(c), _) => ite(&c, &b, &lit(32, 0)),
                        (_, Some(c)) => ite(&c, &a, &lit(32, 0)),
                        _ => mul(32, &a, &b),
                    },
                    BinOp::Eq => b2w(&eq(&a, &b)),
                    BinOp::Lt => b2w(&app("bvult", &[&a, &b])),
                    BinOp::Shl => app("bvshl", &[&a, &b]),
                    BinOp::Shr => app("bvlshr", &[&a, &b]),
                    BinOp::Sar => app("bvashr", &[&a, &b]),
                    _ => {
                        return Err(EncodeError::Unencoded {
                            proc: self.proc.to_string(),
                            what: "arithmetic assertion",
                        });
                    }
                }
            }
            Expr::Not(a) => match a.as_ref() {
                Expr::Not(_) => b2w(&self.flag_in(x, stops)?.expect("Not always has a flag")),
                _ => b2w(&eq(&self.term(a, stops)?, &lit(32, 0))),
            },
            Expr::Shift(op, a, k) => match (*k >= 32, op) {
                (true, _) => {
                    if a.can_assert() {
                        self.term(a, stops)?;
                    }
                    lit(32, 0)
                }
                (false, ShiftOp::Left) => match self.flag_in(a, stops)? {
                    Some(f) => ite(&f, &lit(32, u64::from(1u32 << *k)), &lit(32, 0)),
                    None => app("bvshl", &[&self.term(a, stops)?, &lit(32, u64::from(*k))]),
                },
                (false, ShiftOp::Right) => {
                    app("bvlshr", &[&self.term(a, stops)?, &lit(32, u64::from(*k))])
                }
            },
        })
    }

    /// `b ^ (c * (a ^ b))` (in either order of the xor and product) when `c`
    /// is 0 or 1 with flag `f`, or `kb ^ s` when `s` is `ite(f, mask, 0)`
    /// ([`Self::flag_scaled`]): identically `ite(f, a, b)`, matching LLVM's
    /// `select` and `pisa_word`'s `CSWAP` without bit-blasting `bvxor`/`bvshl`
    /// around a flag.
    fn select_ite(
        &self,
        b: &Expr,
        other: &Expr,
        stops: bool,
    ) -> Result<Option<String>, EncodeError> {
        if let Expr::Lit(kb) = b
            && let Some((f, mask)) = self.flag_scaled(other, stops)?
        {
            return Ok(Some(ite(
                &f,
                &lit(32, u64::from(*kb ^ mask)),
                &lit(32, u64::from(*kb)),
            )));
        }
        let Expr::Bin(BinOp::Mul, p, q) = other else {
            return Ok(None);
        };
        for (cond, diff) in [(p, q), (q, p)] {
            let Expr::Bin(BinOp::Xor, u, v) = diff.as_ref() else {
                continue;
            };
            let a = if v.as_ref() == b {
                u
            } else if u.as_ref() == b {
                v
            } else {
                continue;
            };
            if let Some(f) = self.flag_in(cond, stops)? {
                return Ok(Some(ite(&f, &self.term(a, stops)?, &self.term(b, stops)?)));
            }
        }
        Ok(None)
    }

    /// When `x` is identically `ite(f, mask, 0)` for a constant `mask`:
    /// a 0-or-1 flag (`mask = 1`), `0 - flag` (`mask = u32::MAX`), or
    /// `flag << k` for `k < 32` (`mask = 1 << k`).
    fn flag_scaled(&self, x: &Expr, stops: bool) -> Result<Option<(String, u32)>, EncodeError> {
        if let Some(f) = self.flag_in(x, stops)? {
            return Ok(Some((f, 1)));
        }
        match x {
            Expr::Bin(BinOp::Sub, z, c) if matches!(z.as_ref(), Expr::Lit(0)) => {
                Ok(self.flag_in(c, stops)?.map(|f| (f, u32::MAX)))
            }
            Expr::Shift(ShiftOp::Left, c, k) if *k < 32 => {
                Ok(self.flag_in(c, stops)?.map(|f| (f, 1u32 << *k)))
            }
            _ => Ok(None),
        }
    }

    /// When `x` is 0 or 1: the `Bool` that it is 1.
    fn flag_in(&self, x: &Expr, stops: bool) -> Result<Option<String>, EncodeError> {
        Ok(match x {
            Expr::Bin(BinOp::Eq, a, b) => Some(eq(&self.term(a, stops)?, &self.term(b, stops)?)),
            Expr::Bin(BinOp::Lt, a, b) => Some(app(
                "bvult",
                &[&self.term(a, stops)?, &self.term(b, stops)?],
            )),
            Expr::Not(a) => Some(match a.as_ref() {
                Expr::Not(inner) => match self.flag_in(inner, stops)? {
                    Some(f) => f,
                    None => truth(&self.term(inner, stops)?),
                },
                _ => eq(&self.term(a, stops)?, &lit(32, 0)),
            }),
            Expr::Val(v) => self.flags.get(&self.read(*v)?).cloned(),
            _ => None,
        })
    }
}

/// `w != 0` (a word is true when it is not zero).
pub(crate) fn truth(w: &str) -> String {
    not(&eq(w, &lit(32, 0)))
}

/// 1 when `b`, else 0.
fn b2w(b: &str) -> String {
    ite(b, &lit(32, 1), &lit(32, 0))
}

/// `h op k`: the rotations turn `h` by the low five bits of `k`.
pub(crate) fn update(op: UpdateOp, h: &str, k: &str) -> String {
    let n = app("bvand", &[k, &lit(32, 31)]);
    let back = app("bvsub", &[&lit(32, 32), &n]);
    match op {
        UpdateOp::Add => app("bvadd", &[h, k]),
        UpdateOp::Sub => app("bvsub", &[h, k]),
        UpdateOp::Xor => app("bvxor", &[h, k]),
        UpdateOp::Rotl => app(
            "bvor",
            &[&app("bvshl", &[h, &n]), &app("bvlshr", &[h, &back])],
        ),
        UpdateOp::Rotr => app(
            "bvor",
            &[&app("bvlshr", &[h, &n]), &app("bvshl", &[h, &back])],
        ),
    }
}

/// What a script knows of its words: the ones known to be 0 or 1, and the
/// steps that undo a defined word.
#[derive(Default)]
pub(crate) struct Known {
    /// The words known to be 0 or 1, each with the `Bool` that it is 1.
    pub(crate) flags: HashMap<String, String>,
    /// `(op, w, k)` (`op` by [`tag`]) to `h` when `w` was defined as
    /// `h op' k` and `op` is [`undoing`] `op'`: `w op k` is `h` itself.
    undo: HashMap<(char, String, String), String>,
    /// `(array, a, x)` to `(before, y)` when an exchange at the address
    /// term `a` defined `array` as `before` with `y` stored at `a`, and `x`
    /// as the word `before` held there (#449): the exchange of `x` at `a`
    /// in `array` gives `before` and `y` back (a store over a store at one
    /// address, then a store of the word read there; the read of a store).
    exch: HashMap<(String, String, String), (String, String)>,
    /// `(op, h, k)` to `w` when [`Known::update_in`] defined `w` as `h op
    /// k`: the same definition again is `w` (#449).
    made: HashMap<(char, String, String), String>,
    /// The guard and the word of a division chain's effect
    /// ([`crate::rmir_div`]) for the next word [`Known::define`] makes: it
    /// is `ite(guard, word, h op k)`.
    pub(crate) wrap: Option<(String, String)>,
    /// Each word group walk an encoder ran as its effect, by index
    /// ([`crate::rmir_wide`]): the words of the store variables it reads
    /// or writes where it started, and where it ended.
    pub(crate) walks: HashMap<usize, crate::rmir_wide::Ends>,
}

impl Known {
    /// The word `h op k`: the word before, when `op` undoes the update
    /// that defined `h` with the same operand term `k`; else a new word
    /// defined in `s`, kept so that the update undoing it folds back.
    pub(crate) fn update(&mut self, s: &mut Script, op: UpdateOp, h: &str, k: &str) -> String {
        if let Some(before) = self.undo.get(&(tag(op), h.to_string(), k.to_string())) {
            return before.clone();
        }
        self.define(s, op, h, k)
    }

    /// [`Known::update`] on the PISA-T side of a backend simulation
    /// certificate (#449): only an update that undoes (`undo`) folds (an
    /// exclusive or with the data memory folds backward only), and the
    /// same definition as an earlier word's is that word (code that
    /// computes a word again, as a lifted program's uncompute half does,
    /// gives the same term, so the paths that meet there join).
    pub(crate) fn update_in(
        &mut self,
        s: &mut Script,
        op: UpdateOp,
        (h, k): (&str, &str),
        undo: bool,
    ) -> String {
        let key = (tag(op), h.to_string(), k.to_string());
        if let Some(before) = self.undo.get(&key).filter(|_| undo) {
            return before.clone();
        }
        if let Some(w) = self.made.get(&key) {
            return w.clone();
        }
        let w = self.define(s, op, h, k);
        self.made.insert(key, w.clone());
        w
    }

    /// A new word `h op k` defined in `s`, kept so that the update undoing
    /// it folds back.
    fn define(&mut self, s: &mut Script, op: UpdateOp, h: &str, k: &str) -> String {
        let term = match self.wrap.take() {
            Some((g, effect)) => crate::smtlib::ite(&g, &effect, &update(op, h, k)),
            None => update(op, h, k),
        };
        let w = s.define("w", Sort::Bv(32), &term);
        self.undo
            .insert((tag(undoing(op)), w.clone(), k.to_string()), h.to_string());
        w
    }

    /// The exchange of the word `x` with the word at the address term `a`
    /// of the memory `array`: the memory and the word after it. The memory
    /// and the word before, when it undoes the exchange that defined
    /// `array` and `x` at the same address term; else a new memory and
    /// word defined in `s`, kept so that the exchange undoing it folds
    /// back.
    /// Only an exchange that undoes (`undo`) folds: a forward run keeps
    /// its terms as the R-MIR run builds them.
    pub(crate) fn exchange(
        &mut self,
        s: &mut Script,
        (array, a, x): (&str, &str, &str),
        undo: bool,
    ) -> (String, String) {
        let key = (array.to_string(), a.to_string(), x.to_string());
        if let Some((before, y)) = self.exch.get(&key).filter(|_| undo) {
            return (before.clone(), y.clone());
        }
        let after = s.define("mem", Sort::Mem, &app("store", &[array, a, x]));
        let word = s.define("w", Sort::Bv(32), &app("select", &[array, a]));
        let undone = (array.to_string(), x.to_string());
        self.exch
            .insert((after.clone(), a.to_string(), word.clone()), undone);
        (after, word)
    }
}

/// Run an update or a swap on the live values `env` of procedure `proc`:
/// the values it consumes leave `env`, the ones it defines enter it (an
/// update's word is defined in `s`). An update that undoes the one that
/// defined its source word (`+` and `-`, `^` and `^`, `rotl` and `rotr`,
/// with the same operand term) gives back the word before it: these are
/// identities of 32-bit words, so the terms keep their meaning, and the
/// inverse of a block folds back to the words it started from. A call is
/// not run here; it is `Malformed`.
pub(crate) fn step(
    s: &mut Script,
    known: &mut Known,
    proc: &str,
    env: &mut HashMap<Value, String>,
    i: &Instr,
) -> Result<(), EncodeError> {
    let read = |env: &HashMap<Value, String>, flags: &HashMap<String, String>, x: &Expr| {
        let words = Words { proc, env, flags };
        Ok::<_, EncodeError>((words.operand(x)?, words.operand_flag(x)?))
    };
    match i {
        Instr::Update { op, dst, src, e: x } => {
            let (k, kflag) = read(env, &known.flags, x)?;
            let (h, _) = read(env, &known.flags, &Expr::Val(*src))?;
            env.remove(src);
            let folds = known.undo.contains_key(&(tag(*op), h.clone(), k.clone()));
            // a word an effect wraps is not its update's (`crate::rmir_div`)
            let folds = folds || known.wrap.is_some();
            let w = known.update(s, *op, &h, &k);
            // 0 ^ (a 0-or-1 word) is that word
            if let (false, UpdateOp::Xor, Some(f)) = (folds, op, kflag)
                && h == lit(32, 0)
            {
                known.flags.insert(w.clone(), f);
            }
            env.insert(*dst, w);
        }
        Instr::Swap { dst, src } => {
            let (a, _) = read(env, &known.flags, &Expr::Val(src.0))?;
            let (b, _) = read(env, &known.flags, &Expr::Val(src.1))?;
            env.remove(&src.0);
            env.remove(&src.1);
            env.insert(dst.0, b);
            env.insert(dst.1, a);
        }
        Instr::Call { .. } | Instr::Mem { .. } | Instr::Flag { .. } => {
            return Err(EncodeError::Malformed {
                proc: proc.to_string(),
                msg: format!(
                    "`{}` is not an update or a swap",
                    recant_mir::print::instr_word(i)
                ),
            });
        }
    }
    Ok(())
}

/// The update that gives back `h` after `h op k`, for every word `h` and
/// operand `k`: the identities of 32-bit words the encoding folds. This is
/// the encoding's own table, not the inverter's (`recant_mir::invert::op`),
/// so a wrong inverter cannot make its own certificate fold; the `folds`
/// test proves each identity with Z3.
pub(crate) fn undoing(op: UpdateOp) -> UpdateOp {
    match op {
        UpdateOp::Add => UpdateOp::Sub,
        UpdateOp::Sub => UpdateOp::Add,
        UpdateOp::Xor => UpdateOp::Xor,
        UpdateOp::Rotl => UpdateOp::Rotr,
        UpdateOp::Rotr => UpdateOp::Rotl,
    }
}

/// A key for an update operator (`UpdateOp` has no hash).
fn tag(op: UpdateOp) -> char {
    match op {
        UpdateOp::Add => '+',
        UpdateOp::Sub => '-',
        UpdateOp::Xor => '^',
        UpdateOp::Rotl => 'l',
        UpdateOp::Rotr => 'r',
    }
}
