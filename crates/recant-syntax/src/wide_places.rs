use crate::arrays::{Param, ParamKind};
use crate::scoped::Locals;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

pub(crate) const CORE_LANES: [&str; 2] = ["__lo", "__hi"];
pub(crate) const PARAM_LANES: [&str; 2] = [".$lo", ".$hi"];

pub(crate) fn core_words(name: &Name) -> [Name; 2] {
    words_with(name, CORE_LANES)
}

fn words_with(name: &Name, suffixes: [&str; 2]) -> [Name; 2] {
    suffixes.map(|suffix| Name {
        text: format!("{}{suffix}", name.text),
        span: name.span,
    })
}

pub(crate) fn expand_params(params: Vec<Param>) -> Vec<Param> {
    let mut out = Vec::new();
    for param in params {
        if matches!(param.kind, ParamKind::Scalar(ty) if ty.is_wide()) {
            out.extend(words_with(&param.name, PARAM_LANES).map(|name| Param {
                name,
                kind: param.kind.clone(),
                borrow: param.borrow,
                secret: param.secret,
            }));
        } else {
            out.push(param);
        }
    }
    out
}

pub(crate) fn allocate_global(
    name: &Name,
    vars: &mut Vec<Name>,
    taken: &mut HashSet<String>,
    errors: &mut Vec<Diagnostic>,
) {
    for word in core_words(name) {
        if !taken.insert(word.text.clone()) {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!(
                    "64-bit variable {} needs the reserved store name {}",
                    name.text, word.text
                ),
            ));
        }
        vars.push(word);
    }
}

impl Locals {
    pub(crate) fn wide_words(&self, name: &Name) -> [Name; 2] {
        if let Some(pair) = self
            .arm_word_pairs
            .iter()
            .rev()
            .find(|pair| pair[0].text == name.text)
        {
            return pair.clone().map(|mut word| {
                word.span = name.span;
                word
            });
        }
        if self
            .scalar_params
            .get(&name.text)
            .is_some_and(|ty| ty.is_wide())
            || name
                .text
                .split_once('.')
                .is_some_and(|(base, _)| self.struct_params.contains_key(base))
        {
            words_with(name, PARAM_LANES)
        } else {
            core_words(name)
        }
    }

    pub(crate) fn callable_words(&self, name: &Name, ty: ScalarType) -> Vec<Name> {
        if ty.is_wide() {
            self.wide_words(name).into()
        } else {
            vec![name.clone()]
        }
    }
}
