#![doc = "Branchless MIN/MAX lowering for runs of history-bit compare-swaps when the history word starts at zero, with an exact fallback for arbitrary non-zero history words."]

use crate::shape::Node;
use crate::stmt::Body;
use crate::undo::Undo;
use crate::vars::Vars;
use crate::wide_lift::unbiased;
use recant_mir::ir::{BinOp, Dir, Expr, Instr, UpdateOp};
use std::fmt::Write;

const MAX_RUN: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CswapOp {
    pub(crate) hist: usize,
    pub(crate) less: usize,
    pub(crate) greater: usize,
    pub(crate) signed: bool,
}

fn bit_zero_test(e: &Expr, vars: &Vars, hist: usize) -> bool {
    let Expr::Bin(BinOp::And, a, b) = e else {
        return false;
    };
    match (&**a, &**b) {
        (Expr::Val(v), Expr::Lit(1)) | (Expr::Lit(1), Expr::Val(v)) => {
            vars.get(*v).ok() == Some(hist)
        }
        _ => false,
    }
}

fn compare_vars(e: &Expr, vars: &Vars) -> Option<(usize, usize, bool)> {
    let Expr::Bin(BinOp::Lt, a, b) = e else {
        return None;
    };
    if let (Expr::Val(x), Expr::Val(y)) = (&**a, &**b) {
        return Some((vars.get(*x).ok()?, vars.get(*y).ok()?, false));
    }
    if let (Some(Expr::Val(x)), Some(Expr::Val(y))) = (unbiased(a), unbiased(b)) {
        return Some((vars.get(x).ok()?, vars.get(y).ok()?, true));
    }
    None
}

pub(crate) fn match_inline(ns: &[Node<'_>], vars: &Vars) -> Option<CswapOp> {
    if ns.len() < 3 {
        return None;
    }
    let Node::Instr(Instr::Update {
        op: UpdateOp::Rotl,
        src: h0,
        e: Expr::Lit(1),
        ..
    }) = ns[0]
    else {
        return None;
    };
    let hist = vars.get(*h0).ok()?;
    let Node::Instr(Instr::Update {
        op: UpdateOp::Xor,
        src: h1,
        e: cmp,
        ..
    }) = ns[1]
    else {
        return None;
    };
    if vars.get(*h1).ok()? != hist {
        return None;
    }
    let (less, greater, signed) = compare_vars(cmp, vars)?;
    if less == greater || less == hist || greater == hist {
        return None;
    }
    let Node::If {
        cond,
        then,
        els,
        join,
    } = &ns[2]
    else {
        return None;
    };
    if !els.is_empty()
        || !bit_zero_test(cond, vars, hist)
        || !bit_zero_test(join, vars, hist)
        || then.len() != 1
    {
        return None;
    }
    let Node::Instr(Instr::Swap { src, .. }) = then[0] else {
        return None;
    };
    let (sa, sb) = (vars.get(src.0).ok()?, vars.get(src.1).ok()?);
    let same_pair = (sa == less && sb == greater) || (sa == greater && sb == less);
    same_pair.then_some(CswapOp {
        hist,
        less,
        greater,
        signed,
    })
}

pub(crate) fn of_proc(ns: &[Node<'_>], vars: &Vars) -> Option<CswapOp> {
    (ns.len() == 3).then(|| match_inline(ns, vars)).flatten()
}

pub(crate) fn run(
    ns: &[Node<'_>],
    start: &[Option<&Undo>],
    end: &[bool],
    vars: &Vars,
    procs: &[Option<CswapOp>],
) -> Option<(usize, usize, Vec<CswapOp>)> {
    let mut ops = Vec::new();
    let mut pos = 0;
    let mut hist = None;
    while pos < ns.len() && ops.len() < MAX_RUN {
        if start.get(pos).is_some_and(Option::is_some) || end.get(pos).copied().unwrap_or(false) {
            break;
        }
        let step = match &ns[pos] {
            Node::Instr(Instr::Call {
                dir: Dir::Forward,
                proc,
                ..
            }) => procs.get(*proc).copied().flatten().map(|op| (1usize, op)),
            _ if pos + 3 <= ns.len()
                && (pos..pos + 3).all(|k| {
                    start.get(k).is_none_or(Option::is_none)
                        && !end.get(k).copied().unwrap_or(false)
                }) =>
            {
                match_inline(&ns[pos..pos + 3], vars).map(|op| (3usize, op))
            }
            _ => None,
        };
        let Some((len, op)) = step else {
            break;
        };
        if let Some(h) = hist {
            if op.hist != h {
                break;
            }
        } else {
            hist = Some(op.hist);
        }
        ops.push(op);
        pos += len;
    }
    let h = hist?;
    (ops.len() >= 2).then_some((pos, h, ops))
}

impl Body<'_, '_> {
    pub(crate) fn emit_cswap_run(
        &mut self,
        hist: usize,
        ops: &[CswapOp],
        raw: &[Node<'_>],
    ) -> Result<(), String> {
        let h_name = self.locals.var_name(hist);
        self.indent();
        let _ = writeln!(self.text, "if ({h_name} == 0u) {{");
        self.depth += 1;
        self.line("uint32_t rc_h = 0u;");
        let count = ops.len();
        for (idx, op) in ops.iter().enumerate() {
            let shift = count - 1 - idx;
            let g = self.locals.var_name(op.greater);
            let l = self.locals.var_name(op.less);
            self.indent();
            if op.signed {
                let _ = writeln!(
                    self.text,
                    "{{ const int32_t rc_a = (int32_t){g}, rc_b = (int32_t){l}; \
                     rc_h |= (uint32_t)(rc_b < rc_a) << {shift}u; \
                     {g} = (uint32_t)(rc_a < rc_b ? rc_a : rc_b); \
                     {l} = (uint32_t)(rc_a < rc_b ? rc_b : rc_a); }}"
                );
            } else {
                let _ = writeln!(
                    self.text,
                    "{{ const uint32_t rc_a = {g}, rc_b = {l}; \
                     rc_h |= (uint32_t)(rc_b < rc_a) << {shift}u; \
                     {g} = rc_a < rc_b ? rc_a : rc_b; \
                     {l} = rc_a < rc_b ? rc_b : rc_a; }}"
                );
            }
        }
        self.indent();
        let _ = writeln!(self.text, "{h_name} = rc_h;");
        self.depth -= 1;
        self.line("} else {");
        self.depth += 1;
        for n in raw {
            self.node(n)?;
        }
        self.depth -= 1;
        self.line("}");
        Ok(())
    }
}
