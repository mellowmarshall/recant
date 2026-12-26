use crate::const_generic_types::{Expansion, Failure, Template};
use crate::const_generics_check::{parameters, replace, substitute};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::imports_load::LoadedModule;
use crate::lexer::Token;
use crate::read::kids;
use crate::read_decl::header_kids;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashMap;

pub(crate) fn lower_modules(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    modules: &mut [LoadedModule],
) -> Result<(), Vec<Diagnostic>> {
    crate::impl_methods::definitions(tree, tokens).map_err(|d| vec![d])?;
    for m in modules {
        crate::impl_methods::definitions(&mut m.cst, &mut m.tokens).map_err(|d| {
            vec![crate::imports_span::anchor(
                d,
                &m.display,
                &m.src,
                m.root_span,
            )]
        })?;
    }
    Ok(())
}

impl Expansion {
    pub fn collect_impls(&mut self) -> Result<(), Failure> {
        for unit in 0..self.units.len() {
            let mut names: HashMap<(String, String), Vec<Option<Vec<u32>>>> = HashMap::new();
            let nodes = std::mem::take(&mut self.units[unit].tree.kids);
            for node in nodes {
                if node.rule != ImplBlock {
                    self.units[unit].tree.kids.push(node);
                    continue;
                }
                let Some(id) = kids(&node, Identifier).first().copied() else {
                    return Err(self.error(
                        unit,
                        &node,
                        Code::UnknownStruct,
                        "impl requires a struct or enum name",
                    ));
                };
                let name = self.name(unit, id)?;
                let params = parameters(&node, &self.units[unit].tokens).map_err(|d| (unit, d))?;
                self.validate_params(unit, &node, &params)?;
                let (generic, target) = if let Some(ty) = self.types.get(&name) {
                    if ty.unit != unit {
                        return Err(self.error(
                            unit,
                            &node,
                            Code::UnknownStruct,
                            "impl requires a type defined in this module",
                        ));
                    }
                    let args = kids(&node, TypeConstArguments)
                        .first()
                        .map(|a| kids(a, ConstWord))
                        .unwrap_or_default();
                    if args.len() != ty.params.len()
                        || (!params.is_empty() && params.len() != args.len())
                    {
                        return Err(self.error(
                            unit,
                            &node,
                            Code::InvalidConst,
                            "impl const parameter arity does not match its type",
                        ));
                    }
                    let target = if !params.is_empty() {
                        for (p, a) in params.iter().zip(args) {
                            let leaf = crate::read::leaf(a);
                            if leaf.rule != Identifier || self.name(unit, leaf)? != p.text {
                                return Err(self.error(
                                    unit,
                                    a,
                                    Code::InvalidConst,
                                    "parameterized impl must bind each type argument in order",
                                ));
                            }
                        }
                        None
                    } else {
                        Some(
                            args.into_iter()
                                .map(|w| self.word(unit, w))
                                .collect::<Result<Vec<_>, _>>()?,
                        )
                    };
                    (true, target)
                } else if !params.is_empty() || !kids(&node, TypeConstArguments).is_empty() {
                    return Err(self.error(
                        unit,
                        &node,
                        Code::UnknownStruct,
                        "generic impl requires a generic type defined in this module",
                    ));
                } else {
                    (false, None)
                };
                for proc in node
                    .kids
                    .iter()
                    .filter(|n| matches!(n.rule, Procedure | ConstDeclaration | ConstFunction))
                {
                    let method = self.name(unit, kids(proc, Identifier)[0])?;
                    if let Some(ty) = self.types.get(&name)
                        && kids(&ty.tree, EnumVariant).iter().any(|v| {
                            self.name(unit, kids(v, Identifier)[0])
                                .is_ok_and(|n| n == method)
                        })
                    {
                        return Err(self.error(
                            unit,
                            proc,
                            Code::Duplicate,
                            "associated item collides with an enum variant",
                        ));
                    }
                    let seen = names.entry((name.clone(), method.clone())).or_default();
                    if seen.iter().any(|prev| match (prev, &target) {
                        (None, _) | (_, None) => true,
                        (Some(a), Some(b)) => a == b,
                    }) {
                        let kind = if proc.rule == ConstDeclaration {
                            "associated item"
                        } else {
                            "method"
                        };
                        return Err(self.error(
                            unit,
                            proc,
                            Code::Duplicate,
                            format!("{kind} `{name}::{method}` is declared twice"),
                        ));
                    }
                    seen.push(target.clone());
                    let method_params =
                        parameters(proc, &self.units[unit].tokens).map_err(|d| (unit, d))?;
                    if method_params
                        .iter()
                        .any(|m| params.iter().any(|p| p.text == m.text))
                    {
                        return Err(self.error(
                            unit,
                            proc,
                            Code::Duplicate,
                            "method const parameter conflicts with impl parameter",
                        ));
                    }
                }
                if generic {
                    self.impls.entry(name).or_default().push(Template {
                        unit,
                        tree: node,
                        params,
                    });
                } else {
                    self.units[unit].tree.kids.push(node);
                }
            }
        }
        crate::assoc_const_check::templates(self)?;
        crate::const_impl_templates::check(self)
    }

    pub fn instantiate_impls(
        &mut self,
        name: &str,
        concrete: &str,
        values: &[u32],
    ) -> Result<(), Failure> {
        for template in self.impls.get(name).cloned().unwrap_or_default() {
            let unit = template.unit;
            if template.params.is_empty() {
                let args = kids(&template.tree, TypeConstArguments)[0];
                let found = kids(args, ConstWord)
                    .into_iter()
                    .map(|w| self.word(unit, w))
                    .collect::<Result<Vec<_>, _>>()?;
                if found != values {
                    continue;
                }
            }
            let bound: HashMap<_, _> = template
                .params
                .iter()
                .zip(values)
                .map(|(p, v)| (p.text.clone(), *v))
                .collect();
            let mut block = template.tree;
            block
                .kids
                .retain(|n| !matches!(n.rule, ConstParameters | TypeConstArguments));
            substitute(&mut block, &mut self.units[unit].tokens, &bound);
            owner_references(&mut block, &mut self.units[unit].tokens, name, concrete);
            replace(
                block
                    .kids
                    .iter_mut()
                    .find(|n| n.rule == Identifier)
                    .unwrap(),
                &mut self.units[unit].tokens,
                concrete.to_owned(),
                None,
            );
            self.rewrite_types(unit, &mut block)?;
            let header = Cst {
                rule: ModuleHeader,
                start: block.start,
                end: block.end,
                kids: header_kids(&self.units[unit].tree, Declaration)
                    .into_iter()
                    .cloned()
                    .collect(),
            };
            let mut tree = Cst {
                rule: Program,
                start: block.start,
                end: block.end,
                kids: vec![header, block],
            };
            crate::impl_methods::definitions(&mut tree, &mut self.units[unit].tokens)
                .map_err(|d| (unit, d))?;
            for declaration in header_kids(&tree, Declaration) {
                let d = &declaration.kids[0];
                if matches!(d.rule, ConstDeclaration | ConstFunction)
                    && self
                        .name(unit, kids(d, Identifier)[0])?
                        .starts_with(&format!("{concrete}::"))
                    && !header_kids(&self.units[unit].tree, Declaration)
                        .iter()
                        .any(|old| {
                            old.kids[0].rule == d.rule
                                && self.name(unit, kids(&old.kids[0], Identifier)[0]).ok()
                                    == self.name(unit, kids(d, Identifier)[0]).ok()
                        })
                {
                    self.add_decl(unit, declaration.clone());
                }
            }
            for proc in tree.kids.into_iter().filter(|n| n.rule == Procedure) {
                if !kids(&proc, ConstParameters).is_empty() {
                    self.register_proc(unit, proc)?;
                } else {
                    self.units[unit].tree.kids.push(proc);
                }
            }
        }
        Ok(())
    }

    pub fn lower_impls(&mut self) -> Result<(), Failure> {
        for unit in 0..self.units.len() {
            let had_impl_consts = kids(&self.units[unit].tree, ImplBlock)
                .into_iter()
                .any(|n| !kids(n, ConstDeclaration).is_empty());
            let u = &mut self.units[unit];
            crate::impl_methods::definitions(&mut u.tree, &mut u.tokens).map_err(|d| (unit, d))?;
            if had_impl_consts {
                self.rebuild_header_indices(unit);
                self.refresh_constants(unit);
                self.retry_unresolved(unit);
            }
        }
        Ok(())
    }
}

fn owner_references(node: &mut Cst, tokens: &mut Vec<Token>, owner: &str, concrete: &str) {
    if node.rule == VariantTag
        && let Some(id) = node.kids.iter_mut().find(|n| n.rule == Identifier)
        && crate::read::Reader::new(tokens)
            .name(id)
            .is_ok_and(|n| n.text == owner)
    {
        replace(id, tokens, concrete.to_owned(), None);
    }
    for child in &mut node.kids {
        owner_references(child, tokens, owner, concrete);
    }
}
