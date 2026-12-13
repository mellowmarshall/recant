use crate::engine::Cst;
use crate::enums::{Field, VariantFields};
use crate::grammar::Rule;
use crate::params::{Arg, VarKind};
use crate::read::{Reader, kids};
use crate::resolve_path::PathTarget;
use crate::scoped::Locals;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

use crate::match_stmt::pattern;

impl Reader<'_> {
    pub(crate) fn pattern_bindings(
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
                let mut bindings = Vec::new();
                for (name, field) in names.into_iter().zip(fields) {
                    let name = self.name(name)?;
                    if name.text != "_" || !crate::edition::is_modern(self.toks) {
                        bindings.push((name, field.clone()));
                    }
                }
                Ok(bindings)
            }
            (VariantFields::Record(fields), [], [record]) => {
                let names = kids(record, Rule::Identifier);
                let mut seen = HashSet::new();
                if names.len() != fields.len() && kids(record, Rule::ExclusiveRange).is_empty() {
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

pub(crate) fn bind(
    locals: &mut Locals,
    binding: Name,
    field: Field,
    path: &[Name],
) -> Result<(), Diagnostic> {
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
        range: None,
        dims: Vec::new(),
        borrow: crate::borrow::Borrow::Bare,
        name,
        source: source.clone(),
        kind,
        secret,
    };
    locals.arm_bindings.push((source, arg, field.ty));
    Ok(())
}
