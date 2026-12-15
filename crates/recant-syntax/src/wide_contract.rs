use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Kind;
use crate::read::Reader;
use crate::read_expr::Value;
use crate::structs::FieldKind;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, ShiftOp};
use recant_ast::contracts::{Side, Term};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Atoms {
    expressions: HashMap<(Rule, usize, usize), Value>,
    terms: Vec<Term>,
}

impl Atoms {
    fn push(&mut self, term: Term, span: Span) -> Expr {
        if let Term::Lit(word) = term {
            return crate::wide64::lit(word, span);
        }
        let text = self.terms.len().to_string();
        self.terms.push(term);
        crate::wide64::var(&Name { text, span })
    }

    fn resolve(&self, expr: Expr) -> Option<Term> {
        Some(match expr.kind {
            ExprKind::Lit(word) => Term::Lit(word),
            ExprKind::Var(name) => self.terms.get(name.text.parse::<usize>().ok()?)?.clone(),
            ExprKind::Not(a) => Term::Not(Box::new(self.resolve(*a)?)),
            ExprKind::Shift(op, a, k) => Term::Shift(op, Box::new(self.resolve(*a)?), k),
            ExprKind::Bin(op, a, b) => {
                Term::Bin(op, Box::new(self.resolve(*a)?), Box::new(self.resolve(*b)?))
            }
            ExprKind::Wide(..) => return None,
        })
    }
}

impl Reader<'_> {
    pub(crate) fn has_wide_contract_terms(&self, n: &Cst) -> bool {
        if self.has_wide_contract_consts(n) {
            return true;
        }
        let l = self.locals.borrow();
        let tokens = &self.toks[n.start..n.end];
        if tokens.iter().any(|tok| {
            matches!(tok.kind, Kind::WideNumber(_))
                || matches!(l.structs.consts.get(&tok.text), Some(ConstValue::Wide(_)))
                || l.structs
                    .scalar_types
                    .get(&tok.text)
                    .is_some_and(|ty| ty.is_wide())
                || l.scalar_params
                    .get(&tok.text)
                    .is_some_and(|ty| ty.is_wide())
                || l.array_params
                    .get(&tok.text)
                    .is_some_and(|(_, ty)| ty.is_wide())
                || l.arrays.get(&tok.text).is_some_and(|(_, ty)| ty.is_wide())
                || l.open
                    .iter()
                    .any(|scope| scope.source == tok.text && scope.ty.is_wide())
                || l.arm_bindings
                    .iter()
                    .any(|(name, _, ty)| *name == tok.text && ty.is_wide())
        }) {
            return true;
        }
        if !tokens.iter().any(|token| token.text == ".") {
            return false;
        }
        let names: HashSet<_> = tokens.iter().map(|tok| tok.text.as_str()).collect();
        l.structs.types.values().any(|def| {
            def.fields.iter().any(|field| {
                names.contains(field.name.as_str())
                    && match field.kind {
                        FieldKind::Scalar(ty) | FieldKind::Array { elem_ty: ty, .. } => {
                            ty.is_wide()
                        }
                        _ => false,
                    }
            })
        })
    }

    pub(crate) fn wide_contract_term(
        &self,
        n: &Cst,
        side: Side,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(Term, ExprType, usize), Diagnostic> {
        let mut atoms = Atoms::default();
        self.collect_contract_atoms(n, side, &mut atoms, errors)?;
        let lookup = |node: &Cst| {
            atoms
                .expressions
                .get(&(node.rule, node.start, node.end))
                .cloned()
        };
        let value = self.forbid_reads(self.span(n), "wide contract expressions", || {
            self.read_value_atoms(n, None, &lookup)
        })?;
        if value.hi.is_some() {
            return Err(crate::wide_expr::mismatch(
                self.span(n),
                "a contract condition or decrease measure requires a single word",
            ));
        }
        let term = atoms.resolve(value.lo).ok_or_else(|| self.odd(n))?;
        Ok((term, value.ty, value.depth))
    }

    fn collect_contract_atoms(
        &self,
        n: &Cst,
        side: Side,
        atoms: &mut Atoms,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(), Diagnostic> {
        if let Some(mut value) = self.contract_const(n)? {
            value.depth = 1;
            atoms.expressions.insert((n.rule, n.start, n.end), value);
            return Ok(());
        }
        match n.rule {
            Rule::Place => {
                if let [name] = self.place(n)?.as_slice()
                    && matches!(
                        self.locals.borrow().structs.consts.get(&name.text),
                        Some(ConstValue::Wide(_))
                    )
                {
                    return Ok(());
                }
            }
            Rule::OldValue | Rule::ArrayRead | Rule::MemoryRead => {}
            _ => {
                for child in &n.kids {
                    self.collect_contract_atoms(child, side, atoms, errors)?;
                }
                return Ok(());
            }
        }
        let (term, ty, enum_type, depth, _) = self.term_operand(n, side, errors)?;
        let span = self.span(n);
        let mut value = if let ExprType::Known(ty) = ty
            && ty.is_wide()
        {
            let words = self.wide_contract_atoms(term, ty, span)?;
            let pair = words.map(|term| atoms.push(term, span));
            Value::wide(pair, ty, None, false)
        } else {
            Value::word(atoms.push(term, span), ty, None)
        };
        value.depth = depth;
        value.enum_type = enum_type;
        atoms.expressions.insert((n.rule, n.start, n.end), value);
        Ok(())
    }

    fn wide_contract_atoms(
        &self,
        term: Term,
        ty: ScalarType,
        span: Span,
    ) -> Result<[Term; 2], Diagnostic> {
        let words = |name| self.locals.borrow().wide_words(&Name { text: name, span });
        Ok(match term {
            Term::Var(name) => words(name).map(|word| Term::Var(word.text)),
            Term::Old(name) => words(name).map(|word| Term::Old(word.text)),
            Term::Elem(array, at) => {
                [0, 1].map(|lane| Term::Elem(array.clone(), Box::new(wide_index(&at, lane))))
            }
            Term::OldElem(array, at) => {
                [0, 1].map(|lane| Term::OldElem(array.clone(), Box::new(wide_index(&at, lane))))
            }
            _ => {
                return Err(crate::wide_expr::mismatch(
                    span,
                    format!("invalid {} contract operand", ty.name()),
                ));
            }
        })
    }
}

fn wide_index(at: &Term, lane: u32) -> Term {
    let bin = |op, a, b| Term::Bin(op, Box::new(a), Box::new(b));
    let doubled = Term::Shift(ShiftOp::Left, Box::new(at.clone()), 1);
    let addr = bin(BinOp::Or, doubled, Term::Lit(lane));
    let high = Term::Shift(ShiftOp::Right, Box::new(at.clone()), 31);
    bin(BinOp::Or, addr, bin(BinOp::Sub, Term::Lit(0), high))
}
