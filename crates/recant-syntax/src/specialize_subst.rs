//! Renaming a template body for one specialization ([`crate::specialize`]):
//! each parameter name becomes its argument's word, and a slice word
//! `a#base` or `a#len` ([`crate::slice_calls`]) becomes the base or length
//! of the array or slice that `a` names: a number for a fixed array, a home
//! word for a slice.

use crate::arrays::{ArrayLayout, Region};
use recant_ast::ast::{Expr, ExprKind, Name, Stmt, StmtKind};
use std::collections::HashMap;

/// The separator of a slice word: `a#base`, `a#len`.
pub(crate) const SLICE_WORD: char = '#';

pub(crate) struct Subst<'a> {
    pub(crate) env: &'a HashMap<String, String>,
    pub(crate) layout: &'a ArrayLayout,
}

impl Subst<'_> {
    pub(crate) fn name(&self, x: &Name) -> Name {
        match self.env.get(x.text.as_str()) {
            Some(target) => Name {
                text: target.clone(),
                span: x.span,
            },
            None => x.clone(),
        }
    }

    pub(crate) fn core(&self, st: &Stmt) -> Stmt {
        let kind = match &st.kind {
            StmtKind::Skip => StmtKind::Skip,
            StmtKind::Update { op, x, e } => StmtKind::Update {
                op: *op,
                x: self.name(x),
                e: self.expr(e),
            },
            StmtKind::Swap(x, y) => StmtKind::Swap(self.name(x), self.name(y)),
            StmtKind::Mem { op, x, e } => StmtKind::Mem {
                op: *op,
                x: self.name(x),
                e: self.expr(e),
            },
            StmtKind::Park { z, x } => StmtKind::Park {
                z: *z,
                x: self.name(x),
            },
            StmtKind::Wake { z, x } => StmtKind::Wake {
                z: *z,
                x: self.name(x),
            },
            StmtKind::Burn(x) => StmtKind::Burn(self.name(x)),
            StmtKind::InExch(x) => StmtKind::InExch(self.name(x)),
            StmtKind::InEnd(x) => StmtKind::InEnd(self.name(x)),
            StmtKind::OutCommit(x) => StmtKind::OutCommit(self.name(x)),
            StmtKind::If { .. }
            | StmtKind::Loop { .. }
            | StmtKind::Call(_)
            | StmtKind::Uncall(_) => st.kind.clone(),
        };
        Stmt {
            kind,
            span: st.span,
        }
    }

    pub(crate) fn expr(&self, e: &Expr) -> Expr {
        let kind = match &e.kind {
            ExprKind::Lit(v) => ExprKind::Lit(*v),
            ExprKind::Var(x) => match self.slice_word(x) {
                Some(kind) => kind,
                None => ExprKind::Var(self.name(x)),
            },
            ExprKind::Bin(op, a, b) => {
                ExprKind::Bin(*op, Box::new(self.expr(a)), Box::new(self.expr(b)))
            }
            ExprKind::Not(a) => ExprKind::Not(Box::new(self.expr(a))),
            ExprKind::Shift(op, a, k) => ExprKind::Shift(*op, Box::new(self.expr(a)), *k),
            ExprKind::Wide(lane, args) => {
                ExprKind::Wide(*lane, Box::new(args.each_ref().map(|a| self.expr(a))))
            }
        };
        Expr { kind, span: e.span }
    }

    fn slice_word(&self, x: &Name) -> Option<ExprKind> {
        let (root, part) = x.text.split_once(SLICE_WORD)?;
        let root = self.env.get(root).map_or(root, String::as_str);
        Some(match (self.layout.region(root)?, part) {
            (Region::Fixed(info), "base") => ExprKind::Lit(info.base),
            (Region::Fixed(info), _) => ExprKind::Lit(info.len),
            (Region::Slice(slice), "base") => word(&slice.base, x),
            (Region::Slice(slice), _) => word(&slice.len, x),
        })
    }
}

fn word(text: &str, at: &Name) -> ExprKind {
    ExprKind::Var(Name {
        text: text.to_string(),
        span: at.span,
    })
}
