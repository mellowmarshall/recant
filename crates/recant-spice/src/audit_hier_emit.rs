#![doc = "Node scoping, dual-rail cone aliasing, and bounded primitive emission backing [`crate::audit_hier_flatten`]."]

use std::collections::{BTreeMap, BTreeSet};

use crate::audit_balance::{has_direct_rail_tag, is_rail_tagged};
use crate::audit_hier::{HierLimits, HierViolation, HierViolationKind};
use crate::audit_parse::{ParsedCircuit, ParsedFet, ParsedPassive, ParsedResistor, ParsedVoltage};

pub(crate) struct FlatEmitter {
    limits: HierLimits,
    globals: BTreeSet<String>,
    pub(crate) flat: ParsedCircuit,
    pub(crate) node_cone_alias: BTreeMap<String, String>,
    pub(crate) flattened_devices: usize,
    pub(crate) aborted_by_limit: bool,
}

impl FlatEmitter {
    pub(crate) fn new(limits: HierLimits, globals: BTreeSet<String>) -> FlatEmitter {
        FlatEmitter {
            limits,
            globals,
            flat: ParsedCircuit::default(),
            node_cone_alias: BTreeMap::new(),
            flattened_devices: 0,
            aborted_by_limit: false,
        }
    }

    pub(crate) fn map_node(
        &mut self,
        local: &str,
        inst_path: &str,
        port_map: &BTreeMap<String, String>,
    ) -> String {
        if inst_path.is_empty() {
            return local.to_string();
        }
        if let Some(bound) = port_map.get(local) {
            return bound.clone();
        }
        if self.globals.contains(local) {
            return local.to_string();
        }
        let flat_node = format!("{inst_path}.{local}");
        self.record_cone_alias(local, &flat_node, port_map);
        flat_node
    }

    fn resolve_cone_target(&self, node: &str) -> String {
        let mut cur = node;
        for _ in 0..self.node_cone_alias.len() {
            match self.node_cone_alias.get(cur) {
                Some(next) if next != cur => cur = next.as_str(),
                _ => break,
            }
        }
        cur.to_string()
    }

    fn record_cone_alias(
        &mut self,
        local: &str,
        flat_node: &str,
        port_map: &BTreeMap<String, String>,
    ) {
        if has_direct_rail_tag(local) {
            return;
        }
        for (idx, _) in local.rmatch_indices('_') {
            let stem = &local[..idx];
            if let Some(actual) = port_map.get(stem)
                && is_rail_tagged(stem)
            {
                let target = self.resolve_cone_target(actual);
                self.node_cone_alias.insert(flat_node.to_string(), target);
                break;
            }
            if has_direct_rail_tag(stem) {
                break;
            }
        }
    }

    fn scope_name(name: &str, inst_path: &str) -> String {
        if inst_path.is_empty() {
            name.to_string()
        } else {
            format!("{inst_path}.{name}")
        }
    }

    fn admit_device(&mut self, inst_path: &str, violations: &mut Vec<HierViolation>) -> bool {
        if self.flattened_devices >= self.limits.max_flattened_devices {
            self.aborted_by_limit = true;
            let path = if inst_path.is_empty() {
                "<top>".to_string()
            } else {
                inst_path.to_string()
            };
            violations.push(HierViolation {
                kind: HierViolationKind::DeviceLimitExceeded,
                path,
                detail: format!(
                    "flattened device count exceeded max_flattened_devices ({})",
                    self.limits.max_flattened_devices
                ),
            });
            return false;
        }
        self.flattened_devices += 1;
        true
    }

    pub(crate) fn emit_primitives(
        &mut self,
        sc: &ParsedCircuit,
        inst_path: &str,
        port_map: &BTreeMap<String, String>,
        violations: &mut Vec<HierViolation>,
    ) -> bool {
        for (subj, detail) in &sc.malformed {
            self.flat
                .malformed
                .push((Self::scope_name(subj, inst_path), detail.clone()));
        }
        for f in &sc.fets {
            if !self.admit_device(inst_path, violations) {
                return false;
            }
            let d = self.map_node(&f.d, inst_path, port_map);
            let g = self.map_node(&f.g, inst_path, port_map);
            let s = self.map_node(&f.s, inst_path, port_map);
            let b = self.map_node(&f.b, inst_path, port_map);
            self.flat.fets.push(ParsedFet {
                name: Self::scope_name(&f.name, inst_path),
                d,
                g,
                s,
                b,
                model: f.model.clone(),
                l_m: f.l_m,
                w_m: f.w_m,
                nfin: f.nfin,
                param_errors: f.param_errors.clone(),
            });
        }
        for v in &sc.voltages {
            if !self.admit_device(inst_path, violations) {
                return false;
            }
            let pos = self.map_node(&v.pos, inst_path, port_map);
            let neg = self.map_node(&v.neg, inst_path, port_map);
            self.flat.voltages.push(ParsedVoltage {
                name: Self::scope_name(&v.name, inst_path),
                pos,
                neg,
                is_zero_dc: v.is_zero_dc,
            });
        }
        for r in &sc.resistors {
            if !self.admit_device(inst_path, violations) {
                return false;
            }
            let a = self.map_node(&r.a, inst_path, port_map);
            let b = self.map_node(&r.b, inst_path, port_map);
            self.flat
                .resistors
                .push(ParsedResistor { a, b, ohms: r.ohms });
        }
        for c in &sc.capacitors {
            if !self.admit_device(inst_path, violations) {
                return false;
            }
            let a = self.map_node(&c.a, inst_path, port_map);
            let b = self.map_node(&c.b, inst_path, port_map);
            self.flat.capacitors.push(ParsedPassive { a, b });
        }
        for l in &sc.inductors {
            if !self.admit_device(inst_path, violations) {
                return false;
            }
            let a = self.map_node(&l.a, inst_path, port_map);
            let b = self.map_node(&l.b, inst_path, port_map);
            self.flat.inductors.push(ParsedPassive { a, b });
        }
        true
    }

    pub(crate) fn push_unvisited_malformed(&mut self, sc: &ParsedCircuit) {
        for (subj, detail) in &sc.malformed {
            let tagged = match &sc.subcircuit {
                Some(name) if !subj.eq_ignore_ascii_case(name) => format!("{name}::{subj}"),
                Some(name) => name.clone(),
                None => subj.clone(),
            };
            self.flat.malformed.push((tagged, detail.clone()));
        }
    }
}
