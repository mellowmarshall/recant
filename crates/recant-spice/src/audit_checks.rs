#![doc = "Internal rail, KVL loop, zero-ohm alias, and floating-node checks backing [`crate::audit`]."]

use std::collections::{BTreeMap, BTreeSet};

use crate::audit::{Violation, ViolationKind};
use crate::audit_parse::ParsedCircuit;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RailKind {
    Vss,
    Vdd,
    Clock(u32),
    Clamp(u32),
    NamedClock(String),
}

impl RailKind {
    pub(crate) fn label(&self) -> String {
        match self {
            RailKind::Vss => "vss/0".to_string(),
            RailKind::Vdd => "vdd".to_string(),
            RailKind::Clock(n) => format!("ph{n}"),
            RailKind::Clamp(n) => format!("cl{n}"),
            RailKind::NamedClock(s) => s.clone(),
        }
    }
}

pub(crate) fn rail_kind(node: &str) -> Option<RailKind> {
    if matches!(node, "0" | "gnd" | "vss") {
        return Some(RailKind::Vss);
    }
    if node == "vdd" {
        return Some(RailKind::Vdd);
    }
    if let Some(rest) = node.strip_prefix("phi").or_else(|| node.strip_prefix("ph"))
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return rest.parse::<u32>().ok().map(RailKind::Clock);
    }
    if let Some(rest) = node.strip_prefix("cl")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return rest.parse::<u32>().ok().map(RailKind::Clamp);
    }
    if node == "clk" {
        return Some(RailKind::NamedClock(node.to_string()));
    }
    if let Some(rest) = node.strip_prefix("clk")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(RailKind::NamedClock(node.to_string()));
    }
    None
}

fn is_meter_node(node: &str) -> bool {
    let leaf = node.rsplit('.').next().unwrap_or(node);
    if leaf.starts_with("ml") && leaf.len() > 2 {
        return true;
    }
    let Some(rest) = leaf.strip_prefix('m') else {
        return false;
    };
    let bytes = rest.as_bytes();
    bytes.len() >= 2
        && matches!(bytes[bytes.len() - 1], b'd' | b'g' | b's' | b'b')
        && bytes[..bytes.len() - 1].iter().all(|b| b.is_ascii_digit())
}

pub(crate) fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

pub(crate) fn uf_union(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (uf_find(parent, a), uf_find(parent, b));
    if ra != rb {
        parent[ra] = rb;
    }
}

pub(crate) fn collect_raw_nodes(circuit: &ParsedCircuit) -> Vec<String> {
    let mut set = BTreeSet::new();
    for p in &circuit.ports {
        set.insert(p.clone());
    }
    for f in &circuit.fets {
        for n in [&f.d, &f.g, &f.s, &f.b] {
            set.insert(n.clone());
        }
    }
    for v in &circuit.voltages {
        set.insert(v.pos.clone());
        set.insert(v.neg.clone());
    }
    for r in &circuit.resistors {
        set.insert(r.a.clone());
        set.insert(r.b.clone());
    }
    for c in &circuit.capacitors {
        set.insert(c.a.clone());
        set.insert(c.b.clone());
    }
    for l in &circuit.inductors {
        set.insert(l.a.clone());
        set.insert(l.b.clone());
    }
    for x in &circuit.subckt_calls {
        for n in &x.nodes {
            set.insert(n.clone());
        }
    }
    set.into_iter().collect()
}

#[derive(Default)]
pub(crate) struct NodeStats {
    pub(crate) total_deg: usize,
    pub(crate) non_cap_deg: usize,
    pub(crate) non_body_deg: usize,
    pub(crate) fet_deg: usize,
    pub(crate) has_channel_or_passive: bool,
    pub(crate) has_active_v_or_subckt: bool,
}

pub(crate) fn collect_canonical_node_stats(
    circuit: &ParsedCircuit,
    canon: &BTreeMap<String, String>,
) -> BTreeMap<String, NodeStats> {
    let mut stats: BTreeMap<String, NodeStats> = BTreeMap::new();
    for rep in canon.values() {
        stats.entry(rep.clone()).or_default();
    }
    for f in &circuit.fets {
        for (idx, n) in [&f.d, &f.g, &f.s, &f.b].into_iter().enumerate() {
            let e = stats.entry(canon[n].clone()).or_default();
            e.total_deg += 1;
            e.non_cap_deg += 1;
            e.fet_deg += 1;
            if idx != 3 {
                e.non_body_deg += 1;
            }
            if idx == 0 || idx == 2 {
                e.has_channel_or_passive = true;
            }
        }
    }
    for v in &circuit.voltages {
        if v.is_zero_dc {
            continue;
        }
        for n in [&v.pos, &v.neg] {
            let e = stats.entry(canon[n].clone()).or_default();
            e.total_deg += 1;
            e.non_cap_deg += 1;
            e.non_body_deg += 1;
            e.has_channel_or_passive = true;
            e.has_active_v_or_subckt = true;
        }
    }
    for r in &circuit.resistors {
        if r.ohms.is_some_and(|val| val.abs() <= 1e-3) {
            continue;
        }
        for n in [&r.a, &r.b] {
            let e = stats.entry(canon[n].clone()).or_default();
            e.total_deg += 1;
            e.non_cap_deg += 1;
            e.non_body_deg += 1;
            e.has_channel_or_passive = true;
        }
    }
    for l in &circuit.inductors {
        for n in [&l.a, &l.b] {
            let e = stats.entry(canon[n].clone()).or_default();
            e.total_deg += 1;
            e.non_cap_deg += 1;
            e.non_body_deg += 1;
            e.has_channel_or_passive = true;
        }
    }
    for c in &circuit.capacitors {
        for n in [&c.a, &c.b] {
            let e = stats.entry(canon[n].clone()).or_default();
            e.total_deg += 1;
            e.non_body_deg += 1;
        }
    }
    for x in &circuit.subckt_calls {
        for n in &x.nodes {
            let e = stats.entry(canon[n].clone()).or_default();
            e.total_deg += 1;
            e.non_cap_deg += 1;
            e.non_body_deg += 1;
            e.has_channel_or_passive = true;
            e.has_active_v_or_subckt = true;
        }
    }
    stats
}

pub(crate) struct ResolvedFet {
    pub(crate) d: String,
    pub(crate) g: String,
    pub(crate) s: String,
    pub(crate) is_nmos: bool,
    pub(crate) l_pm: i64,
    pub(crate) eff_fins: u32,
}

pub(crate) fn build_zero_ohm_map(
    circuit: &ParsedCircuit,
    nodes: &[String],
    index: &BTreeMap<String, usize>,
    ports: &BTreeSet<String>,
    violations: &mut Vec<Violation>,
) -> (Vec<usize>, BTreeMap<String, String>) {
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    for v in &circuit.voltages {
        if v.is_zero_dc {
            uf_union(&mut parent, index[&v.pos], index[&v.neg]);
        }
    }
    for r in &circuit.resistors {
        if r.ohms.is_some_and(|val| val.abs() <= 1e-3) {
            uf_union(&mut parent, index[&r.a], index[&r.b]);
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..nodes.len() {
        groups.entry(uf_find(&mut parent, i)).or_default().push(i);
    }
    let mut canon = BTreeMap::new();
    for members in groups.values() {
        let mut rails: BTreeSet<RailKind> = BTreeSet::new();
        for &m in members {
            if let Some(rk) = rail_kind(&nodes[m]) {
                rails.insert(rk);
            }
        }
        if rails.len() > 1 {
            let names: Vec<String> = rails.iter().map(RailKind::label).collect();
            violations.push(Violation {
                kind: ViolationKind::ShortedRails,
                subject: names.join("+"),
                detail: format!("zero-ohm connection shorts rails: {}", names.join(", ")),
            });
        }
        let rep_idx = members
            .iter()
            .copied()
            .min_by_key(|&m| {
                let name = &nodes[m];
                let rank = if rail_kind(name).is_some() {
                    0u8
                } else if ports.contains(name) {
                    1u8
                } else if !is_meter_node(name) {
                    2u8
                } else {
                    3u8
                };
                (rank, name.len(), name.as_str())
            })
            .unwrap_or(members[0]);
        let rep = nodes[rep_idx].clone();
        for &m in members {
            canon.insert(nodes[m].clone(), rep.clone());
        }
    }
    (parent, canon)
}

pub(crate) fn check_active_voltage_kvl(
    circuit: &ParsedCircuit,
    canon: &BTreeMap<String, String>,
    violations: &mut Vec<Violation>,
) -> bool {
    let mut c_nodes: BTreeMap<String, usize> = BTreeMap::new();
    for rep in canon.values() {
        let next = c_nodes.len();
        c_nodes.entry(rep.clone()).or_insert(next);
    }
    let mut kvl_uf: Vec<usize> = (0..c_nodes.len()).collect();
    let mut has_active_sources = false;
    for v in &circuit.voltages {
        if v.is_zero_dc {
            continue;
        }
        has_active_sources = true;
        let (a, b) = (&canon[&v.pos], &canon[&v.neg]);
        if a == b {
            violations.push(Violation {
                kind: ViolationKind::ShortedRails,
                subject: v.name.clone(),
                detail: format!("active voltage source shorts node '{a}' to itself"),
            });
            continue;
        }
        let (ia, ib) = (c_nodes[a], c_nodes[b]);
        if uf_find(&mut kvl_uf, ia) == uf_find(&mut kvl_uf, ib) {
            violations.push(Violation {
                kind: ViolationKind::ShortedRails,
                subject: v.name.clone(),
                detail: format!("active voltage source closes KVL loop between '{a}' and '{b}'"),
            });
        } else {
            uf_union(&mut kvl_uf, ia, ib);
        }
    }
    has_active_sources
}

pub(crate) fn check_floating_nodes(
    stats: &BTreeMap<String, NodeStats>,
    canon_ports: &BTreeSet<String>,
    check_gate_only: bool,
    violations: &mut Vec<Violation>,
) {
    for (node, st) in stats {
        if rail_kind(node).is_some() || canon_ports.contains(node) {
            continue;
        }
        if st.total_deg == 0 {
            violations.push(Violation {
                kind: ViolationKind::FloatingNode,
                subject: node.clone(),
                detail: "isolated internal node with zero active connections".to_string(),
            });
        } else if st.non_body_deg == 0 {
            violations.push(Violation {
                kind: ViolationKind::FloatingNode,
                subject: node.clone(),
                detail: "internal node connected only to transistor body terminals".to_string(),
            });
        } else if !st.has_active_v_or_subckt && st.total_deg < 2 {
            violations.push(Violation {
                kind: ViolationKind::FloatingNode,
                subject: node.clone(),
                detail: format!("single-connection internal node (degree {})", st.total_deg),
            });
        } else if !st.has_active_v_or_subckt
            && (st.non_cap_deg == 0 || (st.non_cap_deg < 2 && st.fet_deg > 0))
        {
            violations.push(Violation {
                kind: ViolationKind::FloatingNode,
                subject: node.clone(),
                detail: format!(
                    "floating internal node with only {} non-capacitive connection",
                    st.non_cap_deg
                ),
            });
        } else if check_gate_only && !st.has_channel_or_passive {
            violations.push(Violation {
                kind: ViolationKind::FloatingNode,
                subject: node.clone(),
                detail: "undriven internal gate-only node".to_string(),
            });
        }
    }
}
