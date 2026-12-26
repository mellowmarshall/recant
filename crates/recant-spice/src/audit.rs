#![doc = "Pure-Rust deterministic SPICE subcircuit and deck structural audit for 2LAL/S2LAL."]

use std::collections::{BTreeMap, BTreeSet};

use crate::asap7::Flavor;
use crate::audit_balance::check_dual_rail_balance;
use crate::audit_checks::{
    RailKind, ResolvedFet, build_zero_ohm_map, check_active_voltage_kvl, check_floating_nodes,
    collect_canonical_node_stats, collect_raw_nodes, rail_kind, uf_find, uf_union,
};
use crate::audit_parse::{ParsedCircuit, parse_deck};
use crate::audit_pdk::{check_fet_bounds, validate_pdk_rules};
use crate::lal2::Family;
use crate::s2lal::Cell;
use crate::s2lal_bench::Deck;
use crate::s2lal_gates::Netlist;

#[doc = "Target PDK transistor geometry and model rules (default: ASAP7 7 nm FinFET)."]
#[derive(Debug, Clone, PartialEq)]
pub struct PdkRules {
    #[doc = "Human-readable PDK identifier."]
    pub name: String,
    #[doc = "Minimum legal gate length `L` in meters."]
    pub min_l_m: f64,
    #[doc = "Maximum legal gate length `L` in meters."]
    pub max_l_m: f64,
    #[doc = "Effective channel width per fin in meters."]
    pub width_per_fin_m: f64,
    #[doc = "Minimum legal fin count `nfin`."]
    pub min_nfin: u32,
    #[doc = "Maximum legal fin count `nfin`."]
    pub max_nfin: u32,
    #[doc = "Minimum legal transistor width `W` in meters."]
    pub min_w_m: f64,
    #[doc = "Maximum legal transistor width `W` in meters."]
    pub max_w_m: f64,
    #[doc = "Relative tolerance for floating-point dimension comparisons."]
    pub rel_tol: f64,
    #[doc = "Allowed lowercase MOSFET/FinFET model names."]
    pub allowed_models: Vec<String>,
}

impl PdkRules {
    #[doc = "ASAP7 7 nm FinFET rules (`L = 20 nm`, `27 nm/fin`, `nfin in 1..=12`)."]
    pub fn asap7() -> PdkRules {
        let mut allowed_models = Vec::new();
        for flavor in Flavor::ALL {
            let (nm, pm) = flavor.models();
            allowed_models.push(nm);
            allowed_models.push(pm);
        }
        let width_per_fin_m = 27e-9;
        let min_nfin = 1;
        let max_nfin = 12;
        PdkRules {
            name: "ASAP7".to_string(),
            min_l_m: 20e-9,
            max_l_m: 20e-9,
            width_per_fin_m,
            min_nfin,
            max_nfin,
            min_w_m: min_nfin as f64 * width_per_fin_m,
            max_w_m: max_nfin as f64 * width_per_fin_m,
            rel_tol: 1e-6,
            allowed_models,
        }
    }
}

#[doc = "Dual-rail symmetry enforcement policy."]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalancePolicy {
    #[doc = "Require exact transistor and sizing match between true and complement rails."]
    Strict,
    #[doc = "Allow up to `delta` FET difference between symbol 0 and symbol 1 cones (e.g. De Morgan AND/OR) while keeping exact S2LAL hat/cup and sizing symmetry."]
    AllowDeMorganDelta(usize),
    #[doc = "Skip dual-rail balance checks (e.g. single-rail CMOS cells)."]
    Disabled,
}

#[doc = "Configuration for [`audit_spice`], [`audit_netlist`], and [`audit_deck`]."]
#[derive(Debug, Clone, PartialEq)]
pub struct AuditConfig {
    #[doc = "PDK transistor dimension and model rules."]
    pub pdk: PdkRules,
    #[doc = "Explicit logic family, or `None` to infer from `*c` rails."]
    pub family: Option<Family>,
    #[doc = "Dual-rail structural balance policy."]
    pub balance: BalancePolicy,
    #[doc = "Whether to enforce NMOS body on ground and PMOS body on VDD."]
    pub check_body_ties: bool,
}

impl AuditConfig {
    #[doc = "Strict ASAP7 2LAL audit configuration."]
    pub fn asap7_lal2() -> AuditConfig {
        AuditConfig {
            pdk: PdkRules::asap7(),
            family: Some(Family::Lal2),
            balance: BalancePolicy::Strict,
            check_body_ties: true,
        }
    }

    #[doc = "Strict ASAP7 S2LAL quad-rail audit configuration."]
    pub fn asap7_s2lal() -> AuditConfig {
        AuditConfig {
            pdk: PdkRules::asap7(),
            family: Some(Family::S2lal),
            balance: BalancePolicy::Strict,
            check_body_ties: true,
        }
    }

    #[doc = "Cell-aware ASAP7 audit configuration accounting for De Morgan AND/OR topology."]
    pub fn for_cell(family: Family, cell: Cell) -> AuditConfig {
        let balance = match (family, cell) {
            (Family::Lal2, Cell::And | Cell::Or) => BalancePolicy::AllowDeMorganDelta(1),
            (Family::S2lal, Cell::And | Cell::Or) => BalancePolicy::AllowDeMorganDelta(2),
            _ => BalancePolicy::Strict,
        };
        AuditConfig {
            pdk: PdkRules::asap7(),
            family: Some(family),
            balance,
            check_body_ties: true,
        }
    }
}

#[doc = "Classification of a deterministic SPICE structural audit violation."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ViolationKind {
    #[doc = "Floating, single-connection, cap-masked, or undriven internal node."]
    FloatingNode,
    #[doc = "Shorted supply/clock/clamp rails or conflicting voltage sources."]
    ShortedRails,
    #[doc = "Degenerate transistor with shorted drain and source (`d == s`)."]
    DegenerateTransistor,
    #[doc = "Invalid transistor bulk/body rail connection."]
    InvalidBodyTie,
    #[doc = "Unmatched true/complement or quad-rail transistor counts."]
    DualRailImbalance,
    #[doc = "Asymmetric device sizing across dual-rail cones or complementary T-gates."]
    SizingAsymmetry,
    #[doc = "Transistor length, width, fin count, or model violates PDK bounds."]
    DeviceBounds,
    #[doc = "Malformed SPICE element line or unparseable parameter."]
    MalformedElement,
}

#[doc = "A single deterministic audit violation."]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Violation {
    #[doc = "Category of structural violation."]
    pub kind: ViolationKind,
    #[doc = "Node, instance, or dual-rail signal base associated with the violation."]
    pub subject: String,
    #[doc = "Human-readable explanation of the violation."]
    pub detail: String,
}

#[doc = "Per-signal dual-rail balance summary."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DualRailBalance {
    #[doc = "Signal base name (prefix before `<0|1><h|c>`)."]
    pub base: String,
    #[doc = "Transistors touching symbol 0 (`<base>0*`) channel nodes."]
    pub symbol0_fets: usize,
    #[doc = "Transistors touching symbol 1 (`<base>1*`) channel nodes."]
    pub symbol1_fets: usize,
    #[doc = "NMOS count on symbol 0."]
    pub symbol0_nmos: usize,
    #[doc = "PMOS count on symbol 0."]
    pub symbol0_pmos: usize,
    #[doc = "NMOS count on symbol 1."]
    pub symbol1_nmos: usize,
    #[doc = "PMOS count on symbol 1."]
    pub symbol1_pmos: usize,
    #[doc = "Total effective fin count across symbol 0 transistors."]
    pub symbol0_total_fins: u64,
    #[doc = "Total effective fin count across symbol 1 transistors."]
    pub symbol1_total_fins: u64,
    #[doc = "Whether active-high (`*h`) and active-low (`*c`) cones match when quad-rail."]
    pub quad_balanced: bool,
}

#[doc = "Deterministic structured report produced by [`audit_spice`]."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditReport {
    #[doc = "Audited `.subckt` name, if the input is a subcircuit definition."]
    pub subcircuit: Option<String>,
    #[doc = "Total parsed transistors."]
    pub transistor_count: usize,
    #[doc = "NMOS count."]
    pub nmos_count: usize,
    #[doc = "PMOS count."]
    pub pmos_count: usize,
    #[doc = "Total distinct circuit nodes."]
    pub node_count: usize,
    #[doc = "Per-signal dual-rail balance summaries in deterministic order."]
    pub dual_rail: Vec<DualRailBalance>,
    #[doc = "Sorted list of structural violations (empty when clean)."]
    pub violations: Vec<Violation>,
}

impl AuditReport {
    #[doc = "True when zero violations were found."]
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }

    #[doc = "Number of violations matching `kind`."]
    pub fn count_kind(&self, kind: ViolationKind) -> usize {
        self.violations.iter().filter(|v| v.kind == kind).count()
    }

    #[doc = "Return `Ok(self)` if clean, or a deterministic multi-line error summary."]
    pub fn into_result(self) -> Result<AuditReport, String> {
        if self.is_clean() {
            Ok(self)
        } else {
            let lines: Vec<String> = self
                .violations
                .iter()
                .map(|v| format!("{:?} [{}]: {}", v.kind, v.subject, v.detail))
                .collect();
            Err(lines.join("\n"))
        }
    }
}

struct ScopeOutcome {
    transistor_count: usize,
    nmos_count: usize,
    pmos_count: usize,
    node_count: usize,
    dual_rail: Vec<DualRailBalance>,
    violations: Vec<Violation>,
}

fn audit_scope(
    circuit: &ParsedCircuit,
    cfg: &AuditConfig,
    pdk_valid: bool,
    cone_aliases: &BTreeMap<String, String>,
    skip_incomplete_checks: bool,
) -> ScopeOutcome {
    let mut violations: Vec<Violation> = circuit
        .malformed
        .iter()
        .map(|(subject, detail)| Violation {
            kind: ViolationKind::MalformedElement,
            subject: subject.clone(),
            detail: detail.clone(),
        })
        .collect();
    let nodes = collect_raw_nodes(circuit);
    let index: BTreeMap<String, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), i))
        .collect();
    let ports: BTreeSet<String> = circuit.ports.iter().cloned().collect();
    let (mut always_uf, canon) =
        build_zero_ohm_map(circuit, &nodes, &index, &ports, &mut violations);
    let canon_ports: BTreeSet<String> = ports.iter().map(|p| canon[p].clone()).collect();
    let has_active_sources = check_active_voltage_kvl(circuit, &canon, &mut violations);
    let mut resolved = Vec::with_capacity(circuit.fets.len());
    let (mut nmos_count, mut pmos_count) = (0usize, 0usize);
    for f in &circuit.fets {
        let (is_nmos, l_pm, eff_fins) = check_fet_bounds(f, &cfg.pdk, pdk_valid, &mut violations);
        if is_nmos {
            nmos_count += 1;
        } else {
            pmos_count += 1;
        }
        let (cd, cg, cs, cb) = (&canon[&f.d], &canon[&f.g], &canon[&f.s], &canon[&f.b]);
        if cd == cs {
            violations.push(Violation {
                kind: ViolationKind::DegenerateTransistor,
                subject: f.name.clone(),
                detail: format!("transistor drain and source shorted to '{cd}'"),
            });
        }
        if let (Some(rd), Some(rs)) = (rail_kind(cd), rail_kind(cs))
            && rd != rs
        {
            violations.push(Violation {
                kind: ViolationKind::ShortedRails,
                subject: f.name.clone(),
                detail: format!(
                    "transistor channel connects rails {} and {}",
                    rd.label(),
                    rs.label()
                ),
            });
        }
        let always_on = (is_nmos && rail_kind(cg) == Some(RailKind::Vdd))
            || (!is_nmos && rail_kind(cg) == Some(RailKind::Vss));
        if always_on {
            uf_union(&mut always_uf, index[&f.d], index[&f.s]);
        }
        if cfg.check_body_ties {
            let want = if is_nmos {
                RailKind::Vss
            } else {
                RailKind::Vdd
            };
            if rail_kind(cb) != Some(want.clone()) {
                violations.push(Violation {
                    kind: ViolationKind::InvalidBodyTie,
                    subject: f.name.clone(),
                    detail: format!(
                        "{} body tied to '{}', expected {}",
                        if is_nmos { "NMOS" } else { "PMOS" },
                        cb,
                        want.label()
                    ),
                });
            }
        }
        resolved.push(ResolvedFet {
            d: cd.clone(),
            g: cg.clone(),
            s: cs.clone(),
            is_nmos,
            l_pm,
            eff_fins,
        });
    }
    let mut always_groups: BTreeMap<usize, BTreeSet<RailKind>> = BTreeMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(rk) = rail_kind(n) {
            always_groups
                .entry(uf_find(&mut always_uf, i))
                .or_default()
                .insert(rk);
        }
    }
    for rails in always_groups.values() {
        if rails.len() > 1 {
            let names: Vec<String> = rails.iter().map(RailKind::label).collect();
            let subj = names.join("+");
            if !violations
                .iter()
                .any(|v| v.kind == ViolationKind::ShortedRails && v.subject == subj)
            {
                violations.push(Violation {
                    kind: ViolationKind::ShortedRails,
                    subject: subj,
                    detail: format!(
                        "always-on conducting path shorts rails: {}",
                        names.join(", ")
                    ),
                });
            }
        }
    }
    let stats = collect_canonical_node_stats(circuit, &canon);
    if !skip_incomplete_checks {
        let check_gate_only = !canon_ports.is_empty() || has_active_sources;
        check_floating_nodes(&stats, &canon_ports, check_gate_only, &mut violations);
    }
    let dual_rail = if skip_incomplete_checks
        || cfg.balance == BalancePolicy::Disabled
        || resolved.is_empty()
    {
        Vec::new()
    } else {
        check_dual_rail_balance(&resolved, cfg, cone_aliases, &mut violations)
    };
    ScopeOutcome {
        transistor_count: resolved.len(),
        nmos_count,
        pmos_count,
        node_count: stats.len(),
        dual_rail,
        violations,
    }
}

#[doc = "Run the deterministic structural audit on a pre-parsed or flattened circuit scope."]
pub(crate) fn audit_parsed_circuit(
    circuit: &ParsedCircuit,
    cfg: &AuditConfig,
    cone_aliases: &BTreeMap<String, String>,
    skip_incomplete_checks: bool,
) -> AuditReport {
    let mut violations = Vec::new();
    let pdk_valid = validate_pdk_rules(&cfg.pdk, &mut violations);
    let out = audit_scope(
        circuit,
        cfg,
        pdk_valid,
        cone_aliases,
        skip_incomplete_checks,
    );
    violations.extend(out.violations);
    violations.sort();
    violations.dedup();
    AuditReport {
        subcircuit: circuit.subcircuit.clone(),
        transistor_count: out.transistor_count,
        nmos_count: out.nmos_count,
        pmos_count: out.pmos_count,
        node_count: out.node_count,
        dual_rail: out.dual_rail,
        violations,
    }
}

#[doc = "Run the deterministic structural audit on SPICE subcircuit or deck text."]
pub fn audit_spice(text: &str, cfg: &AuditConfig) -> AuditReport {
    let deck = parse_deck(text);
    let mut violations = Vec::new();
    let pdk_valid = validate_pdk_rules(&cfg.pdk, &mut violations);
    let mut scopes: Vec<&ParsedCircuit> = deck.subckts.iter().collect();
    let has_top = !deck.top.is_empty();
    if has_top || scopes.is_empty() {
        scopes.push(&deck.top);
    }
    let multi = scopes.len() > 1;
    let subcircuit = if has_top {
        None
    } else {
        deck.subckts.last().and_then(|s| s.subcircuit.clone())
    };
    let empty_aliases = BTreeMap::new();
    let (mut transistor_count, mut nmos_count, mut pmos_count, mut node_count) = (0, 0, 0, 0);
    let mut dual_rail = Vec::new();
    for sc in scopes {
        let out = audit_scope(sc, cfg, pdk_valid, &empty_aliases, false);
        transistor_count += out.transistor_count;
        nmos_count += out.nmos_count;
        pmos_count += out.pmos_count;
        node_count += out.node_count;
        dual_rail.extend(out.dual_rail);
        for mut v in out.violations {
            if multi && let Some(name) = &sc.subcircuit {
                v.subject = format!("{name}::{}", v.subject);
            }
            violations.push(v);
        }
    }
    violations.sort();
    violations.dedup();
    AuditReport {
        subcircuit,
        transistor_count,
        nmos_count,
        pmos_count,
        node_count,
        dual_rail,
        violations,
    }
}

#[doc = "Audit a constructed [`Netlist`], inheriting its logic family if `cfg.family` is `None`."]
pub fn audit_netlist(netlist: &Netlist, cfg: &AuditConfig) -> AuditReport {
    if cfg.family.is_some() {
        audit_spice(netlist.text(), cfg)
    } else {
        let mut derived = cfg.clone();
        derived.family = Some(netlist.family());
        audit_spice(netlist.text(), &derived)
    }
}

#[doc = "Audit a full [`Deck`] emitted by [`crate::s2lal_bench`]."]
pub fn audit_deck(deck: &Deck, cfg: &AuditConfig) -> AuditReport {
    if cfg.family.is_some() {
        audit_spice(&deck.text, cfg)
    } else {
        let mut derived = cfg.clone();
        derived.family = Some(deck.netlist.family());
        audit_spice(&deck.text, &derived)
    }
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
