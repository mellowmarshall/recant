//! Reading slices (spec/lang/README.md, Slices): a slice parameter
//! `array a[]` (`a: &mut [u32]` in edition 2027), its length `len(a)`, a
//! run-time word, and a slice argument `a[lo..hi]`.

use crate::arrays::Param;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, VarKind};
use crate::read::{Reader, kids};
use crate::scoped::Locals;
use crate::specialize_subst::SLICE_WORD;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{Expr, ExprKind, Name};
use recant_ast::diag::{Code, Diagnostic};

impl Locals {
    /// Open slice parameter `p`: an array parameter of length 0 to the
    /// reader, whose length and base are run-time words.
    pub(crate) fn open_slice(&mut self, p: &Param, ty: ScalarType) {
        if ty.is_wide() {
            self.refuse(
                Code::TypeMismatch,
                p.name.span,
                format!(
                    "slice parameter `{}` has elements of type `{}`; a slice holds one-word elements",
                    p.name.text,
                    ty.name()
                ),
            );
        }
        self.array_params.insert(p.name.text.clone(), (0, ty));
        self.slice_params.insert(p.name.text.clone());
    }

    /// The element type of slice parameter `name`.
    pub(crate) fn slice_elem(&self, name: &str) -> Option<ScalarType> {
        (self.slice_params.contains(name))
            .then(|| self.array_params.get(name).map(|&(_, ty)| ty))
            .flatten()
    }
}

/// The name of the run-time word `part` (`base` or `len`) of the array or
/// slice `name`.
pub(crate) fn word_name(name: &str, part: &str) -> String {
    format!("{name}{SLICE_WORD}{part}")
}

/// The run-time word `part` (`base` or `len`) of the array or slice `name`.
pub(crate) fn word(name: &Name, part: &str) -> Expr {
    let text = word_name(&name.text, part);
    let span = name.span;
    Expr {
        kind: ExprKind::Var(Name { text, span }),
        span,
    }
}

impl Reader<'_> {
    /// `len(a)` of a slice parameter `a`: its length word.
    pub(crate) fn slice_length(&self, n: &Cst) -> Result<Option<(Expr, ExprType)>, Diagnostic> {
        let [place] = kids(n, Rule::Place)[..] else {
            return Ok(None);
        };
        let path = self.place(place)?;
        let [name] = &path[..] else {
            return Ok(None);
        };
        let locals = self.locals.borrow();
        Ok(
            (locals.slice_elem(&name.text))
                .map(|_| (word(name, "len"), ExprType::UntypedInt(None))),
        )
    }

    /// A slice argument `a[lo..hi]` of a call: `a` is an array or a slice,
    /// `lo` and `hi` public `u32` words.
    pub(crate) fn slice_argument(&self, n: &Cst, el: &Cst) -> Result<Arg, Diagnostic> {
        let ([place], [lo, hi]) = (&kids(el, Rule::Place)[..], &kids(el, Rule::Expression)[..])
        else {
            return Err(self.odd(el));
        };
        let mut arg = self.locals.borrow_mut().arg_place(self.place(place)?);
        if !matches!(
            arg.kind,
            VarKind::GlobalArray(..)
                | VarKind::ArrayParam(..)
                | VarKind::SliceParam(_)
                | VarKind::Free
                | VarKind::Invalid
        ) {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                self.span(place),
                format!(
                    "`{}` is not an array: a slice argument takes the elements of an array or a slice",
                    arg.source
                ),
            ));
        }
        let mut bounds = Vec::with_capacity(2);
        for bound in [lo, hi] {
            let (e, ty, taint) = self.expr_typed(bound)?;
            let mut locals = self.locals.borrow_mut();
            crate::typecheck_stmt::check_array_index(ty, e.span, &mut locals.errors);
            locals.secret_address(&taint, "a slice argument");
            bounds.push(e);
        }
        let [lo, hi]: [Expr; 2] = bounds.try_into().map_err(|_| self.odd(el))?;
        arg.range = Some(Box::new([lo, hi]));
        arg.borrow = crate::borrow::Borrow::read(n);
        arg.source = (self.toks[el.start..el.end].iter())
            .map(|t| t.text.as_str())
            .collect();
        arg.secret = self.locals.borrow().arg_leaves(&arg);
        Ok(arg)
    }
}
