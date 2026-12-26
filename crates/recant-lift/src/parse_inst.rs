//! The instruction lines of a block, for the reader in [`crate::parse`]:
//! the binary operators and divisions, `icmp`, `select`, the casts,
//! `freeze`, `phi`, and the calls of the intrinsics the subset holds. Any
//! other instruction or callee is an [`Error::Unsupported`] that names it.

use crate::error::Error;
use crate::llvm::{Bin, Div, Inst, Intrinsic, Op, Operand, Phi, Pred};
use crate::parse::{FLAGS, Open, Reader, group, last_two, parts};

/// The declaration of a `noalias` scope, dropped ([`Reader::call`]).
const NOALIAS_SCOPE: &str = "llvm.experimental.noalias.scope.decl";

impl Reader<'_> {
    /// The width of an integer type of the subset (`1 | 8 | 16 | 32`).
    pub(crate) fn ty(&self, line: usize, t: Option<&str>) -> Result<u32, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected a type"))?;
        match t.strip_prefix('i').and_then(|w| w.parse::<u32>().ok()) {
            Some(w @ (1 | 8 | 16 | 32)) => Ok(w),
            _ => Err(self.unsupported(line, format!("type `{t}`"))),
        }
    }

    /// [`ty`], plus `i64` when slice capacities are present.
    pub(crate) fn ty_val(&self, line: usize, t: Option<&str>) -> Result<u32, Error> {
        if self.allow_i64 && t == Some("i64") {
            return Ok(64);
        }
        self.ty(line, t)
    }

    /// An operand of width `w` (for `w == 64`, constants must be `< 2^32`).
    pub(crate) fn operand(&self, line: usize, t: Option<&str>, w: u32) -> Result<Operand, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected an operand"))?;
        if let Some(n) = t.strip_prefix('%') {
            return Ok(Operand::Local(n.trim_matches('"').to_string()));
        }
        let mask = crate::ops::mask(w);
        match t {
            "true" => Ok(Operand::Const(1)),
            "false" => Ok(Operand::Const(0)),
            "poison" | "undef" => Ok(Operand::Undef),
            _ if w == 64 => match t
                .parse::<i64>()
                .map(|v| v as u64)
                .or_else(|_| t.parse::<u64>())
            {
                Ok(v) if v <= u64::from(u32::MAX) || self.low64 => Ok(Operand::Const(v as u32)),
                Ok(_) => {
                    Err(self.unsupported(line, format!("64-bit constant `{t}` at or above 2^32")))
                }
                Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
            },
            _ => match t.parse::<i64>() {
                // two's complement, cut to the width
                Ok(v) => Ok(Operand::Const(v as u32 & mask)),
                Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
            },
        }
    }

    /// Operand of `and i64` alongside a local operand: a 64-bit constant
    /// may carry high bits because the local is proven `< 2^32`.
    pub(crate) fn operand_and64(&self, line: usize, t: Option<&str>) -> Result<Operand, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected an operand"))?;
        if t.starts_with('%') || matches!(t, "true" | "false" | "poison" | "undef") {
            return self.operand(line, Some(t), 64);
        }
        match t
            .parse::<i64>()
            .map(|v| v as u64)
            .or_else(|_| t.parse::<u64>())
        {
            Ok(v) => Ok(Operand::Const(v as u32)),
            Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
        }
    }

    /// A typed operand `ty [attrs] op`: its width and operand.
    pub(crate) fn typed(&self, line: usize, s: &str) -> Result<(u32, Operand), Error> {
        let first = s.split_whitespace().find(|t| !FLAGS.contains(t));
        let w = self.ty(line, first)?;
        let (_, last) = last_two(s);
        Ok((w, self.operand(line, last, w)?))
    }

    /// [`typed`], allowing `i64` when slice capacities are present.
    pub(crate) fn typed_val(&self, line: usize, s: &str) -> Result<(u32, Operand), Error> {
        let first = s.split_whitespace().find(|t| !FLAGS.contains(t));
        let w = self.ty_val(line, first)?;
        let (_, last) = last_two(s);
        Ok((w, self.operand(line, last, w)?))
    }

    /// A value-defining instruction (or a dropped hint), added to `b`.
    pub(crate) fn inst(&mut self, line: usize, s: &str, b: &mut Open) -> Result<(), Error> {
        let (name, rhs) = match s.split_once(" = ") {
            Some((n, r)) if n.starts_with('%') => (n[1..].trim_matches('"').to_string(), r.trim()),
            _ => (String::new(), s),
        };
        if self.two64 && self.two_inst(line, &name, rhs, b)? {
            return Ok(());
        }
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        if op == "phi" {
            return self.phi(line, name, rest, b);
        }
        if op == "call" || op.ends_with("tail") {
            return self.call(line, name, rhs, b);
        }
        let (width, arg_width, op) = match op {
            "add" | "and" => {
                let [a, c] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected two operands"));
                };
                if op == "and" && c.starts_with('%') {
                    let first = a.split_whitespace().find(|t| !FLAGS.contains(t));
                    let w = self.ty_val(line, first)?;
                    let (_, a_tok) = crate::parse::last_two(a);
                    let y = self.operand(line, Some(c), w)?;
                    let x = if w == 64 {
                        self.operand_and64(line, a_tok)?
                    } else {
                        self.operand(line, a_tok, w)?
                    };
                    (w, w, Op::Bin(bin(op), x, y))
                } else {
                    let (w, x) = self.typed_val(line, a)?;
                    let y = match (op, w, &x) {
                        ("and", 64, crate::llvm::Operand::Local(_)) => {
                            self.operand_and64(line, Some(c))?
                        }
                        _ => self.operand(line, Some(c), w)?,
                    };
                    (w, w, Op::Bin(bin(op), x, y))
                }
            }
            "sub" | "mul" | "xor" | "or" | "shl" | "lshr" | "ashr" => {
                let [a, c] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected two operands"));
                };
                let wide = a.split_whitespace().find(|t| !FLAGS.contains(t)) == Some("i64");
                if self.allow_i64
                    && wide
                    && !(self.low64 && op == "shl")
                    && !(self.counted && matches!(op, "mul" | "shl"))
                {
                    return Err(self.unsupported(line, format!("64-bit `{op}`")));
                }
                let (w, x) = self.typed_val(line, a)?;
                let y = self.operand(line, Some(c), w)?;
                (w, w, Op::Bin(bin(op), x, y))
            }
            "udiv" | "urem" => {
                let [a, c] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected two operands"));
                };
                let (w, x) = self.typed(line, a)?;
                let y = self.operand(line, Some(c), w)?;
                let d = if op == "udiv" { Div::Udiv } else { Div::Urem };
                (w, w, Op::Div(d, x, y))
            }
            "icmp" => {
                let [a, c] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected two operands"));
                };
                let a = a.split_whitespace().filter(|t| !FLAGS.contains(t));
                let (p, t) = (
                    a.clone().next().unwrap_or_default(),
                    a.skip(1).collect::<Vec<_>>().join(" "),
                );
                let p_name = p;
                let p = pred(p).ok_or_else(|| self.syntax(line, "unknown icmp predicate"))?;
                let (w, x) = self.typed_val(line, &t)?;
                if w == 64 && !self.counted && !matches!(p, Pred::Eq | Pred::Ne) {
                    return Err(self.unsupported(
                        line,
                        format!("64-bit `icmp {p_name}` (only `icmp eq` and `icmp ne` are taken)"),
                    ));
                }
                let y = self.operand(line, Some(c), w)?;
                (1, w, Op::Icmp(p, x, y))
            }
            "select" => {
                let [c, x, y] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected three operands"));
                };
                let (cw, c) = self.typed(line, c)?;
                let (w, x) = self.typed(line, x)?;
                let (_, y) = self.typed(line, y)?;
                if cw != 1 {
                    return Err(self.unsupported(line, "vector `select`".to_string()));
                }
                (w, w, Op::Select(c, x, y))
            }
            "zext" | "sext" | "trunc" => {
                let (from, to) = rest
                    .split_once(" to ")
                    .ok_or_else(|| self.syntax(line, "expected `to`"))?;
                let (fw, x) = match op {
                    "trunc" => self.typed_val(line, from)?,
                    _ => self.typed(line, from)?,
                };
                let tw = match op {
                    "zext" | "sext" if self.counted => self.ty_val(line, Some(to.trim()))?,
                    "zext" if self.low64 => self.ty_val(line, Some(to.trim()))?,
                    _ => self.ty(line, Some(to.trim()))?,
                };
                if op == "trunc" && !self.low64 && !self.counted {
                    crate::slice::check_trunc64(self, line, from, fw, tw)?;
                }
                let op = match op {
                    "zext" => Op::Zext(x),
                    "sext" => Op::Sext(x),
                    _ => Op::Trunc(x),
                };
                (tw, fw, op)
            }
            "freeze" => {
                let (w, x) = self.typed(line, rest)?;
                (w, w, Op::Freeze(x))
            }
            "extractvalue" => {
                let tail = rest.strip_prefix("{ i32, i1 } ").ok_or_else(|| {
                    self.unsupported(line, "`extractvalue` of another type".into())
                })?;
                let [agg, idx] = parts(tail)[..] else {
                    return Err(self.syntax(line, "malformed `extractvalue`"));
                };
                let agg = agg
                    .strip_prefix('%')
                    .map(|n| n.trim_matches('"'))
                    .ok_or_else(|| self.syntax(line, "expected `%agg`"))?;
                let (is_add, x, y) = self.overflows.get(agg).cloned().ok_or_else(|| {
                    self.unsupported(line, format!("`extractvalue` of aggregate `%{agg}`"))
                })?;
                match idx {
                    "0" => (
                        32,
                        32,
                        Op::Bin(if is_add { Bin::Add } else { Bin::Sub }, x, y),
                    ),
                    "1" => (
                        1,
                        32,
                        Op::Intrinsic(
                            if is_add {
                                Intrinsic::SaddOverflow
                            } else {
                                Intrinsic::SsubOverflow
                            },
                            vec![x, y],
                        ),
                    ),
                    _ => {
                        return Err(self.unsupported(
                            line,
                            format!("`extractvalue` index `{idx}` out of bounds"),
                        ));
                    }
                }
            }
            _ => return Err(self.unsupported(line, format!("instruction `{op}`"))),
        };
        b.insts.push(Inst {
            name,
            width,
            arg_width,
            op,
            line,
        });
        Ok(())
    }

    pub(crate) fn phi(
        &self,
        line: usize,
        name: String,
        rest: &str,
        b: &mut Open,
    ) -> Result<(), Error> {
        let open = rest
            .find('[')
            .ok_or_else(|| self.syntax(line, "expected `[`"))?;
        let width = self.ty_val(line, rest[..open].split_whitespace().last())?;
        let mut incoming = Vec::new();
        for p in parts(&rest[open..]) {
            let inner = p.trim_start_matches('[').trim_end_matches(']');
            let [v, l] = parts(inner)[..] else {
                return Err(self.syntax(line, "malformed phi entry"));
            };
            let l = l
                .strip_prefix('%')
                .ok_or_else(|| self.syntax(line, "expected `%label`"))?;
            incoming.push((
                self.operand(line, Some(v), width)?,
                l.trim_matches('"').to_string(),
            ));
        }
        b.phis.push(Phi {
            name,
            width,
            incoming,
            line,
        });
        Ok(())
    }

    pub(crate) fn call(
        &mut self,
        line: usize,
        name: String,
        s: &str,
        b: &mut Open,
    ) -> Result<(), Error> {
        let at = s
            .find('@')
            .ok_or_else(|| self.unsupported(line, "indirect call".to_string()))?;
        let open = s[at..]
            .find('(')
            .map(|i| at + i)
            .ok_or_else(|| self.syntax(line, "expected `(`"))?;
        let callee = &s[at + 1..open];
        let (args, _) = group(s, open).ok_or_else(|| self.syntax(line, "unclosed `(`"))?;
        let (_, ret) = last_two(&s[..at]);
        if callee == "llvm.assume" {
            // a hint: the code is right without it
            return Ok(());
        }
        if callee == NOALIAS_SCOPE && name.is_empty() && args.trim().starts_with("metadata !") {
            // the scope of `!alias.scope` and `!noalias` metadata, which the
            // lifter never reads: they only add undefined behaviour (#387)
            return Ok(());
        }
        let refuse = || self.unsupported(line, format!("call to `@{callee}`"));
        if name.is_empty() && self.noreturn.iter().any(|f| f == callee) {
            // a panic (`crate::panic`): the block ends here
            b.panic = Some(callee.to_string());
            return Ok(());
        }
        if !callee.starts_with("llvm.") {
            // a pure scalar function of the module (`crate::scall`, #1026)
            return self.scall(line, (name, callee), (args, ret), b);
        }
        if matches!(
            callee,
            "llvm.sadd.with.overflow.i32" | "llvm.ssub.with.overflow.i32"
        ) {
            if name.is_empty() || !s[..at].trim_end().ends_with("{ i32, i1 }") {
                return Err(refuse());
            }
            let [a, c] = parts(args)[..] else {
                return Err(self.syntax(line, "wrong number of intrinsic operands"));
            };
            let ((wa, xa), (wb, xb)) = (self.typed(line, a)?, self.typed(line, c)?);
            if wa != 32 || wb != 32 {
                return Err(self.syntax(line, "intrinsic operand of another width"));
            }
            self.overflows
                .insert(name, (callee == "llvm.sadd.with.overflow.i32", xa, xb));
            return Ok(());
        }
        let base = match callee.split('.').collect::<Vec<_>>()[..] {
            ["llvm", "usub", "sat", ..] => "llvm.usub.sat".to_string(),
            ["llvm", f, ..] => format!("llvm.{f}"),
            _ => return Err(refuse()),
        };
        let f = match base.as_str() {
            "llvm.fshl" => Intrinsic::Fshl,
            "llvm.fshr" => Intrinsic::Fshr,
            "llvm.umin" => Intrinsic::Umin,
            "llvm.umax" => Intrinsic::Umax,
            "llvm.smin" => Intrinsic::Smin,
            "llvm.smax" => Intrinsic::Smax,
            "llvm.abs" => Intrinsic::Abs,
            "llvm.bitreverse" => Intrinsic::Bitreverse,
            "llvm.bswap" => Intrinsic::Bswap,
            "llvm.scmp" => Intrinsic::Scmp,
            "llvm.ctpop" => Intrinsic::Ctpop,
            "llvm.usub.sat" => Intrinsic::UsubSat,
            "llvm.ctlz" => Intrinsic::Ctlz,
            _ => return Err(refuse()),
        };
        let width = if self.counted && f == Intrinsic::Umin {
            self.ty_val(line, ret)?
        } else {
            self.ty(line, ret)?
        };
        if matches!(f, Intrinsic::UsubSat | Intrinsic::Ctlz | Intrinsic::Bswap) && width != 32 {
            return Err(refuse());
        }
        // the overload suffix: the result type, and for `llvm.scmp` the
        // operands' type too, which must be the same width
        let ty = ret.unwrap_or_default();
        let suffix = match f {
            Intrinsic::Scmp => format!(".{ty}.{ty}"),
            _ => format!(".{ty}"),
        };
        if callee != format!("{base}{suffix}") {
            return Err(refuse());
        }
        let mut args = parts(args);
        if f == Intrinsic::Abs {
            // `is_int_min_poison`, an `i1` constant: when true the result
            // at INT_MIN is poison, which the word abs gives (INT_MIN)
            // refines; the lifter drops it, the checker reads it
            match args.pop().map(|a| self.typed(line, a)) {
                Some(Ok((1, crate::llvm::Operand::Const(_)))) => {}
                _ => return Err(self.syntax(line, "`llvm.abs` takes an `i1` constant flag")),
            }
        } else if f == Intrinsic::Ctlz {
            // `is_zero_poison`: only `i1 false` (`ctlz(0) = 32`) is accepted
            match args.pop().map(|a| self.typed(line, a)) {
                Some(Ok((1, crate::llvm::Operand::Const(0)))) => {}
                _ => {
                    return Err(self.unsupported(
                        line,
                        "`llvm.ctlz.i32` with `is_zero_poison` other than `i1 false`".to_string(),
                    ));
                }
            }
        }
        let mut ops = Vec::new();
        for a in args {
            let (w, x) = if width == 64 {
                self.typed_val(line, a)?
            } else {
                self.typed(line, a)?
            };
            if w != width {
                return Err(self.syntax(line, "intrinsic operand of another width"));
            }
            ops.push(x);
        }
        if ops.len() != f.arity() {
            return Err(self.syntax(line, "wrong number of intrinsic operands"));
        }
        b.insts.push(Inst {
            name,
            width,
            arg_width: width,
            op: Op::Intrinsic(f, ops),
            line,
        });
        Ok(())
    }
}

fn bin(op: &str) -> Bin {
    match op {
        "add" => Bin::Add,
        "sub" => Bin::Sub,
        "mul" => Bin::Mul,
        "xor" => Bin::Xor,
        "and" => Bin::And,
        "or" => Bin::Or,
        "shl" => Bin::Shl,
        "lshr" => Bin::Lshr,
        _ => Bin::Ashr,
    }
}

fn pred(p: &str) -> Option<Pred> {
    Some(match p {
        "eq" => Pred::Eq,
        "ne" => Pred::Ne,
        "ugt" => Pred::Ugt,
        "uge" => Pred::Uge,
        "ult" => Pred::Ult,
        "ule" => Pred::Ule,
        "sgt" => Pred::Sgt,
        "sge" => Pred::Sge,
        "slt" => Pred::Slt,
        "sle" => Pred::Sle,
        _ => return None,
    })
}
