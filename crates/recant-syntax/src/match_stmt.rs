use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

impl Reader<'_> {
    pub(crate) fn match_stmt(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let subject = if let Some(expr) = kids(n, Rule::Expression).first() {
            let mut node = *expr;
            while !matches!(node.rule, Rule::Place | Rule::ArrayElement) {
                let [child] = node.kids.as_slice() else {
                    return self.expression_match(n, expr);
                };
                node = child;
            }
            node
        } else {
            n
        };
        if subject.rule == Rule::ArrayElement {
            return self.indexed_match(n, subject);
        }
        if let Some(el) = kids(subject, Rule::ArrayElement).first() {
            return self.indexed_match(n, el);
        }
        let place = if subject.rule == Rule::Place {
            subject
        } else {
            let [place] = kids(subject, Rule::Place)[..] else {
                return Err(self.odd(n));
            };
            place
        };
        let span = self.span(n);
        let path = self.place(place)?;
        let subject = self.locals.borrow_mut().arg_place(path.clone());
        let ty = match subject.kind {
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) => ty,
            VarKind::Invalid => return Ok(vec![skip(span)]),
            VarKind::Global(_)
            | VarKind::GlobalField(_)
            | VarKind::Param(_)
            | VarKind::ParamField(_)
            | VarKind::Local { .. } => {
                return self.scalar_match(n, self.read_value(place, None)?);
            }
            _ => return Err(pattern(self.span(place), "match requires an enum variable")),
        };
        let mut path_with_tag = path.clone();
        path_with_tag.push(Name {
            text: "tag".into(),
            span: self.span(place),
        });
        let (variants, tag) = {
            let mut locals = self.locals.borrow_mut();
            let variants = locals
                .structs
                .types
                .get(&ty)
                .and_then(|d| d.variants.clone())
                .ok_or_else(|| pattern(self.span(place), "match requires an enum variable"))?;
            let source = crate::resolve_path::path_text(&path_with_tag);
            let (tag, _) = locals.write_place(path_with_tag);
            if locals.is_secret(&tag.text) {
                let shown = Name {
                    text: source,
                    span: tag.span,
                };
                locals.secret_control(&Some(shown), "the tag of this match");
            }
            (variants, tag)
        };

        self.match_place(n, path, ty, variants, tag)
    }

    pub(crate) fn match_place(
        &self,
        n: &Cst,
        mut path: Vec<Name>,
        ty: String,
        variants: Vec<crate::enums::Variant>,
        tag: Name,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(n);
        let if_let = n.rule == Rule::ModernIfLet;
        let mut covered = HashSet::new();
        let mut arms = Vec::new();
        let mut otherwise = None;
        let arm_nodes = if if_let {
            vec![n]
        } else {
            kids(n, Rule::MatchArm)
        };
        for arm in arm_nodes {
            let ([pat], [body, ..]) = (
                &kids(arm, Rule::MatchPattern)[..],
                &kids(arm, Rule::Statements)[..],
            ) else {
                return Err(self.odd(arm));
            };
            if otherwise.is_some() {
                return Err(pattern(
                    self.span(pat),
                    "an arm after a wildcard is unreachable",
                ));
            }
            let pat_span = self.span(pat);
            let alternatives = kids(pat, Rule::ModernPatternAlternative);
            let alternatives = if alternatives.is_empty() {
                vec![*pat]
            } else {
                alternatives
            };
            let guarded = crate::match_arm_guard::has_guard(arm);
            let mut tags = Vec::new();
            let mut bindings = Vec::new();
            let mut any = false;
            for alternative in &alternatives {
                let Some(discriminant) = kids(alternative, Rule::VariantTag).first().copied()
                else {
                    let atom = kids(alternative, Rule::ScalarPatternAtom)
                        .first()
                        .copied()
                        .unwrap_or(alternative);
                    let [wildcard] = kids(atom, Rule::Identifier)[..] else {
                        return Err(pattern(pat_span, "scalar patterns cannot match an enum"));
                    };
                    if self.name(wildcard)?.text != "_" || if_let || alternatives.len() > 1 {
                        return Err(pattern(
                            pat_span,
                            "expected a variant; wildcard cannot be used in if let or an OR-pattern",
                        ));
                    }
                    any = true;
                    continue;
                };
                let (arm_ty, variant) = self.variant_tag(discriminant)?;
                if self.locals.borrow().structs.consts.contains_key(&format!(
                    "{}::{}",
                    arm_ty.text.trim_start_matches("enum "),
                    variant.text
                )) {
                    return Err(pattern(pat_span, "scalar constants cannot match an enum"));
                }
                let tag = variants
                    .iter()
                    .position(|v| v.name == variant.text)
                    .filter(|_| arm_ty.text == ty)
                    .ok_or_else(|| crate::enums::unknown_variant(&arm_ty, &variant))?;
                if covered.contains(&tag) {
                    return Err(pattern(
                        pat_span,
                        format!("variant {} is matched twice", variant.text),
                    ));
                }
                if !guarded {
                    covered.insert(tag);
                }
                let bound = self.pattern_bindings(alternative, &variants[tag].fields)?;
                if alternatives.len() > 1 && !bound.is_empty() {
                    return Err(pattern(
                        pat_span,
                        "OR-patterns cannot bind payload variables",
                    ));
                }
                bindings.extend(bound);
                tags.push(tag as u32);
            }
            let (before, before_pairs) = {
                let locals = self.locals.borrow();
                (locals.arm_bindings.len(), locals.arm_word_pairs.len())
            };
            let arm_body = (|| {
                for (binding, field) in bindings {
                    path.push(Name {
                        text: format!("p{}", field.offset),
                        span: binding.span,
                    });
                    let bound = crate::match_patterns::bind(
                        &mut self.locals.borrow_mut(),
                        binding,
                        field,
                        &path,
                    );
                    path.pop();
                    bound?;
                }
                Ok((self.arm_guard(arm)?, self.stmts(body)?))
            })();
            {
                let mut locals = self.locals.borrow_mut();
                locals.arm_bindings.truncate(before);
                locals.arm_word_pairs.truncate(before_pairs);
            }
            let (guard, arm_body) = arm_body?;
            if any && guard.is_none() {
                otherwise = Some(arm_body);
            } else {
                arms.push(((!any).then_some(tags), guard, arm_body, pat_span));
            }
        }

        if if_let {
            otherwise = Some(match kids(n, Rule::Statements).get(1) {
                Some(body) => self.stmts(body)?,
                None => vec![skip(span)],
            });
        }
        let wildcard = otherwise.is_some();
        if !wildcard && covered.len() != variants.len() {
            let missing = variants
                .iter()
                .enumerate()
                .filter(|(i, _)| !covered.contains(i))
                .map(|(_, v)| v.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(pattern(
                span,
                format!("match is missing variants {missing}"),
            ));
        }
        let mut out = otherwise.unwrap_or_else(|| vec![skip(span)]);
        if arms.is_empty() {
            let c = crate::wide64::bin(
                BinOp::Eq,
                crate::wide64::var(&tag),
                crate::wide64::var(&tag),
                span,
            );
            out = vec![branch(c, out, vec![skip(span)], span)];
        } else {
            for (discriminants, guard, body, pat_span) in arms.into_iter().rev() {
                let matched = discriminants.and_then(|tags| {
                    tags.into_iter()
                        .map(|v| compare(BinOp::Eq, &tag, v))
                        .reduce(|a, b| crate::wide64::bin(BinOp::Or, a, b, pat_span))
                });
                out = self.guarded_arm(matched, guard, body, out, pat_span)?;
            }
        }
        if !wildcard || if_let {
            let in_range = compare(BinOp::Lt, &tag, variants.len() as u32);
            out.insert(0, desugar::assert(in_range.clone(), span));
            out.push(desugar::assert(in_range, span));
        }
        Ok(if if_let {
            crate::match_indexed::guard_tag(out, tag, span)
        } else {
            out
        })
    }
}

pub(crate) fn pattern(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::MatchPattern, span, message)
}

fn compare(op: BinOp, tag: &Name, value: u32) -> Expr {
    let span = tag.span;
    let tag = Expr {
        kind: ExprKind::Var(tag.clone()),
        span,
    };
    let rhs = Expr {
        kind: ExprKind::Lit(value),
        span,
    };
    Expr {
        kind: ExprKind::Bin(op, Box::new(tag), Box::new(rhs)),
        span,
    }
}

fn skip(span: Span) -> RawStmt {
    RawStmt::Core(Stmt {
        kind: StmtKind::Skip,
        span,
    })
}

fn branch(c: Expr, t: Vec<RawStmt>, f: Vec<RawStmt>, span: Span) -> RawStmt {
    RawStmt::If {
        for_bounds: false,
        c,
        t,
        f,
        d: None,
        fi_span: span,
        span,
    }
}
