//! The reading of a concrete tree into the AST, with the span of every
//! node.
//!
//! The reading knows the statement productions by name (each is one core
//! form) and the operators through [`Spelled`]; it does not restate the
//! expression levels: an expression production is a list of operands and
//! operators, folded to the left, so the grammar alone fixes precedence and
//! associativity.
//!
//! Declaration and procedure-header reading live in [`crate::read_decl`];
//! statement reading lives in [`crate::read_stmt`].

use crate::arrays::ArrayLayout;
use crate::ast::{BinOp, Expr, ExprKind, Name, Program, ShiftOp, Spelled};
use crate::contracts::Found;
use crate::contracts_template::{self, Expanded};
use crate::derived_ops::{self, Derived};
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::lexer::{Kind, Token};
use crate::params::{self, RawProc};
use crate::parse::FileContext;
use crate::scoped::Locals;
use crate::secret::Taint;
use crate::signed::{self, At};
use crate::span::Span;
use crate::structs::{ConstWord, StructLayout};
use crate::typecheck;
use crate::typecheck_cmp;
use crate::types::ExprType;
use crate::with_uncompute::WithBlock;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

/// The diagnostic of an expression that chains more than [`MAX_DEPTH`]
/// operators, or of a program that nests deeper (`nesting`).
pub(crate) fn too_deep(span: Span, nesting: bool) -> Diagnostic {
    let message = match nesting {
        true => format!(
            "the program nests more than {MAX_DEPTH} grammar productions deep here; \
             a pair of parentheses takes 11 of them, an `if` or a `from` 3, a `!` 1"
        ),
        false => format!("an expression chains more than {MAX_DEPTH} operators"),
    };
    Diagnostic::new(Code::TooDeep, span, message)
}

/// The reader of one parse.
pub(crate) struct Reader<'a> {
    pub(crate) toks: &'a [Token],
    /// The scopes of the locals ([`crate::scoped`]).
    pub(crate) locals: RefCell<Locals>,
    /// Whether the program declares any `array` (top-level or parameter).
    pub(crate) has_arrays: Cell<bool>,
    /// The contracts read, which the program erases ([`crate::contracts`]).
    pub(crate) contracts: RefCell<Found>,
    /// The `with`s of the procedure being read ([`crate::with_uncompute`]).
    pub(crate) withs: RefCell<Vec<WithBlock>>,
}

/// An operator node of an expression production.
enum Operator {
    Bin(BinOp),
    Shift(ShiftOp),
    Derived(Derived),
    Not,
    Complement,
}

/// The deepest production of a chain of one-child nodes.
pub(crate) fn leaf(n: &Cst) -> &Cst {
    match n.kids.as_slice() {
        [only] => leaf(only),
        _ => n,
    }
}

fn operator(n: &Cst) -> Option<Operator> {
    let r = leaf(n).rule;
    BinOp::from_rule(r)
        .map(Operator::Bin)
        .or(ShiftOp::from_rule(r).map(Operator::Shift))
        .or(Derived::from_rule(r).map(Operator::Derived))
        .or((r == Rule::Not).then_some(Operator::Not))
        .or((r == Rule::Complement).then_some(Operator::Complement))
}

pub(crate) fn kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    n.kids.iter().filter(|k| k.rule == r).collect()
}

impl<'a> Reader<'a> {
    /// The reader of `toks`.
    pub(crate) fn new(toks: &'a [Token]) -> Self {
        Reader {
            toks,
            locals: RefCell::default(),
            has_arrays: Cell::new(false),
            contracts: RefCell::default(),
            withs: RefCell::default(),
        }
    }

    /// The span of the tokens of `n`.
    pub(crate) fn span(&self, n: &Cst) -> Span {
        let first = self.toks.get(n.start).map(|t| t.span);
        let last = self.toks.get(n.end.wrapping_sub(1)).map(|t| t.span);
        match (first, last) {
            (Some(a), Some(b)) if n.end > n.start => a.to(b),
            (Some(a), _) => Span::point(a.start),
            _ => Span::default(),
        }
    }

    pub(crate) fn odd(&self, n: &Cst) -> Diagnostic {
        Diagnostic::new(
            Code::Syntax,
            self.span(n),
            format!("the parser does not know this shape of {}", n.rule.name()),
        )
    }

    pub(crate) fn name(&self, n: &Cst) -> Result<Name, Diagnostic> {
        let n = leaf(n);
        match self.toks.get(n.start) {
            Some(t) if n.rule == Rule::Identifier && t.kind == Kind::Identifier => Ok(Name {
                text: t.text.clone(),
                span: t.span,
            }),
            _ => Err(self.odd(n)),
        }
    }

    pub(crate) fn number(&self, n: &Cst) -> Result<u32, Diagnostic> {
        match self.toks.get(n.start).map(|t| t.kind) {
            Some(Kind::Number(v)) if n.rule == Rule::Number => Ok(v),
            _ => Err(self.odd(n)),
        }
    }

    pub(crate) fn const_word(&self, n: &Cst) -> Result<ConstWord, Diagnostic> {
        let n = leaf(n);
        match n.rule {
            Rule::Number => Ok(ConstWord::Lit(self.number(n)?, self.span(n))),
            Rule::Identifier => Ok(ConstWord::Ident(self.name(n)?)),
            _ => Err(self.odd(n)),
        }
    }

    pub(crate) fn place(&self, n: &Cst) -> Result<Vec<Name>, Diagnostic> {
        let ids = kids(n, Rule::Identifier);
        if ids.is_empty() {
            return Err(self.odd(n));
        }
        ids.into_iter().map(|id| self.name(id)).collect()
    }

    /// The program of `n`, or every diagnostic of its reading.
    pub(crate) fn program(
        &self,
        n: &Cst,
        file: Option<&FileContext<'_>>,
    ) -> Result<Program, Vec<Diagnostic>> {
        let imports = self.import_decls(n).map_err(|d| vec![d])?;
        if !imports.is_empty() {
            let Some(file) = file else {
                let ds = imports
                    .into_iter()
                    .map(|(raw, span)| {
                        Diagnostic::new(
                            Code::Import,
                            span,
                            format!(
                                "cannot resolve `import \"{raw}\"` without a source file path (use `parse_file`)"
                            ),
                        )
                    })
                    .collect();
                return Err(ds);
            };
            return crate::imports::build_program(self, n, &imports, file);
        }
        let mut decl_errors = Vec::new();
        let (vars, layout, raw_procs, span) =
            self.unscoped(n, &mut decl_errors).map_err(|d| vec![d])?;
        let (slots, struct_layout, suppressed, mut errors) = self.locals.take().finish();
        errors.extend(decl_errors);
        self.finish_program(
            vars,
            slots,
            layout,
            struct_layout,
            suppressed,
            raw_procs,
            0,
            span,
            errors,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_program(
        &self,
        mut vars: Vec<Name>,
        slots: Vec<Name>,
        layout: ArrayLayout,
        struct_layout: StructLayout,
        suppressed: HashSet<String>,
        raw_procs: Vec<RawProc>,
        imported_count: usize,
        span: Span,
        mut errors: Vec<Diagnostic>,
    ) -> Result<Program, Vec<Diagnostic>> {
        crate::if_exit::check_from(&raw_procs, imported_count, &struct_layout, &mut errors);
        let slot_names: HashSet<&str> = slots.iter().map(|s| s.text.as_str()).collect();
        crate::with_uncompute::check_from(
            &raw_procs,
            imported_count,
            &struct_layout,
            &slot_names,
            &mut errors,
        );
        // a contract's template is built from the procedures as read
        let raw = (!self.contracts.borrow().list.is_empty()).then(|| raw_procs.clone());
        let expanded = params::expand(
            &vars,
            &slots,
            &layout,
            &struct_layout,
            &suppressed,
            raw_procs,
            &mut errors,
        );
        if !errors.is_empty() {
            return Err(crate::diag::sorted_unique(errors));
        }
        vars.extend(slots);
        let (procs, origins, loops) = expanded.unwrap_or_default();
        let mut found = self.contracts.borrow_mut();
        (found.origins, found.loops) = (origins, loops);
        drop(found);
        if let Some(raw) = raw {
            let x = Expanded {
                raw: &raw,
                vars: &vars,
                procs: &procs,
                layout: &layout,
                structs: &struct_layout,
            };
            let mut found = self.contracts.borrow_mut();
            found.arrays = contracts_template::regions(&layout);
            contracts_template::build(&mut found.list, &x);
        }
        Ok(Program { vars, procs, span })
    }

    /// The amount of a shift: its `const word`'s value.
    pub(crate) fn shift_amount(&self, n: &Cst) -> Result<u32, Diagnostic> {
        let cw = self.const_word(n)?;
        Ok(self.locals.borrow_mut().const_word(&cw).unwrap_or(0))
    }

    /// An expression production, its static type, and the first secret word
    /// it reads outside a `declassify` (Law L8, [`crate::secret`]).
    pub(crate) fn expr_typed(&self, n: &Cst) -> Result<(Expr, ExprType, Taint), Diagnostic> {
        self.expr_depth(n).map(|(e, ty, _, taint)| (e, ty, taint))
    }

    /// The expression of `n`, its inferred [`ExprType`], the depth of its
    /// tree and its taint. A chain of left-grouped operators nests one level
    /// per operator, so a long flat chain is refused here at [`MAX_DEPTH`], as
    /// the engine refuses deep nesting: every pass walks expressions
    /// recursively. Any operator over a secret operand is secret;
    /// `declassify(e)` is `e`, public.
    fn expr_depth(&self, n: &Cst) -> Result<(Expr, ExprType, usize, Taint), Diagnostic> {
        let span = self.span(n);
        let at = |kind| Expr { kind, span };
        match n.rule {
            Rule::Number => {
                let v = self.number(n)?;
                return Ok((at(ExprKind::Lit(v)), ExprType::Literal(v), 1, None));
            }
            Rule::Place => {
                let (e, ty) = self.read_place(n)?;
                let taint = self.place_taint(n, &e)?;
                return Ok((e, ty, 1, taint));
            }
            Rule::ArrayRead => return Ok((at(ExprKind::Lit(0)), ExprType::Error, 1, None)),
            Rule::DeclassifyValue => {
                let [inner] = kids(n, Rule::Expression)[..] else {
                    return Err(self.odd(n));
                };
                let (mut e, ty, d, _) = self.expr_depth(inner)?;
                e.span = span;
                return Ok((e, ty, d + 1, None));
            }
            _ => {}
        }
        let parts: Vec<&Cst> = n
            .kids
            .iter()
            .filter(|k| operator(k).is_some() || k.rule.terminal().is_none())
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        match (operator(first), rest) {
            (Some(Operator::Not), [a]) => {
                let (a, ty, d, t) = self.expr_depth(a)?;
                let out_ty = typecheck::check_not(ty, span, &mut self.locals.borrow_mut().errors);
                return Ok((at(ExprKind::Not(Box::new(a))), out_ty, d + 1, t));
            }
            // -a: 0 - a (crate::derived_ops); an operand never starts a
            // binary production, so a `-` first is the prefix
            (Some(Operator::Bin(BinOp::Sub)), [a]) => {
                let (a, ty, d, t) = self.expr_depth(a)?;
                let out_ty =
                    typecheck::check_negate(ty, span, &mut self.locals.borrow_mut().errors);
                let at = At {
                    op: span,
                    whole: span,
                };
                return Ok((derived_ops::negate(a, at), out_ty, d + 1, t));
            }
            // ~a: a ^ 0xFFFFFFFF, the literal at the `~`
            (Some(Operator::Complement), [a]) => {
                let (a, ty, d, t) = self.expr_depth(a)?;
                let out_ty =
                    typecheck::check_complement(ty, span, &mut self.locals.borrow_mut().errors);
                let ones = Expr {
                    kind: ExprKind::Lit(u32::MAX),
                    span: self.span(first),
                };
                let kind = ExprKind::Bin(BinOp::Xor, Box::new(a), Box::new(ones));
                return Ok((at(kind), out_ty, d + 1, t));
            }
            _ => {}
        }
        let (mut acc, mut acc_ty, mut depth, mut taint) = self.expr_depth(first)?;
        if rest.is_empty() {
            // one operand: the expression of `n` itself, with the
            // parentheses `n` writes around it
            acc.span = span;
            return Ok((acc, acc_ty, depth, taint));
        }
        for pair in rest.chunks(2) {
            let [op, rhs] = pair else {
                return Err(self.odd(n));
            };
            let span = acc.span.to(self.span(rhs));
            let kind = match operator(op) {
                Some(Operator::Bin(b)) => {
                    let (r, r_ty, d, t) = self.expr_depth(rhs)?;
                    depth = depth.max(d);
                    taint = taint.or(t);
                    acc_ty = typecheck::check_bin(
                        b,
                        acc_ty,
                        r_ty,
                        span,
                        &mut self.locals.borrow_mut().errors,
                    );
                    ExprKind::Bin(b, Box::new(acc), Box::new(r))
                }
                Some(Operator::Shift(s)) => {
                    let k = self.shift_amount(rhs)?;
                    acc_ty = typecheck::check_shift(
                        s,
                        false,
                        acc_ty,
                        k,
                        span,
                        &mut self.locals.borrow_mut().errors,
                    );
                    ExprKind::Shift(s, Box::new(acc), k)
                }
                // a derived form: its core operators (crate::derived_ops)
                Some(Operator::Derived(d)) => {
                    let at = At {
                        op: self.span(op),
                        whole: span,
                    };
                    depth += d.depth() - 1;
                    match d {
                        Derived::Binary(b) => {
                            let (r, r_ty, rd, t) = self.expr_depth(rhs)?;
                            depth = depth.max(rd + d.depth() - 1);
                            taint = taint.or(t);
                            acc_ty = typecheck_cmp::check_derived_bin(
                                b,
                                acc_ty,
                                r_ty,
                                span,
                                &mut self.locals.borrow_mut().errors,
                            );
                            b.apply(acc, r, at).kind
                        }
                        Derived::ShiftRight => {
                            let k = self.shift_amount(rhs)?;
                            acc_ty = typecheck::check_shift(
                                ShiftOp::Right,
                                true,
                                acc_ty,
                                k,
                                span,
                                &mut self.locals.borrow_mut().errors,
                            );
                            signed::shift_right(acc, k, at).kind
                        }
                    }
                }
                _ => return Err(self.odd(op)),
            };
            acc = Expr { kind, span };
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(op), false));
            }
        }
        Ok((acc, acc_ty, depth, taint))
    }
}
