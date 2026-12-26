use crate::arrays::Param;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::scoped::{Locals, Open};
use crate::structs::StructLayout;
use crate::type_alias::{Alias, AliasKind, read_type, token_node};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashMap;

pub(crate) fn collect_types(node: &Cst, tokens: &[Token], out: &mut Vec<String>) {
    if matches!(node.rule, LocalStatement | LetStatement)
        && let Some(ty) = kids(node, ModernNamedType).first()
        && let Some(id) = kids(ty, Identifier).first()
        && let Ok(name) = Reader::new(tokens).name(id)
    {
        out.push(name.text);
    }
    for child in &node.kids {
        collect_types(child, tokens, out);
    }
}

/// A `local` or `let` of named elements under `node`, which [`expand_type`] folds into one name.
pub(crate) fn contains_named_array(node: &Cst) -> bool {
    fn named(n: &Cst) -> bool {
        n.rule == ModernNamedType || n.kids.iter().any(named)
    }
    (matches!(node.rule, LocalStatement | LetStatement)
        && kids(node, ModernArrayType).into_iter().any(named))
        || node.kids.iter().any(contains_named_array)
}

pub(crate) fn expand_type(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    if !matches!(node.rule, LocalStatement | LetStatement) {
        return Ok(());
    }
    let span = Reader::new(tokens).span(node);
    let Some(at) = node.kids.iter().position(|k| {
        matches!(
            k.rule,
            ModernScalarType | ModernArrayType | ScalarType | ModernTupleType
        )
    }) else {
        if kids(node, Expression).is_empty() {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                "a zero local requires an array or record type",
            ));
        }
        return Ok(());
    };
    let alias = read_type(&node.kids[at], &Reader::new(tokens), &mut |name, span| {
        aliases.get(name).cloned().ok_or_else(|| {
            Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
        })
    })?;
    if matches!(alias.kind, AliasKind::Scalar(_)) {
        if kids(node, Expression).is_empty() {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                "scalar locals require = expression",
            ));
        }
        return Ok(());
    }
    if kids(node, Expression).iter().any(|expr| {
        Reader::new(tokens)
            .const_expr(expr)
            .is_ok_and(|value| matches!(value, crate::const_expr::ConstExpr::Lit(_)))
    }) {
        return Err(Diagnostic::new(
            Code::TypeMismatch,
            Reader::new(tokens).span(&node.kids[at]),
            "a scalar literal cannot initialize a composite local",
        ));
    }
    if alias.secret && kids(node, SecretQualifier).is_empty() {
        node.kids.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    if let AliasKind::Array(element, length) = alias.kind {
        let mut leaf = element.as_ref();
        while let AliasKind::Array(inner, _) = leaf {
            leaf = inner;
        }
        if let AliasKind::Named(name, is_enum) = leaf {
            let name = if *is_enum {
                crate::enums::type_key(name)
            } else {
                name.clone()
            };
            if matches!(element.as_ref(), AliasKind::Array(..)) {
                return Err(Diagnostic::new(
                    Code::ArrayKind,
                    span,
                    "nested record arrays are not supported by the runtime layout",
                ));
            }
            let size = length.insert(tokens, span);
            let text = format!("[{name};{}]", crate::const_word::text(&size, tokens));
            let id = token_node(tokens, Identifier, text, Kind::Identifier, span);
            node.kids[at] = Cst {
                rule: ModernNamedType,
                start: id.start,
                end: id.end,
                kids: vec![id],
            };
            return Ok(());
        }
        node.kids[at] = Cst {
            rule: ModernArrayType,
            start: node.start,
            end: node.end,
            kids: vec![
                crate::record_array_alias::array_type(tokens, &element, span),
                length.insert(tokens, span),
            ],
        };
        return Ok(());
    }
    if let AliasKind::Simd(rule, length) = alias.kind {
        let elem = crate::type_alias::scalar(tokens, rule, span);
        let size = length.insert(tokens, span);
        node.kids[at] = Cst {
            rule: ModernArrayType,
            start: elem.start,
            end: size.end,
            kids: vec![elem, size],
        };
        if !crate::ed2027_simd::is_simd_node(node) {
            node.kids
                .push(crate::ed2027_simd::simd_marker(node.start, node.end));
        }
        return Ok(());
    }
    let AliasKind::Named(name, is_enum) = alias.kind else {
        return Err(Reader::new(tokens).odd(node));
    };
    let name = if is_enum {
        crate::enums::type_key(&name)
    } else {
        name
    };
    let id = token_node(tokens, Identifier, name, Kind::Identifier, span);
    node.kids[at] = Cst {
        rule: ModernNamedType,
        start: id.start,
        end: id.end,
        kids: vec![id],
    };
    Ok(())
}

impl Locals {
    pub(crate) fn record_slot(&self, source: &str) -> Option<&str> {
        self.open
            .iter()
            .rev()
            .find(|o| o.source == source)
            .and_then(|o| o.record.as_deref())
    }

    pub(crate) fn record_path(&self, path: &mut [Name]) {
        if let Some(base) = path.first_mut()
            && let Some(slot) = self.record_slot(&base.text)
        {
            base.text = slot.to_owned();
        }
    }

    pub(crate) fn allocate_record(
        &mut self,
        stem: &str,
        ty: &str,
        span: Span,
        secret: bool,
    ) -> Result<(Name, Vec<Name>), Diagnostic> {
        let mut errors = Vec::new();
        crate::record_arrays::ensure(
            &mut self.structs,
            &Name {
                text: ty.into(),
                span,
            },
            &mut errors,
        );
        if let Some(error) = errors.into_iter().next() {
            return Err(error);
        }
        let canonical = self.structs.record_key(ty, false).into_owned();
        let ty = canonical.as_str();
        let Some(_) = self.structs.types.get(ty) else {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                span,
                format!("unknown record type `{ty}`"),
            ));
        };
        let leaves = self.structs.leaf_paths(ty);
        let root = loop {
            let root = self.fresh_temp(stem, span);
            self.slots.pop();
            if leaves
                .iter()
                .all(|rel| !self.taken.contains(&format!("{}.{rel}", root.text)))
            {
                break root;
            }
        };
        self.struct_params.insert(root.text.clone(), ty.to_owned());
        let mut slots = Vec::new();
        for rel in self.structs.leaf_scalars(ty) {
            let name = Name {
                text: format!("{}.{rel}", root.text),
                span,
            };
            self.taken.insert(name.text.clone());
            self.slots.push(name.clone());
            slots.push(name);
        }
        slots.extend(self.allocate_record_arrays(&root, ty));
        for rel in self.structs.secret_leaves(ty, secret) {
            let key = format!("{}.{rel}", root.text);
            self.secret.insert(key.clone());
            self.secret_params.insert(key);
        }
        Ok((root, slots))
    }
}

impl Reader<'_> {
    pub(crate) fn record_binding(&self, n: &Cst) -> Result<Vec<Name>, Diagnostic> {
        if !kids(n, ModernArrayType).is_empty() {
            return self.array_binding(n);
        }
        let name = self.name(kids(n, Identifier)[0])?;
        let ty = self.name(kids(kids(n, ModernNamedType)[0], Identifier)[0])?;
        self.record_local(name, &ty.text, self.secret(n))
    }

    pub(crate) fn record_local(
        &self,
        name: Name,
        ty: &str,
        secret: bool,
    ) -> Result<Vec<Name>, Diagnostic> {
        let mut locals = self.locals.borrow_mut();
        if let Some(kind) = locals.declared_shadow_kind(&name.text) {
            return Err(Diagnostic::new(
                Code::Shadow,
                name.span,
                format!("local `{}` has the name of a {kind}", name.text),
            ));
        }
        if locals.is_param(&name.text)
            || locals.arm_bindings.iter().any(|(n, _, _)| n == &name.text)
        {
            return Err(Diagnostic::new(
                Code::Shadow,
                name.span,
                "local record shadows a parameter or match binding",
            ));
        }
        if locals.open.iter().any(|o| o.source == name.text) {
            return Err(Diagnostic::new(
                Code::Shadow,
                name.span,
                format!(
                    "local `{}` has the name of a local of an enclosing scope",
                    name.text
                ),
            ));
        }
        let (slot, slots) = locals.allocate_record("$local_record", ty, name.span, secret)?;
        locals.open.push(Open {
            record: Some(slot.text.clone()),
            source: name.text,
            slot: slot.text,
            index: false,
            ty: crate::types::ScalarType::Word,
        });
        Ok(slots)
    }
}

pub(crate) fn specialize_fields(
    env: &mut HashMap<String, String>,
    borrowed: &mut Vec<String>,
    layout: &StructLayout,
    param: &Param,
    actual: &str,
    ty: &str,
) {
    let scalars = layout.leaf_scalars(ty);
    for rel in layout.leaf_paths(ty) {
        let mut path = rel.as_str();
        loop {
            let value = format!("{actual}.{path}");
            env.insert(format!("{}.{path}", param.name.text), value.clone());
            if param.borrow.shared() && path == rel && scalars.contains(&rel) {
                borrowed.push(value);
            }
            let Some((parent, _)) = path.rsplit_once('.') else {
                break;
            };
            path = parent;
        }
    }
}
