#![doc = "Hierarchical `.SUBCKT` / `X...` 2LAL/S2LAL SPICE resolution, bounded flattening, and structural audit."]

use std::collections::BTreeSet;

use crate::audit::{AuditConfig, AuditReport, ViolationKind, audit_parsed_circuit};
use crate::audit_hier_flatten::flatten_deck;
use crate::audit_parse::parse_deck;

#[doc = "Bounded expansion caps preventing stack overflow or OOM during hierarchical flattening."]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HierLimits {
    #[doc = "Maximum `.SUBCKT` instantiation nesting depth (root is depth 0)."]
    pub max_depth: usize,
    #[doc = "Maximum total expanded `X...` subcircuit instances."]
    pub max_instances: usize,
    #[doc = "Maximum total flattened primitive devices (FETs, sources, passives)."]
    pub max_flattened_devices: usize,
}

impl Default for HierLimits {
    fn default() -> HierLimits {
        HierLimits {
            max_depth: 32,
            max_instances: 4096,
            max_flattened_devices: 65_536,
        }
    }
}

impl HierLimits {
    #[doc = "Validate that all flattening caps are strictly positive."]
    pub fn validate(&self) -> Result<(), String> {
        if self.max_depth == 0 {
            return Err("max_depth must be >= 1".to_string());
        }
        if self.max_instances == 0 {
            return Err("max_instances must be >= 1".to_string());
        }
        if self.max_flattened_devices == 0 {
            return Err("max_flattened_devices must be >= 1".to_string());
        }
        Ok(())
    }
}

#[doc = "Configuration for [`audit_hierarchical`]."]
#[derive(Debug, Clone, PartialEq)]
pub struct HierConfig {
    #[doc = "Flat structural, PDK, and dual-rail audit rules applied to the flattened deck."]
    pub audit: AuditConfig,
    #[doc = "Bounded depth, instance, and device caps for flattening."]
    pub limits: HierLimits,
    #[doc = "Optional explicit top-level `.SUBCKT` name to elaborate; `None` auto-selects top-level body or root `.SUBCKT`."]
    pub root_subckt: Option<String>,
    #[doc = "Lowercase global rail node names kept shared across subcircuit boundaries when not shadowed by a formal port."]
    pub global_rails: BTreeSet<String>,
}

impl HierConfig {
    #[doc = "Default global rail set (`0`, `gnd`, `vdd`, `vss`, `ph0..ph7`, `phi0..phi7`, `cl0..cl7`)."]
    pub fn default_global_rails() -> BTreeSet<String> {
        let mut rails: BTreeSet<String> = ["0", "gnd", "vdd", "vss"]
            .into_iter()
            .map(String::from)
            .collect();
        for idx in 0..8usize {
            rails.insert(format!("ph{idx}"));
            rails.insert(format!("phi{idx}"));
            rails.insert(format!("cl{idx}"));
        }
        rails
    }

    #[doc = "Build a hierarchical config wrapping `audit` with default limits and global rails."]
    pub fn for_audit(audit: AuditConfig) -> HierConfig {
        HierConfig {
            audit,
            limits: HierLimits::default(),
            root_subckt: None,
            global_rails: HierConfig::default_global_rails(),
        }
    }

    #[doc = "Strict ASAP7 2LAL hierarchical audit configuration."]
    pub fn asap7_lal2() -> HierConfig {
        HierConfig::for_audit(AuditConfig::asap7_lal2())
    }

    #[doc = "Strict ASAP7 S2LAL quad-rail hierarchical audit configuration."]
    pub fn asap7_s2lal() -> HierConfig {
        HierConfig::for_audit(AuditConfig::asap7_s2lal())
    }

    #[doc = "Return a copy with custom bounded flattening limits."]
    pub fn with_limits(mut self, limits: HierLimits) -> HierConfig {
        self.limits = limits;
        self
    }

    #[doc = "Return a copy elaborating a specific root `.SUBCKT` name."]
    pub fn with_root(mut self, root: impl Into<String>) -> HierConfig {
        self.root_subckt = Some(root.into());
        self
    }
}

#[doc = "Classification of a hierarchical `.SUBCKT` / `X...` resolution or flattening violation."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HierViolationKind {
    #[doc = "An `X...` instance references an undefined `.SUBCKT` target."]
    UndefinedSubcircuit,
    #[doc = "Two `.SUBCKT` definitions share the same case-insensitive name in one lexical scope."]
    DuplicateSubcircuit,
    #[doc = "Two `X...` instances share the same case-insensitive name in one scope."]
    DuplicateInstance,
    #[doc = "An `X...` instance passes a different port count than the target `.SUBCKT` declares."]
    PortArityMismatch,
    #[doc = "Direct or mutual recursive subcircuit instantiation cycle (`A -> ... -> A`)."]
    RecursionCycle,
    #[doc = "Instantiation depth exceeded [`HierLimits::max_depth`]."]
    DepthLimitExceeded,
    #[doc = "Expanded instance count exceeded [`HierLimits::max_instances`]."]
    InstanceLimitExceeded,
    #[doc = "Flattened primitive device count exceeded [`HierLimits::max_flattened_devices`]."]
    DeviceLimitExceeded,
    #[doc = "Configured [`HierConfig::root_subckt`] was not found in the deck."]
    MissingRootSubcircuit,
    #[doc = "Configured [`HierLimits`] contained a zero bound."]
    InvalidLimits,
}

#[doc = "A single deterministic hierarchical resolution or flattening violation."]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HierViolation {
    #[doc = "Category of hierarchical violation."]
    pub kind: HierViolationKind,
    #[doc = "Hierarchical instance path or subcircuit name where the violation occurred."]
    pub path: String,
    #[doc = "Human-readable explanation of the violation."]
    pub detail: String,
}

#[doc = "Summary statistics from hierarchical elaboration and flattening."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierStats {
    #[doc = "Elaborated root `.SUBCKT` name, or `None` when elaborating top-level deck elements."]
    pub root: Option<String>,
    #[doc = "Count of distinct `.SUBCKT` definitions parsed across the deck."]
    pub defined_subcircuits: usize,
    #[doc = "Total `X...` instances expanded during flattening."]
    pub expanded_instances: usize,
    #[doc = "Maximum subcircuit nesting depth reached (0 when no instances were expanded)."]
    pub max_depth_reached: usize,
    #[doc = "Total primitive devices emitted into the flattened circuit."]
    pub flattened_devices: usize,
    #[doc = "Total flattened MOSFET/FinFET transistors."]
    pub flattened_transistors: usize,
    #[doc = "Total canonical circuit nodes after flattening."]
    pub flattened_nodes: usize,
    #[doc = "Whether flattening stopped early because a bounded limit was reached."]
    pub aborted_by_limit: bool,
}

#[doc = "Combined deterministic report from [`audit_hierarchical`]."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierAuditReport {
    #[doc = "Elaboration and flattening statistics."]
    pub stats: HierStats,
    #[doc = "Sorted hierarchical resolution, cycle, arity, duplicate, and limit violations."]
    pub hierarchy_violations: Vec<HierViolation>,
    #[doc = "Full flat structural, metering, clock-phase, PDK, and dual-rail report on the flattened deck."]
    pub flat_report: AuditReport,
}

impl HierAuditReport {
    #[doc = "True when both hierarchy checks and flattened structural checks have zero violations."]
    pub fn is_clean(&self) -> bool {
        self.hierarchy_violations.is_empty() && self.flat_report.is_clean()
    }

    #[doc = "Combined count of hierarchy violations and flat structural violations."]
    pub fn total_violations(&self) -> usize {
        self.hierarchy_violations.len() + self.flat_report.violations.len()
    }

    #[doc = "Number of hierarchy violations matching `kind`."]
    pub fn count_hier_kind(&self, kind: HierViolationKind) -> usize {
        self.hierarchy_violations
            .iter()
            .filter(|v| v.kind == kind)
            .count()
    }

    #[doc = "Number of flattened structural violations matching `kind`."]
    pub fn count_flat_kind(&self, kind: ViolationKind) -> usize {
        self.flat_report.count_kind(kind)
    }

    #[doc = "Return `Ok(self)` if clean, or a deterministic multi-line error summary."]
    pub fn into_result(self) -> Result<HierAuditReport, String> {
        if self.is_clean() {
            Ok(self)
        } else {
            let mut lines: Vec<String> = self
                .hierarchy_violations
                .iter()
                .map(|v| format!("Hier::{:?} [{}]: {}", v.kind, v.path, v.detail))
                .collect();
            lines.extend(
                self.flat_report
                    .violations
                    .iter()
                    .map(|v| format!("Flat::{:?} [{}]: {}", v.kind, v.subject, v.detail)),
            );
            Err(lines.join("\n"))
        }
    }
}

#[doc = "Parse, resolve, flatten with bounded limits, and run full structural/dual-rail audit on a hierarchical SPICE deck."]
pub fn audit_hierarchical(text: &str, cfg: &HierConfig) -> HierAuditReport {
    let deck = parse_deck(text);
    let outcome = flatten_deck(&deck, cfg);
    let flat_report = audit_parsed_circuit(
        &outcome.flat,
        &cfg.audit,
        &outcome.node_cone_alias,
        outcome.stats.aborted_by_limit,
    );
    let mut stats = outcome.stats;
    stats.flattened_transistors = flat_report.transistor_count;
    stats.flattened_nodes = flat_report.node_count;
    HierAuditReport {
        stats,
        hierarchy_violations: outcome.violations,
        flat_report,
    }
}

#[cfg(test)]
#[path = "audit_hier_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "audit_hier_edge_tests.rs"]
mod edge_tests;
