//! The structural check's record of each planned two-word or four-word
//! group it walks ([`crate::rmir_wide_plan`], #1227, #1237): the statements its lines took, the
//! reads of its inputs before them and the variable that holds each output
//! after them, for [`crate::rmir_wide`]. It records only: what it checks
//! is the check's own walk. Trusted code, with the rest of the check.

use crate::lift_struct_path::{Path, St};
use crate::llvm_ir::Arg;
use crate::rmir_wide_plan::Part;
use recant_ast::ast::{Expr, ExprKind, Stmt};

/// A walk of a part's lines.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    /// The part, by group.
    pub(crate) group: usize,
    /// The statements the lines took, in order.
    pub(crate) stmts: Vec<Stmt>,
    /// The read of each input before them.
    pub(crate) ins: Vec<Expr>,
    /// The variable that holds each output after them, where one does.
    pub(crate) outs: Vec<Option<String>>,
}

/// A walk of a part's lines under way: the part, where its statements
/// start and its inputs' reads.
pub(crate) struct Open {
    group: usize,
    at: usize,
    ins: Vec<Expr>,
}

/// The planned parts and what the walk recorded.
pub(crate) struct Wide {
    pub(crate) parts: Vec<Option<Part>>,
    pub(crate) sites: Vec<Site>,
    open: Option<Open>,
}

impl Wide {
    /// The walk's record of the parts `parts`, empty.
    pub(crate) fn new(parts: Vec<Option<Part>>) -> Self {
        Wide {
            parts,
            sites: Vec::new(),
            open: None,
        }
    }
}

impl St<'_> {
    /// Before instruction `k` of block `b`, statement `at`: a part that
    /// starts there opens, with its inputs read.
    pub(crate) fn wide_before(&mut self, p: &Path, (b, k): (usize, usize), at: usize) {
        let starts = |x: &Option<Part>| {
            x.as_ref()
                .is_some_and(|x| (x.block, x.lines.start) == (b, k))
        };
        let Some(group) = self.wide.parts.iter().position(starts) else {
            return;
        };
        let part = self.wide.parts[group].as_ref().expect("a part");
        let ins: Option<Vec<Expr>> = (part.ins.iter())
            .map(|(n, _)| self.read(p, &Arg::Local(n.clone())).ok())
            .collect();
        self.wide.open = ins.map(|ins| Open { group, at, ins });
    }

    /// Before instruction `k` of block `b`, statement `at`, after a step:
    /// the open part's walk is recorded when its lines end exactly there.
    pub(crate) fn wide_after(
        &mut self,
        p: &Path,
        (b, k): (usize, usize),
        stmts: &[Stmt],
        at: usize,
    ) {
        let Some(o) = self.wide.open.take() else {
            return;
        };
        let part = self.wide.parts[o.group].as_ref().expect("a part");
        if part.block != b || k < part.lines.end {
            self.wide.open = Some(o);
            return;
        }
        let Some(taken) = stmts.get(o.at..at).filter(|_| k == part.lines.end) else {
            return;
        };
        let var = |e: Expr| match e.kind {
            ExprKind::Var(x) => Some(x.text),
            _ => None,
        };
        let outs = (part.outs.iter())
            .map(|x| self.read(p, &Arg::Local(x.name.clone())).ok().and_then(var))
            .collect();
        self.wide.sites.push(Site {
            group: o.group,
            stmts: taken.to_vec(),
            ins: o.ins,
            outs,
        });
    }
}
