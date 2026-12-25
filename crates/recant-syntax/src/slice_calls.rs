//! Slices (spec/lang/README.md, Slices): a slice parameter `a` of procedure
//! `p` has two home words, its base address `_p_a__base` and its length
//! `_p_a__len`, and each access `a[i]` checks `i < _p_a__len` before and
//! after it touches `m[_p_a__base + i]` ([`crate::arrays::lower_access`]).
//!
//! A call passes a whole array or slice, or `a[lo..hi]`. Before the call it
//! checks `lo <= hi <= len(a)` and that two slice arguments of one array do
//! not overlap, computes the base and length into two words of its own
//! (`t ^= ...` on zero words), and swaps them into the homes. After the call
//! it swaps them back, computes them away and checks again. The sequence is
//! its own mirror, so `uncall` and backward runs need no new rule. The two
//! words join the call's frame ([`crate::frames`]), so a recursive call
//! keeps the caller's base and length.

use crate::arrays::{Param, SliceInfo};
use crate::params::{Arg, RawStmt};
use crate::scoped::desugar;
use crate::slice_read::word;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use std::collections::HashSet;

/// Fresh zero words for the slices of each call.
pub(crate) struct Temps<'a> {
    pub(crate) slots: &'a mut Vec<Name>,
    pub(crate) taken: &'a mut HashSet<String>,
}

impl Temps<'_> {
    /// A fresh slot named `stem`, or `stem_k` with the first free `k`.
    pub(crate) fn fresh(&mut self, stem: &str, span: Span) -> String {
        let mut text = stem.to_string();
        let mut k = 0usize;
        while self.taken.contains(&text) {
            k += 1;
            text = format!("{stem}_{k}");
        }
        self.taken.insert(text.clone());
        self.slots.push(Name {
            text: text.clone(),
            span,
        });
        text
    }
}

/// The slice arguments of one call.
#[derive(Default)]
pub(crate) struct SliceCall<'a> {
    checks: Vec<Expr>,
    compute: Vec<(String, Expr)>,
    swaps: Vec<(String, String)>,
    ranged: Vec<(&'a Arg, &'a Param)>,
    /// The words that hold each slice's base and length.
    pub(crate) frame: Vec<String>,
}

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    let span = a.span;
    Expr {
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
        span,
    }
}

/// `a < b`, or `None` when it is always false (`b` is 0).
fn lt(a: Expr, b: Expr) -> Option<Expr> {
    (!matches!(b.kind, ExprKind::Lit(0))).then(|| bin(BinOp::Lt, a, b))
}

/// `a == 0`: none of the conditions `a` sums is true.
fn none(a: Expr) -> Expr {
    let span = a.span;
    bin(
        BinOp::Eq,
        a,
        Expr {
            kind: ExprKind::Lit(0),
            span,
        },
    )
}

impl<'a> SliceCall<'a> {
    /// Pass `arg` to the slice parameter `param` whose homes are `home`.
    pub(crate) fn arg(
        &mut self,
        arg: &'a Arg,
        param: &'a Param,
        (root, home): (&str, &SliceInfo),
        temps: &mut Temps,
    ) {
        let span = arg.name.span;
        let (base, len) = match arg.range.as_deref() {
            None => (word(&arg.name, "base"), word(&arg.name, "len")),
            Some([lo, hi]) => {
                let (lo, hi) = (lo.clone(), hi.clone());
                let reversed = lt(hi.clone(), lo.clone());
                let past = lt(word(&arg.name, "len"), hi.clone());
                let bad = reversed.into_iter().chain(past);
                self.checks
                    .extend(bad.reduce(|a, b| bin(BinOp::Or, a, b)).map(none));
                for &(prev, other) in &self.ranged {
                    let same = prev.name.text == arg.name.text;
                    if same && crate::slice_check::overlap((prev, other), (arg, param)).is_none() {
                        let [lo1, hi1] = prev.range.as_deref().cloned().expect("a range");
                        if let (Some(left), Some(right), Some(first), Some(second)) = (
                            lt(lo.clone(), hi1.clone()),
                            lt(lo1.clone(), hi.clone()),
                            lt(lo1, hi1),
                            lt(lo.clone(), hi.clone()),
                        ) {
                            let full = bin(BinOp::And, first, second);
                            let meet = bin(BinOp::And, left, right);
                            self.checks.push(none(bin(BinOp::And, meet, full)));
                        }
                    }
                }
                self.ranged.push((arg, param));
                let base = bin(BinOp::Add, word(&arg.name, "base"), lo.clone());
                (base, bin(BinOp::Sub, hi, lo))
            }
        };
        let at = temps.fresh(&format!("{root}__at"), span);
        let count = temps.fresh(&format!("{root}__count"), span);
        self.compute.push((at.clone(), base));
        self.compute.push((count.clone(), len));
        self.swaps.push((at.clone(), home.base.clone()));
        self.swaps.push((count.clone(), home.len.clone()));
        self.frame.extend([at, count]);
    }

    /// The statements before the call and after it.
    pub(crate) fn around(&self, span: Span) -> (Vec<RawStmt>, Vec<RawStmt>) {
        let name = |text: &String| Name {
            text: text.clone(),
            span,
        };
        let swap = |(x, y): &(String, String)| {
            RawStmt::Core(Stmt {
                kind: StmtKind::Swap(name(x), name(y)),
                span,
            })
        };
        let set =
            |(t, e): &(String, Expr)| desugar::update(UpdateOp::Xor, &name(t), e.clone(), span);
        let check = |c: &Expr| desugar::assert(c.clone(), span);
        let mut pre: Vec<RawStmt> = self.checks.iter().map(check).collect();
        pre.extend(self.compute.iter().map(set));
        pre.extend(self.swaps.iter().map(swap));
        let mut post: Vec<RawStmt> = self.swaps.iter().rev().map(swap).collect();
        post.extend(self.compute.iter().rev().map(set));
        post.extend(self.checks.iter().rev().map(check));
        (pre, post)
    }
}
