use crate::const_generics_check::{parameters, replace, substitute, validate};
use crate::const_generics_infer::{CallSite, arguments, scope};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::imports_load::LoadedModule;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::scoped_map::ScopedMap;
use crate::structs::{self, StructLayout};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

struct Unit {
    tree: Cst,
    tokens: Vec<Token>,
    layout: StructLayout,
    arrays: HashMap<String, Vec<u32>>,
    visible: HashSet<usize>,
}

impl Unit {
    fn new(
        tree: &Cst,
        tokens: &[Token],
        base: &StructLayout,
        visible: HashSet<usize>,
    ) -> Result<Self, Diagnostic> {
        validate(tree, tokens, base)?;
        let reader = Reader::new(tokens);
        let decls = header_kids(tree, Declaration)
            .into_iter()
            .map(|d| reader.top_decl(d))
            .collect::<Result<Vec<_>, _>>()?;
        let mut errors = Vec::new();
        let (_, arrays, layout) =
            structs::build_decls(&decls, &HashSet::new(), base.clone(), &mut errors);
        if let Some(error) = errors.into_iter().next() {
            return Err(error);
        }
        let mut lengths: HashMap<_, _> = arrays
            .arrays
            .iter()
            .map(|(n, a)| {
                (
                    n.clone(),
                    layout
                        .array_dims
                        .get(n)
                        .cloned()
                        .unwrap_or_else(|| vec![a.len]),
                )
            })
            .collect();
        for (name, instance) in &layout.instances {
            if let Some((_, size)) = crate::record_arrays::parts(&instance.type_name)
                && let Ok(len) = size.parse::<u32>()
            {
                lengths.insert(name.clone(), vec![len]);
            }
            crate::const_generics_infer::record_arrays(
                &instance.type_name,
                name,
                &layout,
                &mut |k, v| {
                    lengths.insert(k, v);
                },
            );
            for (field, (key, len, _)) in &instance.arrays {
                lengths.insert(
                    format!("{name}.{field}"),
                    layout
                        .array_dims
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| vec![*len]),
                );
            }
        }
        Ok(Self {
            tree: tree.clone(),
            tokens: tokens.to_vec(),
            layout,
            arrays: lengths,
            visible,
        })
    }
}

#[derive(Clone)]
struct Template {
    unit: usize,
    tree: Cst,
    params: Vec<Name>,
}

struct Expansion {
    units: Vec<Unit>,
    templates: HashMap<String, Template>,
    taken: HashSet<String>,
    instances: HashMap<(String, Vec<u32>), String>,
    active: HashSet<String>,
    nodes: usize,
}

pub(crate) fn prepare(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    base: &mut StructLayout,
    modules: &mut [LoadedModule],
    laws: &mut crate::ed2027_law::LawRegistry,
) -> Result<(), Vec<Diagnostic>> {
    fn has_generics(n: &Cst) -> bool {
        matches!(n.rule, ConstParameters | ConstArguments) || n.kids.iter().any(has_generics)
    }
    if !has_generics(tree) && !modules.iter().any(|m| has_generics(&m.cst)) {
        return Ok(());
    }
    let mut units = Vec::new();
    for m in modules.iter() {
        validate(&m.cst, &m.tokens, &m.visible_layout).map_err(|d| {
            vec![crate::imports_span::anchor(
                d,
                &m.display,
                &m.src,
                m.root_span,
            )]
        })?;
        units.push(Unit {
            tree: m.cst.clone(),
            tokens: m.tokens.clone(),
            layout: m.visible_layout.clone(),
            arrays: HashMap::new(),
            visible: m.closure.clone(),
        });
    }
    let root = units.len();
    units.push(Unit::new(tree, tokens, base, (0..=root).collect()).map_err(|d| vec![d])?);
    let mut expansion = Expansion {
        units,
        templates: HashMap::new(),
        taken: HashSet::new(),
        instances: HashMap::new(),
        active: HashSet::new(),
        nodes: 0,
    };
    let anchor = |unit: usize, d: Diagnostic| -> Vec<Diagnostic> {
        vec![if unit < modules.len() {
            let m = &modules[unit];
            crate::imports_span::anchor(d, &m.display, &m.src, m.root_span)
        } else {
            d
        }]
    };
    for (unit, m) in expansion.units.iter().enumerate() {
        expansion
            .taken
            .extend(m.layout.scalar_types.keys().cloned());
        expansion.taken.extend(m.arrays.keys().cloned());
        expansion.taken.extend(
            m.tokens
                .iter()
                .filter(|t| t.kind == crate::lexer::Kind::Identifier)
                .map(|t| t.text.clone()),
        );
        for proc in kids(&m.tree, Procedure) {
            let name = Reader::new(&m.tokens)
                .name(kids(proc, Identifier)[0])
                .map_err(|d| anchor(unit, d))?;
            if unit != root && name.text == "main" {
                continue;
            }
            let template = Template {
                unit,
                tree: proc.clone(),
                params: parameters(proc, &m.tokens).map_err(|d| anchor(unit, d))?,
            };
            if expansion
                .templates
                .insert(name.text.clone(), template)
                .is_some()
            {
                return Err(anchor(
                    unit,
                    Diagnostic::new(
                        Code::Duplicate,
                        name.span,
                        format!("procedure `{}` is declared twice", name.text),
                    ),
                ));
            }
        }
    }
    for unit in 0..expansion.units.len() {
        let visible = expansion
            .templates
            .iter()
            .filter(|(_, t)| expansion.units[unit].visible.contains(&t.unit))
            .map(|(name, _)| name.clone())
            .collect();
        crate::const_generics_check::export_collisions(
            &expansion.units[unit].tree,
            &expansion.units[unit].tokens,
            &visible,
        )
        .map_err(|d| anchor(unit, d))?;
        let nodes = std::mem::take(&mut expansion.units[unit].tree.kids);
        for mut node in nodes {
            if node.rule == Procedure {
                if unit != root
                    && Reader::new(&expansion.units[unit].tokens)
                        .name(kids(&node, Identifier)[0])
                        .is_ok_and(|n| n.text == "main")
                {
                    continue;
                }
                if !parameters(&node, &expansion.units[unit].tokens)
                    .map_err(|d| anchor(unit, d))?
                    .is_empty()
                {
                    continue;
                }
                if let Err((owner, d)) = expansion.procedure(unit, &mut node) {
                    return Err(anchor(owner, d));
                }
            }
            expansion.units[unit].tree.kids.push(node);
        }
    }
    let root_unit = expansion.units.pop().expect("root unit");
    for ((template, _), concrete) in &expansion.instances {
        laws.register_instance(template, concrete);
    }
    base.record_lengths = root_unit.layout.record_lengths;
    *tree = root_unit.tree;
    *tokens = root_unit.tokens;
    for (module, unit) in modules.iter_mut().zip(expansion.units) {
        module.cst = unit.tree;
        module.tokens = unit.tokens;
        module.visible_layout.record_lengths = unit.layout.record_lengths;
    }
    Ok(())
}

impl Expansion {
    fn procedure(&mut self, unit: usize, proc: &mut Cst) -> Result<(), (usize, Diagnostic)> {
        let m = &self.units[unit];
        let mut arrays = scope(proc, &m.tokens, &m.layout, &m.arrays).map_err(|d| (unit, d))?;
        let bound_underscore = crate::specialize_holes::params_bind_underscore(proc, &m.tokens);
        self.calls(unit, proc, &mut arrays, bound_underscore)
    }

    fn calls(
        &mut self,
        unit: usize,
        node: &mut Cst,
        arrays: &mut ScopedMap<Vec<u32>>,
        bound_underscore: bool,
    ) -> Result<(), (usize, Diagnostic)> {
        if matches!(node.rule, CallStatement | UncallStatement) {
            let m = &self.units[unit];
            let reader = Reader::new(&m.tokens);
            let name = reader
                .name(kids(node, Identifier)[0])
                .map_err(|d| (unit, d))?;
            let Some(template) = self
                .templates
                .get(&name.text)
                .cloned()
                .filter(|t| m.visible.contains(&t.unit))
            else {
                if !kids(node, ConstArguments).is_empty() {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::UnknownProcedure,
                            name.span,
                            format!("unknown procedure `{}`", name.text),
                        ),
                    ));
                }
                return Ok(());
            };
            if template.params.is_empty() {
                if !kids(node, ConstArguments).is_empty() {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::InvalidConst,
                            reader.span(kids(node, ConstArguments)[0]),
                            "non-generic procedure cannot take const arguments",
                        ),
                    ));
                }
                return Ok(());
            }
            let values = arguments(
                CallSite {
                    call: node,
                    tokens: &m.tokens,
                    layout: &m.layout,
                    arrays,
                    bound_underscore,
                },
                &template.tree,
                &self.units[template.unit].tokens,
                &template.params,
            )
            .map_err(|d| (unit, d))?;
            if self.active.contains(&name.text) {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::InvalidConst,
                        name.span,
                        "recursive const generic instantiation",
                    ),
                ));
            }
            let key = (name.text.clone(), values.clone());
            let concrete = if let Some(found) = self.instances.get(&key) {
                found.clone()
            } else {
                fn count(n: &Cst) -> usize {
                    1 + n.kids.iter().map(count).sum::<usize>()
                }
                self.nodes += count(&template.tree);
                if self.instances.len() >= 1024 || self.active.len() >= 64 || self.nodes > 1_000_000
                {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::TooDeep,
                            name.span,
                            "const generic instantiation limit exceeded",
                        ),
                    ));
                }
                let mut suffix = 0;
                let concrete = loop {
                    let candidate = format!(
                        "{}__const_{}_{}",
                        name.text,
                        values
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join("_"),
                        suffix
                    );
                    if self.taken.insert(candidate.clone()) {
                        break candidate;
                    }
                    suffix += 1;
                };
                self.instances.insert(key, concrete.clone());
                self.active.insert(name.text.clone());
                let mut proc = template.tree.clone();
                proc.kids.retain(|k| k.rule != ConstParameters);
                let bound = template
                    .params
                    .iter()
                    .zip(values)
                    .map(|(p, v)| (p.text.clone(), v))
                    .collect();
                let tokens = &mut self.units[template.unit].tokens;
                substitute(&mut proc, tokens, &bound);
                let id = proc
                    .kids
                    .iter_mut()
                    .find(|k| k.rule == Identifier)
                    .expect("procedure name");
                replace(id, tokens, concrete.clone(), None);
                let m = &mut self.units[template.unit];
                crate::const_word::register_records(&mut proc, &mut m.tokens, &mut m.layout)
                    .map_err(|d| (template.unit, d))?;
                self.procedure(template.unit, &mut proc)?;
                self.units[template.unit].tree.kids.push(proc);
                self.active.remove(&name.text);
                concrete
            };
            node.kids.retain(|k| k.rule != ConstArguments);
            let id = node
                .kids
                .iter_mut()
                .find(|k| k.rule == Identifier)
                .expect("callee name");
            replace(id, &mut self.units[unit].tokens, concrete, None);
            return Ok(());
        }
        let mark = arrays.mark();
        let result = self.calls_children(unit, node, arrays, bound_underscore);
        arrays.rollback(mark);
        result
    }

    fn calls_children(
        &mut self,
        unit: usize,
        node: &mut Cst,
        arrays: &mut ScopedMap<Vec<u32>>,
        mut bound_underscore: bool,
    ) -> Result<(), (usize, Diagnostic)> {
        let m = &self.units[unit];
        crate::const_generics_infer::local_scope(
            node,
            &m.tokens,
            &m.layout,
            arrays,
            &mut bound_underscore,
        )
        .map_err(|d| (unit, d))?;
        for child in &mut node.kids {
            self.calls(unit, child, arrays, bound_underscore)?;
            let m = &self.units[unit];
            crate::const_generics_infer::let_scope(
                child,
                &m.tokens,
                &m.layout,
                arrays,
                &mut bound_underscore,
            )
            .map_err(|d| (unit, d))?;
            if node.rule == WithStatement && child.rule == Statements {
                for statement in kids(child, Statement) {
                    crate::const_generics_infer::let_scope(
                        statement,
                        &m.tokens,
                        &m.layout,
                        arrays,
                        &mut bound_underscore,
                    )
                    .map_err(|d| (unit, d))?;
                }
            }
        }
        Ok(())
    }
}
