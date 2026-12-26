#![doc = "Iterative stack-safe hierarchical `.SUBCKT` resolver and flattener backing [`crate::audit_hier`]."]

use std::collections::{BTreeMap, BTreeSet};

use crate::audit_hier::{HierConfig, HierLimits, HierStats, HierViolation, HierViolationKind};
use crate::audit_hier_emit::FlatEmitter;
use crate::audit_parse::{ParsedCircuit, ParsedDeck};

pub(crate) struct FlattenOutcome {
    pub(crate) flat: ParsedCircuit,
    pub(crate) node_cone_alias: BTreeMap<String, String>,
    pub(crate) stats: HierStats,
    pub(crate) violations: Vec<HierViolation>,
}

struct Frame {
    scope_id: usize,
    label: String,
    inst_path: String,
    depth: usize,
    port_map: BTreeMap<String, String>,
    seen_insts: BTreeMap<String, String>,
    next_call: usize,
}

struct Flattener<'a> {
    limits: HierLimits,
    by_id: BTreeMap<usize, &'a ParsedCircuit>,
    by_scope_name: BTreeMap<(usize, String), usize>,
    emitter: FlatEmitter,
    visited_scopes: BTreeSet<usize>,
    violations: Vec<HierViolation>,
    expanded_instances: usize,
    max_depth_reached: usize,
}

impl<'a> Flattener<'a> {
    fn new(deck: &'a ParsedDeck, cfg: &HierConfig) -> Flattener<'a> {
        let mut globals: BTreeSet<String> = cfg
            .global_rails
            .iter()
            .map(|g| g.to_ascii_lowercase())
            .collect();
        for g in &deck.globals {
            globals.insert(g.to_ascii_lowercase());
        }
        let mut by_id: BTreeMap<usize, &'a ParsedCircuit> = BTreeMap::new();
        by_id.insert(0, &deck.top);
        let mut by_scope_name: BTreeMap<(usize, String), usize> = BTreeMap::new();
        let mut violations = Vec::new();
        for sc in &deck.subckts {
            by_id.insert(sc.id, sc);
            if let Some(ref name) = sc.subcircuit {
                let key = (sc.parent_id, name.to_ascii_lowercase());
                if let Some(&prev_id) = by_scope_name.get(&key) {
                    let prev_name = by_id
                        .get(&prev_id)
                        .and_then(|p| p.subcircuit.as_deref())
                        .unwrap_or("<unnamed>");
                    violations.push(HierViolation {
                        kind: HierViolationKind::DuplicateSubcircuit,
                        path: name.clone(),
                        detail: format!(
                            "duplicate .SUBCKT definition '{name}' (first defined as '{prev_name}')"
                        ),
                    });
                } else {
                    by_scope_name.insert(key, sc.id);
                }
            }
        }
        Flattener {
            limits: cfg.limits,
            by_id,
            by_scope_name,
            emitter: FlatEmitter::new(cfg.limits, globals),
            visited_scopes: BTreeSet::new(),
            violations,
            expanded_instances: 0,
            max_depth_reached: 0,
        }
    }

    fn resolve_root(&mut self, deck: &'a ParsedDeck, cfg: &HierConfig) -> Option<usize> {
        if let Some(ref want) = cfg.root_subckt {
            let key = (0usize, want.to_ascii_lowercase());
            if let Some(&id) = self.by_scope_name.get(&key) {
                return Some(id);
            }
            self.violations.push(HierViolation {
                kind: HierViolationKind::MissingRootSubcircuit,
                path: want.clone(),
                detail: format!("configured root .SUBCKT '{want}' is not defined at top level"),
            });
            return None;
        }
        if !deck.top.is_empty() {
            return Some(0);
        }
        let mut top_subs: Vec<usize> = self
            .by_scope_name
            .iter()
            .filter_map(|((parent, _), &id)| (*parent == 0).then_some(id))
            .collect();
        top_subs.sort_unstable();
        if top_subs.is_empty() {
            return Some(0);
        }
        let mut called: BTreeSet<usize> = BTreeSet::new();
        for sc in &deck.subckts {
            for call in &sc.subckt_calls {
                if let Some(target_id) = self.resolve_target(sc.id, &call.target) {
                    called.insert(target_id);
                }
            }
        }
        let uncalled: Vec<usize> = top_subs
            .iter()
            .copied()
            .filter(|id| !called.contains(id))
            .collect();
        uncalled
            .last()
            .copied()
            .or_else(|| top_subs.last().copied())
    }

    fn resolve_target(&self, from_scope: usize, target_lower: &str) -> Option<usize> {
        let mut cur = from_scope;
        loop {
            if let Some(&id) = self.by_scope_name.get(&(cur, target_lower.to_string())) {
                return Some(id);
            }
            if cur == 0 {
                return None;
            }
            cur = self.by_id.get(&cur)?.parent_id;
        }
    }

    fn expand_from(&mut self, root_id: usize) {
        let Some(&root_sc) = self.by_id.get(&root_id) else {
            return;
        };
        if root_id != 0 {
            self.emitter.flat.subcircuit = root_sc.subcircuit.clone();
            self.emitter.flat.ports = root_sc.ports.clone();
        }
        let root_label = root_sc
            .subcircuit
            .clone()
            .unwrap_or_else(|| "<top>".to_string());
        let empty_map = BTreeMap::new();
        self.visited_scopes.insert(root_id);
        if !self
            .emitter
            .emit_primitives(root_sc, "", &empty_map, &mut self.violations)
        {
            return;
        }
        let mut frames = vec![Frame {
            scope_id: root_id,
            label: root_label,
            inst_path: String::new(),
            depth: 0,
            port_map: empty_map,
            seen_insts: BTreeMap::new(),
            next_call: 0,
        }];
        while let Some(top_idx) = frames.len().checked_sub(1) {
            let cur_scope = frames[top_idx].scope_id;
            let call_idx = frames[top_idx].next_call;
            let Some(cur_sc) = self.by_id.get(&cur_scope).copied() else {
                frames.pop();
                continue;
            };
            if call_idx >= cur_sc.subckt_calls.len() {
                frames.pop();
                continue;
            }
            frames[top_idx].next_call += 1;
            let call = &cur_sc.subckt_calls[call_idx];
            let seg = call.inst.to_ascii_lowercase();
            let child_path = if frames[top_idx].inst_path.is_empty() {
                seg.clone()
            } else {
                format!("{}.{seg}", frames[top_idx].inst_path)
            };
            if let Some(first) = frames[top_idx].seen_insts.get(&seg) {
                self.violations.push(HierViolation {
                    kind: HierViolationKind::DuplicateInstance,
                    path: child_path,
                    detail: format!(
                        "duplicate instance '{}' in '{}' (first declared as '{}')",
                        call.inst, frames[top_idx].label, first
                    ),
                });
                continue;
            }
            frames[top_idx].seen_insts.insert(seg, call.inst.clone());
            let Some(callee_id) = self.resolve_target(cur_scope, &call.target) else {
                self.violations.push(HierViolation {
                    kind: HierViolationKind::UndefinedSubcircuit,
                    path: child_path,
                    detail: format!(
                        "instance '{}' references undefined .SUBCKT '{}'",
                        call.inst, call.target
                    ),
                });
                continue;
            };
            let callee = self.by_id[&callee_id];
            let callee_name = callee
                .subcircuit
                .as_deref()
                .unwrap_or(&call.target)
                .to_string();
            if call.nodes.len() != callee.ports.len() {
                self.violations.push(HierViolation {
                    kind: HierViolationKind::PortArityMismatch,
                    path: child_path,
                    detail: format!(
                        "instance '{}' passes {} port(s) to .SUBCKT '{}' expecting {}",
                        call.inst,
                        call.nodes.len(),
                        callee_name,
                        callee.ports.len()
                    ),
                });
                continue;
            }
            if let Some(pos) = frames.iter().position(|f| f.scope_id == callee_id) {
                let mut chain: Vec<&str> = frames[pos..].iter().map(|f| f.label.as_str()).collect();
                chain.push(callee_name.as_str());
                self.violations.push(HierViolation {
                    kind: HierViolationKind::RecursionCycle,
                    path: child_path,
                    detail: format!("recursive subcircuit cycle: {}", chain.join(" -> ")),
                });
                continue;
            }
            let next_depth = frames[top_idx].depth + 1;
            if next_depth > self.limits.max_depth {
                self.emitter.aborted_by_limit = true;
                self.violations.push(HierViolation {
                    kind: HierViolationKind::DepthLimitExceeded,
                    path: child_path,
                    detail: format!(
                        "instantiation depth {next_depth} exceeds max_depth ({})",
                        self.limits.max_depth
                    ),
                });
                break;
            }
            if self.expanded_instances >= self.limits.max_instances {
                self.emitter.aborted_by_limit = true;
                self.violations.push(HierViolation {
                    kind: HierViolationKind::InstanceLimitExceeded,
                    path: child_path,
                    detail: format!(
                        "expanded instance count exceeded max_instances ({})",
                        self.limits.max_instances
                    ),
                });
                break;
            }
            self.expanded_instances += 1;
            self.max_depth_reached = self.max_depth_reached.max(next_depth);
            let mut child_map = BTreeMap::new();
            for (formal, actual) in callee.ports.iter().zip(&call.nodes) {
                let mapped = self.emitter.map_node(
                    actual,
                    &frames[top_idx].inst_path,
                    &frames[top_idx].port_map,
                );
                child_map.entry(formal.clone()).or_insert(mapped);
            }
            self.visited_scopes.insert(callee_id);
            if !self
                .emitter
                .emit_primitives(callee, &child_path, &child_map, &mut self.violations)
            {
                break;
            }
            frames.push(Frame {
                scope_id: callee_id,
                label: callee_name,
                inst_path: child_path,
                depth: next_depth,
                port_map: child_map,
                seen_insts: BTreeMap::new(),
                next_call: 0,
            });
        }
    }
}

pub(crate) fn flatten_deck(deck: &ParsedDeck, cfg: &HierConfig) -> FlattenOutcome {
    let mut fl = Flattener::new(deck, cfg);
    if let Err(detail) = cfg.limits.validate() {
        fl.violations.push(HierViolation {
            kind: HierViolationKind::InvalidLimits,
            path: "<config>".to_string(),
            detail,
        });
        fl.violations.sort();
        fl.violations.dedup();
        return FlattenOutcome {
            flat: fl.emitter.flat,
            node_cone_alias: fl.emitter.node_cone_alias,
            stats: HierStats {
                root: None,
                defined_subcircuits: fl.by_scope_name.len(),
                expanded_instances: 0,
                max_depth_reached: 0,
                flattened_devices: 0,
                flattened_transistors: 0,
                flattened_nodes: 0,
                aborted_by_limit: true,
            },
            violations: fl.violations,
        };
    }
    let root_id = fl.resolve_root(deck, cfg);
    let root_name = root_id.and_then(|id| {
        (id != 0)
            .then(|| fl.by_id.get(&id).and_then(|sc| sc.subcircuit.clone()))
            .flatten()
    });
    if let Some(id) = root_id {
        fl.expand_from(id);
    }
    if !fl.visited_scopes.contains(&0) {
        fl.emitter.push_unvisited_malformed(&deck.top);
    }
    for sc in &deck.subckts {
        if !fl.visited_scopes.contains(&sc.id) {
            fl.emitter.push_unvisited_malformed(sc);
        }
    }
    fl.violations.sort();
    fl.violations.dedup();
    let stats = HierStats {
        root: root_name,
        defined_subcircuits: fl.by_scope_name.len(),
        expanded_instances: fl.expanded_instances,
        max_depth_reached: fl.max_depth_reached,
        flattened_devices: fl.emitter.flattened_devices,
        flattened_transistors: 0,
        flattened_nodes: 0,
        aborted_by_limit: fl.emitter.aborted_by_limit,
    };
    FlattenOutcome {
        flat: fl.emitter.flat,
        node_cone_alias: fl.emitter.node_cone_alias,
        stats,
        violations: fl.violations,
    }
}
