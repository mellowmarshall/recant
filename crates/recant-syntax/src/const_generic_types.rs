use crate::const_generics_check::{parameters, replace, substitute};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::imports_load::LoadedModule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

pub(crate) type Failure = (usize, Diagnostic);
pub(crate) struct Unit {
    pub tree: Cst,
    pub tokens: Vec<Token>,
    pub layout: StructLayout,
    pub visible: HashSet<usize>,
}
#[derive(Clone)]
pub(crate) struct Template {
    pub unit: usize,
    pub tree: Cst,
    pub params: Vec<Name>,
}
pub(crate) struct Expansion {
    pub units: Vec<Unit>,
    pub types: HashMap<String, Template>,
    pub impls: HashMap<String, Vec<Template>>,
    pub procs: HashMap<String, Template>,
    pub concrete: HashMap<String, (String, Vec<u32>)>,
    pub instances: HashMap<(String, Vec<u32>), String>,
    pub active: HashSet<String>,
    pub taken: HashSet<String>,
    pub generated: usize,
}

pub(crate) fn prepare(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    modules: &mut [LoadedModule],
) -> Result<(), Vec<Diagnostic>> {
    fn present(n: &Cst) -> bool {
        matches!(n.rule, TypeConstArguments | AssociatedTarget)
            || (n.rule == Procedure
                && !kids(n, ConstParameters).is_empty()
                && crate::tuples::contains(n))
            || (matches!(n.rule, StructDefinition | EnumDefinition | ImplBlock)
                && !kids(n, ConstParameters).is_empty())
            || n.kids.iter().any(present)
    }
    if !present(tree) && !modules.iter().any(|m| present(&m.cst)) {
        return Ok(());
    }
    let mut units: Vec<Unit> = Vec::new();
    for (i, m) in modules.iter().enumerate() {
        let mut visible = HashSet::from([i]);
        for dep in &m.deps {
            visible.extend(units[*dep].visible.iter().copied());
        }
        units.push(Unit {
            tree: m.cst.clone(),
            tokens: m.tokens.clone(),
            layout: StructLayout::default(),
            visible,
        });
    }
    units.push(Unit {
        tree: tree.clone(),
        tokens: tokens.clone(),
        layout: StructLayout::default(),
        visible: (0..=modules.len()).collect(),
    });
    let mut ex = Expansion {
        units,
        types: HashMap::new(),
        impls: HashMap::new(),
        procs: HashMap::new(),
        concrete: HashMap::new(),
        instances: HashMap::new(),
        active: HashSet::new(),
        taken: HashSet::new(),
        generated: 0,
    };
    ex.run().map_err(|(unit, d)| {
        vec![if let Some(m) = modules.get(unit) {
            crate::imports_span::anchor(d, &m.display, &m.src, m.root_span)
        } else {
            d
        }]
    })?;
    let root = ex.units.pop().unwrap();
    *tree = root.tree;
    *tokens = root.tokens;
    for (m, u) in modules.iter_mut().zip(ex.units) {
        m.cst = u.tree;
        m.tokens = u.tokens;
    }
    Ok(())
}

impl Expansion {
    fn run(&mut self) -> Result<(), Failure> {
        for i in 0..self.units.len() {
            let mut base = StructLayout::default();
            let mut visible: Vec<_> = self.units[i]
                .visible
                .iter()
                .copied()
                .filter(|j| *j < i)
                .collect();
            visible.sort_unstable();
            for j in visible {
                base.consts.extend(self.units[j].layout.consts.clone());
            }
            self.units[i].layout = base;
            self.refresh_constants(i);
            self.taken.extend(
                self.units[i]
                    .tokens
                    .iter()
                    .filter(|t| t.kind == crate::lexer::Kind::Identifier)
                    .map(|t| t.text.clone()),
            );
        }
        self.collect_types()?;
        self.collect_impls()?;
        for i in 0..self.units.len() {
            let nodes = std::mem::take(&mut self.units[i].tree.kids);
            for mut n in nodes {
                if n.rule == Procedure
                    && !parameters(&n, &self.units[i].tokens)
                        .map_err(|d| (i, d))?
                        .is_empty()
                {
                    self.register_proc(i, n)?;
                } else {
                    if n.rule == ModuleHeader {
                        for mut d in n.kids {
                            self.rewrite_types(i, &mut d)?;
                            self.add_decl(i, d);
                        }
                    } else {
                        self.rewrite_types(i, &mut n)?;
                        self.units[i].tree.kids.push(n);
                    }
                }
            }
        }
        self.lower_impls()?;
        for i in 0..self.units.len() {
            let nodes = std::mem::take(&mut self.units[i].tree.kids);
            for n in nodes {
                if n.rule == Procedure
                    && !parameters(&n, &self.units[i].tokens)
                        .map_err(|d| (i, d))?
                        .is_empty()
                {
                    self.register_proc(i, n)?;
                } else {
                    self.units[i].tree.kids.push(n);
                }
            }
        }
        self.expand_procedures()?;
        Ok(())
    }

    fn collect_types(&mut self) -> Result<(), Failure> {
        for i in 0..self.units.len() {
            let decls: Vec<_> = header_kids(&self.units[i].tree, Declaration)
                .into_iter()
                .map(|d| d.kids[0].clone())
                .collect();
            for node in decls {
                if !matches!(node.rule, StructDefinition | EnumDefinition) {
                    continue;
                }
                let params = parameters(&node, &self.units[i].tokens).map_err(|d| (i, d))?;
                if params.is_empty() {
                    continue;
                }
                self.validate_params(i, &node, &params)?;
                let name = self.name(i, kids(&node, Identifier)[0])?;
                let duplicates = header_kids(&self.units[i].tree, Declaration)
                    .into_iter()
                    .filter(|d| {
                        let d = &d.kids[0];
                        let ids = kids(d, Identifier);
                        let id = if matches!(d.rule, StructDeclaration | EnumDeclaration) {
                            ids.last()
                        } else {
                            ids.first()
                        };
                        id.is_some_and(|id| self.name(i, id).is_ok_and(|n| n == name))
                    })
                    .count();
                if duplicates > 1 {
                    return Err(self.error(
                        i,
                        &node,
                        Code::Duplicate,
                        format!("type `{name}` is declared twice"),
                    ));
                }
                if self
                    .types
                    .insert(
                        name.clone(),
                        Template {
                            unit: i,
                            tree: node,
                            params,
                        },
                    )
                    .is_some()
                {
                    return Err(self.error(
                        i,
                        &self.units[i].tree,
                        Code::Duplicate,
                        format!("type `{name}` is declared twice"),
                    ));
                }
            }
            fn strip(n: &mut Cst) {
                n.kids.retain(|k| {
                    !(k.rule == Declaration
                        && k.kids.first().is_some_and(|d| {
                            matches!(d.rule, StructDefinition | EnumDefinition)
                                && !kids(d, ConstParameters).is_empty()
                        }))
                });
                for k in &mut n.kids {
                    strip(k);
                }
            }
            strip(&mut self.units[i].tree);
        }
        Ok(())
    }

    pub fn validate_params(&self, unit: usize, node: &Cst, params: &[Name]) -> Result<(), Failure> {
        let mut seen = HashSet::new();
        for p in params {
            if !seen.insert(&p.text)
                || self.units[unit].layout.consts.contains_key(&p.text)
                || header_kids(&self.units[unit].tree, Declaration)
                    .iter()
                    .any(|d| {
                        kids(&d.kids[0], Identifier)
                            .first()
                            .is_some_and(|id| self.name(unit, id).is_ok_and(|n| n == p.text))
                    })
            {
                return Err(self.error(
                    unit,
                    node,
                    Code::Duplicate,
                    format!("const parameter `{}` is already declared", p.text),
                ));
            }
        }
        Ok(())
    }

    pub fn name(&self, unit: usize, node: &Cst) -> Result<String, Failure> {
        Reader::new(&self.units[unit].tokens)
            .name(node)
            .map(|n| n.text)
            .map_err(|d| (unit, d))
    }
    pub fn error(
        &self,
        unit: usize,
        node: &Cst,
        code: Code,
        message: impl Into<String>,
    ) -> Failure {
        (
            unit,
            Diagnostic::new(
                code,
                Reader::new(&self.units[unit].tokens).span(node),
                message,
            ),
        )
    }
    pub fn word(&self, unit: usize, node: &Cst) -> Result<u32, Failure> {
        crate::const_generics_infer::word(node, &self.units[unit].tokens, &self.units[unit].layout)
            .map_err(|d| (unit, d))
    }

    pub fn rewrite_types(&mut self, unit: usize, node: &mut Cst) -> Result<(), Failure> {
        if node.rule == Procedure && !kids(node, ConstParameters).is_empty() {
            return Ok(());
        }
        if node.rule == VariantTag {
            let id = node.kids.iter_mut().find(|n| n.rule == Identifier).unwrap();
            let name = self.alias_type(unit, &self.name(unit, id)?, 0)?;
            replace(id, &mut self.units[unit].tokens, name, None);
        }
        if node.rule == ConstAtom {
            self.rewrite_const_alias(unit, node)?;
        }
        if matches!(
            node.rule,
            StructDeclaration | EnumDeclaration | ModernNamedType | AssociatedTarget
        ) && !kids(node, Identifier).is_empty()
        {
            let id = kids(node, Identifier)[0].clone();
            let name = self.name(unit, &id)?;
            let arg_rule = if node.rule == AssociatedTarget {
                ConstArguments
            } else {
                TypeConstArguments
            };
            for child in &mut node.kids {
                if child.rule == arg_rule {
                    self.rewrite_types(unit, child)?;
                }
            }
            let args = kids(node, arg_rule).first().copied().cloned();
            if args.is_some() || self.types.contains_key(&name) {
                let Some(template) = self
                    .types
                    .get(&name)
                    .cloned()
                    .filter(|t| self.units[unit].visible.contains(&t.unit))
                else {
                    return Err(self.error(
                        unit,
                        &id,
                        Code::InvalidConst,
                        format!("type `{name}` does not accept const arguments"),
                    ));
                };
                let words = args
                    .as_ref()
                    .map(|a| kids(a, ConstWord))
                    .unwrap_or_default();
                if words.len() != template.params.len() {
                    return Err(self.error(
                        unit,
                        &id,
                        Code::InvalidConst,
                        format!(
                            "type `{name}` expects {} const arguments, found {}",
                            template.params.len(),
                            words.len()
                        ),
                    ));
                }
                let values = words
                    .into_iter()
                    .map(|w| self.word(unit, w))
                    .collect::<Result<Vec<_>, _>>()?;
                let concrete = self.instantiate_type(&name, &template, values, unit, &id)?;
                if node.rule == AssociatedTarget {
                    let method = self.name(unit, kids(node, Identifier)[1])?;
                    replace(
                        node,
                        &mut self.units[unit].tokens,
                        format!("{concrete}::{method}"),
                        None,
                    );
                    return Ok(());
                }
                let id = node.kids.iter_mut().find(|k| k.rule == Identifier).unwrap();
                replace(id, &mut self.units[unit].tokens, concrete, None);
                node.kids.retain(|k| k.rule != arg_rule);
            }
        }
        for child in &mut node.kids {
            let associated = child.rule == AssociatedTarget;
            self.rewrite_types(unit, child)?;
            if associated && !matches!(node.rule, CallStatement | UncallStatement | ConstCall) {
                let id = child.clone();
                child.rule = Place;
                child.kids = vec![id];
            }
        }
        Ok(())
    }

    fn instantiate_type(
        &mut self,
        name: &str,
        template: &Template,
        values: Vec<u32>,
        caller: usize,
        at: &Cst,
    ) -> Result<String, Failure> {
        let concrete = format!(
            "{name}__const_{}",
            values
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("_")
        );
        if self.concrete.contains_key(&concrete) {
            return Ok(concrete);
        }
        if self.active.contains(name) || self.active.len() >= 64 || self.generated >= 1024 {
            return Err(self.error(
                caller,
                at,
                Code::InvalidConst,
                "cyclic or unbounded const generic type instantiation",
            ));
        }
        if !self.taken.insert(concrete.clone()) {
            return Err(self.error(
                caller,
                at,
                Code::Duplicate,
                format!("generated type `{concrete}` conflicts with a declaration"),
            ));
        }
        self.generated += 1;
        self.active.insert(name.to_owned());
        let bound: HashMap<_, _> = template
            .params
            .iter()
            .zip(&values)
            .map(|(p, v)| (p.text.clone(), *v))
            .collect();
        let unit = template.unit;
        let mut def = template.tree.clone();
        def.kids.retain(|n| n.rule != ConstParameters);
        substitute(&mut def, &mut self.units[unit].tokens, &bound);
        replace(
            def.kids.iter_mut().find(|n| n.rule == Identifier).unwrap(),
            &mut self.units[unit].tokens,
            concrete.clone(),
            None,
        );
        self.rewrite_types(unit, &mut def)?;
        let wrapper = Cst {
            rule: Declaration,
            start: def.start,
            end: def.end,
            kids: vec![def],
        };
        self.add_decl(unit, wrapper);
        self.concrete
            .insert(concrete.clone(), (name.to_owned(), values.clone()));
        self.instantiate_impls(name, &concrete, &values)?;
        self.active.remove(name);
        Ok(concrete)
    }

    pub fn refresh_constants(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        crate::assoc_consts::seed(&u.tree, &u.tokens, &mut u.layout);
        let reader = Reader::new(&u.tokens);
        for declaration in header_kids(&u.tree, Declaration) {
            let d = &declaration.kids[0];
            if d.rule == ArrayDeclaration
                && let (Ok(name), Some(size)) = (
                    reader.name(kids(d, Identifier)[0]),
                    kids(d, ConstWord).first(),
                )
                && let Ok(word) = reader.const_word(size)
                && let Some(len) = crate::structs::resolve_const(&word, &u.layout, &mut Vec::new())
            {
                if let Ok(dims) = crate::const_generics_infer::axis_words(d, &u.tokens, &u.layout) {
                    u.layout.array_dims.insert(name.text.clone(), dims);
                }
                u.layout.array_lengths.insert(name.text, len);
            }
            if d.rule != ConstDeclaration {
                continue;
            }
            if let (Ok(name), Ok(expr)) = (
                reader.name(kids(d, Identifier)[0]),
                reader.const_initializer(d),
            ) && let Some(value) = expr.eval(&u.layout, &mut Vec::new())
            {
                u.layout.consts.insert(name.text, value);
            }
        }
    }

    pub fn add_decl(&mut self, unit: usize, node: Cst) {
        let tree = &mut self.units[unit].tree;
        if tree.rule == ModuleHeader {
            tree.kids.push(node);
        } else if let Some(header) = tree.kids.iter_mut().find(|n| n.rule == ModuleHeader) {
            header.kids.push(node);
        } else {
            tree.kids.insert(
                0,
                Cst {
                    rule: ModuleHeader,
                    start: node.start,
                    end: node.end,
                    kids: vec![node],
                },
            );
        }
        self.refresh_constants(unit);
    }
}
