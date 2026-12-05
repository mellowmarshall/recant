use crate::engine::Cst;
use crate::enums::{Field, VariantFields};
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::resolve_path::PathTarget;
use crate::scoped::{self, Locals};
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

impl Reader<'_> {
    pub(crate) fn match_stmt(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let [place] = kids(n, Rule::Place)[..] else {
            return Err(self.odd(n));
        };
        let span = self.span(n);
        let mut path = self.place(place)?;
        let subject = self.locals.borrow_mut().arg_place(path.clone());
        let ty = match subject.kind {
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) => ty,
            VarKind::Invalid => return Ok(vec![skip(span)]),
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
            let (tag, _) = locals.write_place(path_with_tag);
            if locals.is_secret(&tag.text) {
                locals.secret_control(&Some(tag.clone()), "the tag of this match");
            }
            (variants, tag)
        };

        let mut covered = HashSet::new();
        let mut arms = Vec::new();
        let mut otherwise = None;
        for arm in kids(n, Rule::MatchArm) {
            let ([pat], [body]) = (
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
            let Some(discriminant) = kids(pat, Rule::VariantTag).first().copied() else {
                let [wildcard] = kids(pat, Rule::Identifier)[..] else {
                    return Err(self.odd(pat));
                };
                if self.name(wildcard)?.text != "_" {
                    return Err(pattern(pat_span, "expected an enum variant or _"));
                }
                otherwise = Some(self.stmts(body)?);
                continue;
            };
            let (arm_ty, variant) = self.variant_tag(discriminant)?;
            let tag = variants
                .iter()
                .position(|v| v.name == variant.text)
                .filter(|_| arm_ty.text == ty)
                .ok_or_else(|| crate::enums::unknown_variant(&arm_ty, &variant))?;
            if !covered.insert(tag) {
                return Err(pattern(
                    pat_span,
                    format!("variant {} is matched twice", variant.text),
                ));
            }
            let bindings = self.pattern_bindings(pat, &variants[tag].fields)?;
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
                    let bound = bind(&mut self.locals.borrow_mut(), binding, field, &path);
                    path.pop();
                    bound?;
                }
                self.stmts(body)
            })();
            {
                let mut locals = self.locals.borrow_mut();
                locals.arm_bindings.truncate(before);
                locals.arm_word_pairs.truncate(before_pairs);
            }
            arms.push((tag as u32, arm_body?, pat_span));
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
            for (discriminant, body, pat_span) in arms.into_iter().rev() {
                out = vec![branch(
                    compare(BinOp::Eq, &tag, discriminant),
                    body,
                    out,
                    pat_span,
                )];
            }
        }
        if !wildcard {
            let in_range = compare(BinOp::Lt, &tag, variants.len() as u32);
            out.insert(0, scoped::assert(in_range.clone(), span));
            out.push(scoped::assert(in_range, span));
        }
        Ok(out)
    }

    fn pattern_bindings(
        &self,
        n: &Cst,
        fields: &VariantFields,
    ) -> Result<Vec<(Name, Field)>, Diagnostic> {
        let mismatch = || {
            pattern(
                self.span(n),
                "pattern must bind exactly the declared variant fields",
            )
        };
        let tuple = kids(n, Rule::TuplePattern);
        let record = kids(n, Rule::RecordPattern);
        match (fields, tuple.as_slice(), record.as_slice()) {
            (VariantFields::Unit, [], []) => Ok(Vec::new()),
            (VariantFields::Tuple(fields), [tuple], []) => {
                let names = kids(tuple, Rule::Identifier);
                if names.len() != fields.len() {
                    return Err(mismatch());
                }
                names
                    .into_iter()
                    .zip(fields)
                    .map(|(name, field)| Ok((self.name(name)?, field.clone())))
                    .collect()
            }
            (VariantFields::Record(fields), [], [record]) => {
                let names = kids(record, Rule::Identifier);
                let mut seen = HashSet::new();
                if names.len() != fields.len() {
                    return Err(mismatch());
                }
                names
                    .into_iter()
                    .map(|n| {
                        let name = self.name(n)?;
                        if !seen.insert(name.text.clone()) {
                            return Err(pattern(name.span, "a field is bound twice"));
                        }
                        let field = fields
                            .iter()
                            .find(|(field, _)| field == &name.text)
                            .ok_or_else(|| {
                                pattern(name.span, format!("unknown variant field {}", name.text))
                            })?;
                        Ok((name, field.1.clone()))
                    })
                    .collect()
            }
            _ => Err(mismatch()),
        }
    }
}

fn bind(locals: &mut Locals, binding: Name, field: Field, path: &[Name]) -> Result<(), Diagnostic> {
    let source = binding.text.clone();
    if locals.declared_shadow_kind(&source).is_some()
        || locals.is_param(&source)
        || locals.open.iter().any(|local| local.source == source)
        || locals
            .arm_bindings
            .iter()
            .any(|(name, _, _)| *name == source)
    {
        return Err(Diagnostic::new(
            Code::Shadow,
            binding.span,
            format!("match binding {source} must be fresh"),
        ));
    }
    if let Some(ty) = &field.record {
        return crate::enum_records::bind(locals, binding, &field, path, ty);
    }
    let PathTarget::Scalar { name, kind, .. } = locals.resolve_field_path(path, true) else {
        return Err(pattern(binding.span, "cannot resolve the variant payload"));
    };
    let kind = match kind {
        VarKind::ParamField(_) => VarKind::ParamField(field.ty),
        _ => VarKind::GlobalField(field.ty),
    };
    if field.ty.is_wide() {
        let mut high_path = path.to_vec();
        let Some(high) = high_path.last_mut() else {
            return Err(pattern(binding.span, "missing payload field"));
        };
        high.text = format!("p{}", field.offset + 1);
        let PathTarget::Scalar { name: high, .. } = locals.resolve_field_path(&high_path, true)
        else {
            return Err(pattern(
                binding.span,
                "cannot resolve the high payload word",
            ));
        };
        locals.arm_word_pairs.push([name.clone(), high]);
    }
    let secret =
        if locals.is_secret(&name.text) || field.ty.is_wide() && locals.is_wide_secret(&name) {
            vec![String::new()]
        } else {
            Vec::new()
        };
    let arg = Arg {
        indexed: None,
        borrow: crate::borrow::Borrow::Bare,
        name,
        source: source.clone(),
        kind,
        secret,
    };
    locals.arm_bindings.push((source, arg, field.ty));
    Ok(())
}

fn pattern(span: Span, message: impl Into<String>) -> Diagnostic {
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
