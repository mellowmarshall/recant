use crate::const_generic_types::{Expansion, Failure, Template};
use crate::const_generics_check::{parameters, replace, substitute};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::{kids, leaf};
use crate::scoped_map::ScopedMap;
use recant_ast::diag::Code;
use std::collections::HashMap;

pub(crate) type Scope = ScopedMap<String>;

fn has_header(tree: &Cst) -> bool {
    tree.rule == ModuleHeader || tree.kids.iter().any(|n| n.rule == ModuleHeader)
}

impl Expansion {
    pub fn expand_procedures(&mut self) -> Result<(), Failure> {
        let mut seen = std::collections::HashSet::new();
        loop {
            let mut progress = false;
            for unit in 0..self.units.len() {
                let mut scope = None;
                let mut index = 0;
                let mut limit = self.units[unit].tree.kids.len();
                while index < limit {
                    let name = {
                        let node = &self.units[unit].tree.kids[index];
                        if node.rule != Procedure {
                            index += 1;
                            continue;
                        }
                        self.name(unit, kids(node, Identifier)[0])?
                    };
                    if !seen.insert((unit, name)) {
                        index += 1;
                        continue;
                    }
                    let scope = match &mut scope {
                        Some(scope) => scope,
                        None => scope.insert(self.global_scope(unit)?),
                    };
                    let had_header = has_header(&self.units[unit].tree);
                    let mut proc = std::mem::replace(
                        &mut self.units[unit].tree.kids[index],
                        Cst {
                            rule: Procedure,
                            start: 0,
                            end: 0,
                            kids: Vec::new(),
                        },
                    );
                    self.procedure(unit, &mut proc, scope)?;
                    if !had_header && has_header(&self.units[unit].tree) {
                        index += 1;
                        limit += 1;
                    }
                    self.units[unit].tree.kids[index] = proc;
                    progress = true;
                    index += 1;
                }
            }
            if !progress {
                break;
            }
        }
        Ok(())
    }
    pub fn register_proc(&mut self, unit: usize, tree: Cst) -> Result<(), Failure> {
        let params = parameters(&tree, &self.units[unit].tokens).map_err(|d| (unit, d))?;
        self.validate_params(unit, &tree, &params)?;
        let name = self.name(unit, kids(&tree, Identifier)[0])?;
        if name == "main" {
            return Err(self.error(
                unit,
                &tree,
                Code::InvalidConst,
                "main cannot have const parameters",
            ));
        }
        if self.procs.contains_key(&name) {
            return Err(self.error(
                unit,
                &tree,
                Code::Duplicate,
                format!("procedure `{name}` is declared twice"),
            ));
        }
        self.procs.insert(name, Template { unit, tree, params });
        Ok(())
    }

    pub fn procedure(
        &mut self,
        unit: usize,
        tree: &mut Cst,
        scope: &mut Scope,
    ) -> Result<(), Failure> {
        let mark = scope.mark();
        let result = self.procedure_body(unit, tree, scope);
        scope.rollback(mark);
        result
    }

    fn procedure_body(
        &mut self,
        unit: usize,
        tree: &mut Cst,
        scope: &mut Scope,
    ) -> Result<(), Failure> {
        self.rewrite_types(unit, tree)?;
        for list in kids(tree, ParameterList) {
            self.bind_scope(unit, list, scope)?;
        }
        let mut bound_underscore =
            crate::specialize_holes::params_bind_underscore(tree, &self.units[unit].tokens);
        self.proc_calls(unit, tree, scope, &mut bound_underscore)
    }

    fn proc_calls(
        &mut self,
        unit: usize,
        node: &mut Cst,
        scope: &mut Scope,
        bound_underscore: &mut bool,
    ) -> Result<(), Failure> {
        self.pattern_subject(unit, node, scope)?;
        if matches!(node.rule, CallStatement | UncallStatement) {
            let method = kids(node, MethodTarget).first().copied();
            let (name, receiver) = if let Some(target) = method {
                let ids = kids(target, Identifier);
                let method = self.name(unit, ids.last().unwrap())?;
                let ty = self.receiver_type(unit, target, scope)?;
                (format!("{ty}::{method}"), Some(ty))
            } else {
                (self.name(unit, kids(node, Identifier)[0])?, None)
            };
            let name = self.resolve_associated(unit, &name)?;
            if receiver.is_none() {
                let id = node.kids.iter_mut().find(|n| n.rule == Identifier).unwrap();
                replace(id, &mut self.units[unit].tokens, name.clone(), None);
            }
            let Some(template) = self
                .procs
                .get(&name)
                .cloned()
                .filter(|t| self.units[unit].visible.contains(&t.unit))
            else {
                return Ok(());
            };
            let values = self.infer_proc(
                unit,
                node,
                &template,
                scope,
                receiver.as_deref(),
                *bound_underscore,
            )?;
            let concrete = self.instantiate_proc(&name, &template, values, unit, node)?;
            node.kids.retain(|n| n.rule != ConstArguments);
            if receiver.is_some() {
                let target = node
                    .kids
                    .iter_mut()
                    .find(|n| n.rule == MethodTarget)
                    .unwrap();
                let id = target
                    .kids
                    .iter_mut()
                    .rev()
                    .find(|n| n.rule == Identifier)
                    .unwrap();
                replace(
                    id,
                    &mut self.units[unit].tokens,
                    concrete.rsplit("::").next().unwrap().to_owned(),
                    None,
                );
            } else {
                let id = node.kids.iter_mut().find(|n| n.rule == Identifier).unwrap();
                replace(id, &mut self.units[unit].tokens, concrete, None);
            }
            return Ok(());
        }
        let propagate = matches!(node.rule, Statements | Statement | LetStatement);
        let mark = scope.mark();
        let saved_bound = *bound_underscore;
        let result = self.proc_calls_children(unit, node, scope, bound_underscore);
        if !propagate || result.is_err() {
            scope.rollback(mark);
            *bound_underscore = saved_bound;
        }
        result
    }

    fn proc_calls_children(
        &mut self,
        unit: usize,
        node: &mut Cst,
        scope: &mut Scope,
        bound_underscore: &mut bool,
    ) -> Result<(), Failure> {
        if matches!(node.rule, LocalStatement | LetStatement) {
            self.bind_scope(unit, node, scope)?;
        }
        if crate::specialize_holes::stmt_binds_underscore(node, &self.units[unit].tokens) {
            *bound_underscore = true;
        }
        for child in &mut node.kids {
            self.proc_calls(unit, child, scope, bound_underscore)?;
        }
        Ok(())
    }

    fn infer_proc(
        &self,
        unit: usize,
        call: &Cst,
        template: &Template,
        scope: &Scope,
        receiver: Option<&str>,
        bound_underscore: bool,
    ) -> Result<Vec<u32>, Failure> {
        let mut values = HashMap::new();
        if let Some(args) = kids(call, ConstArguments).first() {
            let words = kids(args, ConstWord);
            if words.len() != template.params.len() {
                return Err(self.error(
                    unit,
                    call,
                    Code::InvalidConst,
                    "wrong number of procedure const arguments",
                ));
            }
            for (p, w) in template.params.iter().zip(words) {
                if !crate::specialize_holes::is_unbound_hole(
                    w,
                    &self.units[unit].tokens,
                    &self.units[unit].layout,
                    bound_underscore,
                ) {
                    values.insert(p.text.clone(), self.word(unit, w)?);
                }
            }
        }
        let formals: Vec<_> = kids(&template.tree, ParameterList)
            .into_iter()
            .flat_map(|l| kids(l, Parameter))
            .collect();
        let mut actuals: Vec<Option<String>> =
            receiver.map(|s| Some(s.to_owned())).into_iter().collect();
        for arg in kids(call, ArgumentList)
            .into_iter()
            .flat_map(|l| kids(l, Argument))
        {
            let ty = kids(arg, Place)
                .first()
                .and_then(|p| self.place_type(unit, p, scope).ok());
            actuals.push(ty);
        }
        for (formal, actual) in formals.into_iter().zip(actuals) {
            let Some(actual) = actual else {
                continue;
            };
            let Some(decl) = kids(formal, ParameterDeclaration)
                .first()
                .and_then(|d| d.kids.first())
            else {
                continue;
            };
            let mut pairs = Vec::new();
            if let Some(args) = kids(decl, TypeConstArguments).first() {
                if let Some((base, vs)) = self.concrete.get(&actual)
                    && self.name(template.unit, kids(decl, Identifier)[0])? == *base
                {
                    pairs.extend(kids(args, ConstWord).into_iter().zip(vs.iter().copied()));
                }
            } else if decl.rule == ArrayDeclaration {
                let mut actual = actual.as_str();
                let mut formal = decl;
                while let Some((element, length)) = crate::record_arrays::parts(actual) {
                    if let Ok(length) = length.parse::<u32>() {
                        pairs.push((kids(formal, ConstWord)[0], length));
                    }
                    let Some(inner) = kids(formal, ModernArrayType).first().copied() else {
                        break;
                    };
                    formal = inner;
                    actual = element;
                }
            }
            for (word, value) in pairs {
                let atom = leaf(word);
                if atom.rule != Identifier {
                    continue;
                }
                let name = self.name(template.unit, atom)?;
                if !template.params.iter().any(|p| p.text == name) {
                    continue;
                }
                if let Some(old) = values.insert(name.clone(), value)
                    && old != value
                {
                    return Err(self.error(
                        unit,
                        call,
                        Code::InvalidConst,
                        format!("conflicting values for const parameter `{name}`"),
                    ));
                }
            }
        }
        template
            .params
            .iter()
            .map(|p| {
                values.get(&p.text).copied().ok_or_else(|| {
                    self.error(
                        unit,
                        call,
                        Code::InvalidConst,
                        format!(
                            "cannot infer const parameter `{}`; supply const arguments",
                            p.text
                        ),
                    )
                })
            })
            .collect()
    }

    fn instantiate_proc(
        &mut self,
        name: &str,
        template: &Template,
        values: Vec<u32>,
        caller: usize,
        at: &Cst,
    ) -> Result<String, Failure> {
        if self.active.contains(name) || self.active.len() >= 64 || self.generated >= 1024 {
            return Err(self.error(
                caller,
                at,
                Code::InvalidConst,
                "recursive const generic instantiation",
            ));
        }
        let key = (name.to_owned(), values.clone());
        if let Some(found) = self.instances.get(&key) {
            return Ok(found.clone());
        }
        let stem = format!(
            "{name}__const_{}",
            values
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("_")
        );
        let mut concrete = stem.clone();
        let mut suffix = 0;
        while !self.taken.insert(concrete.clone()) {
            suffix += 1;
            concrete = format!("{stem}_{suffix}");
        }
        self.generated += 1;
        self.active.insert(name.to_owned());
        let mut proc = template.tree.clone();
        proc.kids.retain(|n| n.rule != ConstParameters);
        let bound = template
            .params
            .iter()
            .zip(values)
            .map(|(p, v)| (p.text.clone(), v))
            .collect();
        let unit = template.unit;
        substitute(&mut proc, &mut self.units[unit].tokens, &bound);
        replace(
            proc.kids.iter_mut().find(|n| n.rule == Identifier).unwrap(),
            &mut self.units[unit].tokens,
            concrete.clone(),
            None,
        );
        let mut globals = self.global_scope(unit)?;
        self.procedure(unit, &mut proc, &mut globals)?;
        self.units[unit].tree.kids.push(proc);
        self.instances.insert(key, concrete.clone());
        self.active.remove(name);
        Ok(concrete)
    }
}
