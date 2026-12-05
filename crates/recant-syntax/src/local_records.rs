use crate::arrays::Param;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::scoped::{self, Locals, Open};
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

pub(crate) fn expand_type(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    if !matches!(node.rule, LocalStatement | LetStatement) || !kids(node, Expression).is_empty() {
        return Ok(());
    }
    let span = Reader::new(tokens).span(node);
    let at = node
        .kids
        .iter()
        .position(|k| k.rule == ModernScalarType)
        .ok_or_else(|| {
            Diagnostic::new(
                Code::StructKind,
                span,
                "a zero local requires a record type; scalar locals require = expression",
            )
        })?;
    let alias = read_type(&node.kids[at], &Reader::new(tokens), &mut |name, span| {
        aliases.get(name).cloned().ok_or_else(|| {
            Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
        })
    })?;
    let AliasKind::Named(name, is_enum) = alias.kind else {
        return Err(Diagnostic::new(
            Code::StructKind,
            span,
            "a zero local requires a struct or enum type; scalar locals require = expression",
        ));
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
    if alias.secret && kids(node, SecretQualifier).is_empty() {
        node.kids.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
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
        let Some(def) = self.structs.types.get(ty) else {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                span,
                format!("unknown record type `{ty}`"),
            ));
        };
        if def.has_arrays {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                "local records cannot contain fixed-length array fields",
            ));
        }
        let leaves = self.structs.leaf_scalars(ty);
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
        let name = self.name(kids(n, Identifier)[0])?;
        let ty = self.name(kids(kids(n, ModernNamedType)[0], Identifier)[0])?;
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
        let (slot, slots) =
            locals.allocate_record("$local_record", &ty.text, name.span, self.secret(n))?;
        locals.open.push(Open {
            record: Some(slot.text.clone()),
            source: name.text,
            slot: slot.text,
            index: false,
            ty: crate::types::ScalarType::Word,
        });
        Ok(slots)
    }

    pub(crate) fn local_record(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(n);
        let slots = self.record_binding(n)?;
        let names = kids(n, Identifier);
        self.locals
            .borrow_mut()
            .delocal(&self.name(names[0])?, &self.name(names[1])?);
        let body = self.stmts(kids(n, Statements)[0]);
        self.locals.borrow_mut().close();
        let mut out: Vec<_> = slots.iter().map(|s| scoped::zero(s, span)).collect();
        out.extend(body?);
        out.extend(slots.iter().map(|s| scoped::zero(s, span)));
        Ok(out)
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
    for rel in layout.leaf_scalars(ty) {
        let mut path = rel.as_str();
        loop {
            let value = format!("{actual}.{path}");
            env.insert(format!("{}.{path}", param.name.text), value.clone());
            if param.borrow.shared() && path == rel {
                borrowed.push(value);
            }
            let Some((parent, _)) = path.rsplit_once('.') else {
                break;
            };
            path = parent;
        }
    }
}
