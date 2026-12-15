//! The reading of procedure contracts ([`crate::contracts`]): each clause
//! of a procedure, read with its parameters open into a [`Term`] and
//! checked (`R-WF-021` to `R-WF-024`), `old`, memory and array reads
//! found in a body, and the record of a contract.

use recant_ast::ast::{BinOp, Expr, ExprKind, Name, ShiftOp};

use crate::contract_wrap::{self, Side as Operand, operands};
use crate::derived_ops::{self, Derived};
use crate::engine::{Cst, MAX_DEPTH};
use crate::enum_operands::EnumType;
use crate::grammar::Rule;
use crate::narrow_wrap::narrow;
use crate::read::{Reader, kids, leaf, too_deep};
use crate::signed::{self, At};
use crate::typecheck;
use crate::typecheck_cmp;
use crate::typecheck_stmt;
use crate::types::{ExprType, ScalarType};
use recant_ast::contracts::{Clause, Contract, Side, Term};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

/// An operator node of an expression production.
enum Op {
    Bin(BinOp),
    Derived(Derived),
    Not,
    Complement,
}

fn op(n: &Cst) -> Option<Op> {
    let r = leaf(n).rule;
    (crate::read_ops::from_rule::<BinOp>(r).map(Op::Bin))
        .or(Derived::from_rule(r).map(Op::Derived))
        .or((r == Rule::Not).then_some(Op::Not))
        .or((r == Rule::Complement).then_some(Op::Complement))
}

type Word = (Option<(Term, ExprType)>, Option<EnumType>);

type Elem = (String, Term, Option<ScalarType>, Option<EnumType>, usize);

fn err(code: Code, span: Span, message: String) -> Diagnostic {
    Diagnostic::new(code, span, message)
}

impl Reader<'_> {
    /// The clauses of procedure `p`, read with its parameters open; each
    /// violation into `errors`.
    pub(crate) fn clauses(
        &self,
        p: &Cst,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<Vec<Clause>, Diagnostic> {
        let mut out = Vec::new();
        for c in kids(p, Rule::ContractClause) {
            let side = match c.kids.as_slice() {
                [k] if k.rule == Rule::RequiresClause => Side::Requires,
                [k] if k.rule == Rule::EnsuresClause => Side::Ensures,
                _ => return Err(self.odd(c)),
            };
            let Some((term, term_ty, span)) = self.condition(c, side, errors)? else {
                continue;
            };
            typecheck_stmt::check_cond(term_ty, span, errors);
            out.push(Clause { side, term, span });
        }
        Ok(out)
    }

    /// The `contract condition` of the clause `c` (a contract clause or a
    /// loop clause, [`crate::loop_spec`]): its term, type and span, or
    /// `None` (diagnosed `R-WF-022`) for a statement form.
    pub(crate) fn condition(
        &self,
        c: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<Option<(Term, ExprType, Span)>, Diagnostic> {
        let cond = c.kids.iter().flat_map(|k| kids(k, Rule::ContractCondition));
        let Some(form) = cond.flat_map(|k| k.kids.first()).next() else {
            return Err(self.odd(c));
        };
        let span = self.span(form);
        let what = match form.rule {
            Rule::Expression => None,
            Rule::ContractAssignment => {
                Some("`x = e` would assign `x`; write `x == e` for the equality")
            }
            Rule::Swap => Some("a swap would write both its words"),
            _ => Some("an update would write its word"),
        };
        if let Some(what) = what {
            let m = format!("a contract clause is a condition, proved and never run: {what}");
            errors.push(err(Code::ContractEffect, span, m));
            return Ok(None);
        }
        crate::casts::reject_contract_casts(form, self)?;
        let (term, term_ty, _) = if self.has_wide_contract_terms(form) {
            self.wide_contract_term(form, side, errors)?
        } else {
            let (term, ty, depth, _) = self.term(form, side, errors)?;
            (term, ty, depth)
        };
        Ok(Some((term, term_ty, span)))
    }

    /// The term of an expression production `n`, its inferred [`ExprType`],
    /// and its depth (the reading of [`Reader::expr_typed`], with `old` and
    /// memory reads).
    pub(crate) fn term(
        &self,
        n: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(Term, ExprType, usize, bool), Diagnostic> {
        let (term, ty, enum_ty, depth, unwrapped) = self.term_operand(n, side, errors)?;
        crate::enum_operands::require_scalar(enum_ty.as_ref(), self.span(n))?;
        Ok((term, ty, depth, unwrapped))
    }

    fn index_term(
        &self,
        n: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(Term, ExprType, usize), Diagnostic> {
        let (term, ty, depth, unwrapped) = self.term(n, side, errors)?;
        let s = Operand::new(term, ty, depth, unwrapped).wrapped(self.span(n))?;
        Ok((s.term, ty, s.depth))
    }

    pub(crate) fn term_operand(
        &self,
        n: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(Term, ExprType, Option<EnumType>, usize, bool), Diagnostic> {
        let span = self.span(n);
        if let Some((t, ty, enum_ty)) = self.contract_const_term(n)? {
            return Ok((t, ty, enum_ty, 1, false));
        }
        match n.rule {
            Rule::Number | Rule::CharacterLiteral => {
                let v = self.number(n)?;
                return Ok((Term::Lit(v), ExprType::Literal(v), None, 1, false));
            }
            Rule::ByteLiteralRead | Rule::ByteLength | Rule::VariantTag => {
                let enum_ty = if n.rule == Rule::VariantTag {
                    self.variant_tag(n).ok().and_then(|(owner, variant)| {
                        crate::enums::tag(&self.locals.borrow().structs, &owner, &variant)
                            .map(|_| crate::enum_operands::EnumType::non_strict(owner.text))
                    })
                } else {
                    None
                };
                let (word, ty) = self.fold_word(n, self.const_expr(n)?)?;
                let recant_ast::ast::ExprKind::Lit(value) = word.kind else {
                    return Err(self.odd(n));
                };
                return Ok((Term::Lit(value), ty, enum_ty, 1, false));
            }
            Rule::Place => {
                let (word, enum_ty) = self.word(n, errors)?;
                let (t, ty) = word.unwrap_or((Term::Lit(0), ExprType::Error));
                return Ok((t, ty, enum_ty, 1, false));
            }
            Rule::OldValue => {
                let (t, ty, enum_ty) = self.old(n, side, errors)?;
                return Ok((t, ty, enum_ty, 1, false));
            }
            // a contract reads secrets freely: declassify(e) is e
            Rule::DeclassifyValue => {
                let [e] = kids(n, Rule::Expression)[..] else {
                    return Err(self.odd(n));
                };
                let (t, ty, d, unwrapped) = self.term(e, side, errors)?;
                return Ok((t, ty, None, d + 1, unwrapped));
            }
            Rule::MemoryRead => {
                let e = n.kids.iter().flat_map(|w| kids(w, Rule::Expression)).next();
                let e = e.ok_or_else(|| self.odd(n))?;
                self.contract_memory.set(true);
                if self.has_arrays.get() {
                    let m = "raw `m[e]` in a program that declares an `array`: declared arrays own the data memory".to_string();
                    errors.push(err(Code::RawMemoryMix, span, m));
                }
                let (a, idx_ty, d) = self.index_term(e, side, errors)?;
                typecheck_stmt::check_array_index(idx_ty, self.span(e), errors);
                return Ok((
                    Term::Mem(Box::new(a)),
                    ExprType::Known(ScalarType::Word),
                    None,
                    d + 1,
                    false,
                ));
            }
            Rule::ArrayRead => {
                let [el] = kids(n, Rule::ArrayElement)[..] else {
                    return Err(self.odd(n));
                };
                if let Some(expr) = self.named_byte_index(el, true)? {
                    let (word, ty) = self.fold_word(n, expr)?;
                    let recant_ast::ast::ExprKind::Lit(value) = word.kind else {
                        return Err(self.odd(n));
                    };
                    return Ok((Term::Lit(value), ty, None, 1, false));
                }
                let (a, i, elem_ty, enum_ty, d) = self.elem(el, side, errors)?;
                return Ok((
                    Term::Elem(a, Box::new(i)),
                    elem_ty.map_or(ExprType::Error, ExprType::Known),
                    enum_ty,
                    d + 1,
                    false,
                ));
            }
            _ => {}
        }
        let parts: Vec<&Cst> = (n.kids.iter())
            .filter(|k| op(k).is_some() || k.rule.terminal().is_none())
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return Err(self.odd(n));
        };
        match (op(first), rest) {
            (Some(Op::Not), [a]) => {
                let (a, ty, d, _) = self.term(a, side, errors)?;
                let out_ty = typecheck::check_not(ty, span, errors);
                return Ok((Term::Not(Box::new(a)), out_ty, None, d + 1, false));
            }
            // -a: 0 - a, as in a statement
            (Some(Op::Bin(BinOp::Sub)), [a]) => {
                let (a, ty, d, _) = self.term(a, side, errors)?;
                let out_ty = typecheck::check_negate(ty, span, errors);
                let at = At {
                    op: span,
                    whole: span,
                };
                let unwrapped = narrow(out_ty).is_some();
                return Ok((derived_ops::negate(a, at), out_ty, None, d + 1, unwrapped));
            }
            (Some(Op::Complement), [a]) => {
                let (a, ty, d, unwrapped) = self.term(a, side, errors)?;
                let out_ty = typecheck::check_complement(ty, span, errors);
                let t = Term::Bin(BinOp::Xor, Box::new(a), Box::new(Term::Lit(u32::MAX)));
                return Ok((t, out_ty, None, d + 1, unwrapped));
            }
            _ => {}
        }
        let (mut acc, mut acc_ty, mut acc_enum, mut depth, mut unwrapped) =
            self.term_operand(first, side, errors)?;
        let mut acc_span = self.span(first);
        for pair in rest.chunks(2) {
            let [o, rhs] = pair else {
                return Err(self.odd(n));
            };
            let op_span = acc_span.to(self.span(rhs));
            acc = match op(o) {
                Some(Op::Bin(b)) => {
                    let (r, r_ty, r_enum, d, r_unwrapped) = self.term_operand(rhs, side, errors)?;
                    crate::enum_operands::compare_types(
                        leaf(o).rule,
                        acc_enum.as_ref(),
                        r_enum.as_ref(),
                        op_span,
                    )?;
                    acc_enum = None;
                    let sides = (
                        Operand::new(acc, acc_ty, depth, unwrapped),
                        Operand::new(r, r_ty, d, r_unwrapped),
                    );
                    let (a, r) = operands(leaf(o).rule, Some(b), sides, op_span)?;
                    depth = a.depth.max(r.depth);
                    acc_ty = typecheck::check_bin(b, acc_ty, r_ty, op_span, errors);
                    unwrapped = contract_wrap::unwrapped(b, acc_ty, &a, &r);
                    let (acc, r) = (a.term, r.term);
                    match (b, r_ty) {
                        (BinOp::Shl | BinOp::Shr, ExprType::Literal(k)) => {
                            let op = if b == BinOp::Shl {
                                ShiftOp::Left
                            } else {
                                ShiftOp::Right
                            };
                            Term::Shift(op, Box::new(acc), k)
                        }
                        (BinOp::Sar, ExprType::Literal(k)) => {
                            depth = depth.saturating_add(2);
                            signed::shift_right(
                                acc,
                                k,
                                At {
                                    op: self.span(o),
                                    whole: op_span,
                                },
                            )
                        }
                        _ => Term::Bin(b, Box::new(acc), Box::new(r)),
                    }
                }
                // a derived form: its core operators, as in a statement
                Some(Op::Derived(d)) => {
                    let at = At {
                        op: self.span(o),
                        whole: op_span,
                    };
                    depth += d.depth() - 1;
                    match d {
                        Derived::Binary(b) => {
                            let (r, r_ty, r_enum, rd, r_unwrapped) =
                                self.term_operand(rhs, side, errors)?;
                            crate::enum_operands::compare_types(
                                leaf(o).rule,
                                acc_enum.as_ref(),
                                r_enum.as_ref(),
                                op_span,
                            )?;
                            acc_enum = None;
                            let sides = (
                                Operand::new(acc, acc_ty, depth, unwrapped),
                                Operand::new(r, r_ty, rd + d.depth() - 1, r_unwrapped),
                            );
                            let (a, r) = operands(leaf(o).rule, None, sides, op_span)?;
                            depth = a.depth.max(r.depth);
                            unwrapped = false;
                            acc_ty =
                                typecheck_cmp::check_derived_bin(b, acc_ty, r_ty, op_span, errors);
                            b.apply(a.term, r.term, at)
                        }
                    }
                }
                _ => return Err(self.odd(o)),
            };
            acc_span = op_span;
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(too_deep(self.span(o), false));
            }
        }
        Ok((acc, acc_ty, acc_enum, depth, unwrapped))
    }

    /// Whether a clause may read the name `base`; `false` (diagnosed) for
    /// a name out of the contract's scope.
    fn in_scope(&self, base: &Name, errors: &mut Vec<Diagnostic>) -> bool {
        let (known, global) = {
            let l = self.locals.borrow();
            let (s, x) = (&l.structs, base.text.as_str());
            let constant = s.consts.contains_key(x) || s.bad_consts.contains(x);
            let declared = l.arrays.contains_key(x)
                || s.scalar_vars.contains(x)
                || s.types.contains_key(x)
                || s.vars.contains(x)
                || s.bad_vars.contains(x);
            // a loop clause reads the `local` and `for` words in scope
            // (none is open at a procedure's contract)
            let local = l.open.iter().any(|o| o.source == x)
                || l.arm_bindings.iter().any(|(name, _, _)| name == x);
            let parameterized = !l.scalar_params.is_empty()
                || !l.array_params.is_empty()
                || l.struct_params.keys().any(|k| !k.starts_with('$'))
                || !l.bad_struct_params.is_empty();
            let param = l.is_param(x);
            (
                param || local || constant || declared,
                parameterized && declared && !param && !local,
            )
        };
        if !known {
            let m = format!(
                "`{}` is neither a parameter of the procedure nor a declared variable, struct or `const`: a contract reads only the procedure's interface",
                base.text
            );
            errors.push(err(Code::ContractScope, base.span, m));
            return false;
        }
        if global {
            // L2 checks a call's arguments against the words the callee's
            // body reads, not its contract: a call may pass this word (or a
            // struct holding it), and the template proof would not see it
            let m = format!(
                "`{}` is a declared word in the contract of a procedure with parameters: a call may pass it, or a struct that holds it, as an argument, so such a contract reads only its parameters and `const` words",
                base.text
            );
            errors.push(err(Code::ContractScope, base.span, m));
            return false;
        }
        true
    }

    /// A place in a clause: a parameter, declared word or `const`, or
    /// `None` (diagnosed) for any other name.
    fn word(&self, n: &Cst, errors: &mut Vec<Diagnostic>) -> Result<Word, Diagnostic> {
        let (path, enum_ty) = self.enum_tag_path(n)?;
        if !self.in_scope(&path[0], errors) {
            return Ok((None, enum_ty));
        }
        let (e, ty): (Expr, ExprType) = self.locals.borrow_mut().read_place(path);
        match e.kind {
            ExprKind::Lit(w) => Ok((Some((Term::Lit(w), ty)), enum_ty)),
            ExprKind::Var(x) => Ok((Some((Term::Var(x.text), ty)), enum_ty)),
            _ => Err(self.odd(n)),
        }
    }

    /// An array element `a[e]` or `s.data[e]` in a clause: the array key, its
    /// index, element type, and the index's depth (an array in the contract's
    /// scope, diagnosed if not).
    fn elem(&self, n: &Cst, side: Side, errors: &mut Vec<Diagnostic>) -> Result<Elem, Diagnostic> {
        let ([_], [e]) = (&kids(n, Rule::Place)[..], &kids(n, Rule::Expression)[..]) else {
            return Err(self.odd(n));
        };
        let (path, enum_ty) = self.enum_elem_path(n)?;
        let (key, elem_ty) = if self.in_scope(&path[0], errors) {
            let (name, et) = self.locals.borrow_mut().array_place(path);
            (name.text, et)
        } else {
            (crate::resolve_path::path_text(&path), None)
        };
        let (i, idx_ty, d) = self.index_term(e, side, errors)?;
        typecheck_stmt::check_array_index(idx_ty, self.span(e), errors);
        Ok((key, i, elem_ty, enum_ty, d))
    }

    /// `old(x)`, `old(a[e])`: only in an `ensures` clause or a loop clause
    /// (read as an `ensures` one), and not of a `const`.
    fn old(
        &self,
        n: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(Term, ExprType, Option<EnumType>), Diagnostic> {
        let span = self.span(n);
        if side == Side::Requires {
            let m = "`old` in a `requires` clause: the clause is read on the entry state already; `old` belongs in an `ensures` clause".to_string();
            errors.push(err(Code::MisplacedOld, span, m));
        }
        if n.kids.iter().any(|k| self.is_contract_const_place(k)) {
            let m = "`old` of a `const`: a `const` has no entry state".to_string();
            errors.push(err(Code::MisplacedOld, span, m));
            return Ok((Term::Lit(0), ExprType::Error, None));
        }
        if let [el] = kids(n, Rule::ArrayElement)[..] {
            let (a, i, elem_ty, enum_ty, _) = self.elem(el, side, errors)?;
            return Ok((
                Term::OldElem(a, Box::new(i)),
                elem_ty.map_or(ExprType::Error, ExprType::Known),
                enum_ty,
            ));
        }
        let [place] = kids(n, Rule::Place)[..] else {
            return Err(self.odd(n));
        };
        let (word, enum_ty) = self.word(place, errors)?;
        let (t, ty) = match word {
            Some((Term::Var(x), ty)) if side == Side::Ensures => (Term::Old(x), ty),
            Some((Term::Lit(w), _)) => {
                let m = "`old` of a `const`: a `const` has no entry state".to_string();
                errors.push(err(Code::MisplacedOld, span, m));
                (Term::Lit(w), ExprType::Error)
            }
            other => other.unwrap_or((Term::Lit(0), ExprType::Error)),
        };
        Ok((t, ty, enum_ty))
    }

    /// Diagnose `old(x)`, `m[e]` and `a[e]` read as a value in a procedure
    /// body.
    pub(crate) fn stray_contract_forms(&self, n: &Cst, errors: &mut Vec<Diagnostic>) {
        let (code, m) = match n.rule {
            // a loop's clauses are read as contract clauses (crate::loop_spec)
            Rule::LoopClause => return,
            Rule::OldValue => (
                Code::MisplacedOld,
                "`old` in a statement: only an `ensures` clause has an entry state to read",
            ),
            Rule::MemoryRead => (
                Code::MemoryRead,
                "`m[e]` is not a value in a statement: move the word with `x <=> m[e]` (or `x ^= m[e]`), use it, and move it back",
            ),
            Rule::ArrayRead
                if kids(n, Rule::ArrayElement).first().is_some_and(|el| {
                    crate::edition::is_modern(self.toks)
                        || self.is_byte_index(el)
                        || self.is_const_array_index(el)
                        || !kids(el, Rule::Identifier).is_empty()
                }) =>
            {
                return;
            }
            Rule::ArrayRead => (
                Code::MemoryRead,
                "`a[e]` is not a value in a statement: move the element with `x <=> a[e]` (or `x ^= a[e]`), use it, and move it back",
            ),
            _ => {
                n.kids
                    .iter()
                    .for_each(|k| self.stray_contract_forms(k, errors));
                return;
            }
        };
        errors.push(err(code, self.span(n), m.to_string()));
    }

    /// Record the contract of procedure `proc` with `clauses`, if any or
    /// if its body has a loop spec (`specs`); its template is built once
    /// the program expands ([`crate::contracts_template::build`]).
    pub(crate) fn record_contract(&self, proc: &Name, clauses: Vec<Clause>, specs: bool) {
        if clauses.is_empty() && !specs {
            return;
        }
        self.contracts.borrow_mut().list.push(Contract {
            proc: proc.clone(),
            clauses,
            template: Err(format!("`{}`: the program did not expand", proc.text)),
        });
    }
}
