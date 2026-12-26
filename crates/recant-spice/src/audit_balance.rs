#![doc = "Dual-rail structural balance and sizing symmetry checks for [`crate::audit`]."]

use std::collections::{BTreeMap, BTreeSet};

use crate::audit::{AuditConfig, BalancePolicy, DualRailBalance, Violation, ViolationKind};
use crate::audit_checks::{RailKind, ResolvedFet, rail_kind};
use crate::lal2::Family;

type SizeMultiset = BTreeMap<(i64, u32), usize>;
type ChannelSizes = BTreeMap<(String, String), (SizeMultiset, SizeMultiset)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RailPolarity {
    Hat,
    Cup,
}

fn parse_direct_leaf(leaf: &str) -> Option<(&str, u8, RailPolarity)> {
    let bytes = leaf.as_bytes();
    if bytes.len() < 3 {
        return None;
    }
    let kind = match bytes[bytes.len() - 1] {
        b'h' => RailPolarity::Hat,
        b'c' => RailPolarity::Cup,
        _ => return None,
    };
    let sym = match bytes[bytes.len() - 2] {
        b'0' => 0u8,
        b'1' => 1u8,
        _ => return None,
    };
    let base = &leaf[..bytes.len() - 2];
    (!base.is_empty()).then_some((base, sym, kind))
}

pub(crate) fn has_direct_rail_tag(node: &str) -> bool {
    if rail_kind(node).is_some() {
        return false;
    }
    let leaf = node.rsplit('.').next().unwrap_or(node);
    parse_direct_leaf(leaf).is_some()
}

pub(crate) fn is_rail_tagged(node: &str) -> bool {
    parse_rail_tag(node).is_some()
}

fn parse_rail_tag(node: &str) -> Option<(String, u8, RailPolarity)> {
    if rail_kind(node).is_some() {
        return None;
    }
    let (prefix, leaf) = match node.rsplit_once('.') {
        Some((p, l)) => (Some(p), l),
        None => (None, node),
    };
    let qualify = |(base, sym, kind): (&str, u8, RailPolarity)| {
        let full = match prefix {
            Some(p) => format!("{p}.{base}"),
            None => base.to_string(),
        };
        (full, sym, kind)
    };
    if let Some(tag) = parse_direct_leaf(leaf) {
        return Some(qualify(tag));
    }
    for (idx, _) in leaf.rmatch_indices('_') {
        if let Some(tag) = parse_direct_leaf(&leaf[..idx]) {
            return Some(qualify(tag));
        }
    }
    None
}

fn is_internal_tie_node(node: &str) -> bool {
    node.ends_with("_x") || node.ends_with("_y") || node.ends_with("_z") || node.ends_with("_w")
}

#[derive(Default)]
struct ConeStats {
    fets: usize,
    nmos: usize,
    pmos: usize,
    total_fins: u64,
    nmos_sizes: SizeMultiset,
    pmos_sizes: SizeMultiset,
}

impl ConeStats {
    fn add(&mut self, fet: &ResolvedFet) {
        self.fets += 1;
        self.total_fins += u64::from(fet.eff_fins);
        let key = (fet.l_pm, fet.eff_fins);
        if fet.is_nmos {
            self.nmos += 1;
            *self.nmos_sizes.entry(key).or_insert(0) += 1;
        } else {
            self.pmos += 1;
            *self.pmos_sizes.entry(key).or_insert(0) += 1;
        }
    }
}

fn merge_multisets(a: &SizeMultiset, b: &SizeMultiset) -> SizeMultiset {
    let mut out = a.clone();
    for (&k, &v) in b {
        *out.entry(k).or_insert(0) += v;
    }
    out
}

fn multiset_l1_delta(a: &SizeMultiset, b: &SizeMultiset) -> usize {
    let keys: BTreeSet<(i64, u32)> = a.keys().chain(b.keys()).copied().collect();
    keys.into_iter()
        .map(|k| {
            a.get(&k)
                .copied()
                .unwrap_or(0)
                .abs_diff(b.get(&k).copied().unwrap_or(0))
        })
        .sum()
}

pub(crate) fn check_dual_rail_balance(
    resolved: &[ResolvedFet],
    cfg: &AuditConfig,
    cone_aliases: &BTreeMap<String, String>,
    violations: &mut Vec<Violation>,
) -> Vec<DualRailBalance> {
    let mut ch: ChannelSizes = BTreeMap::new();
    for f in resolved {
        if matches!(rail_kind(&f.g), Some(RailKind::Clamp(_))) {
            continue;
        }
        let key = if f.d <= f.s {
            (f.d.clone(), f.s.clone())
        } else {
            (f.s.clone(), f.d.clone())
        };
        let entry = ch.entry(key).or_default();
        if f.is_nmos {
            *entry.0.entry((f.l_pm, f.eff_fins)).or_insert(0) += 1;
        } else {
            *entry.1.entry((f.l_pm, f.eff_fins)).or_insert(0) += 1;
        }
    }
    for ((a, b), (ns, ps)) in &ch {
        if ns.is_empty() || ps.is_empty() {
            continue;
        }
        let n_tot: usize = ns.values().sum();
        let p_tot: usize = ps.values().sum();
        let keys_match = ns.keys().eq(ps.keys());
        let tie_channel = is_internal_tie_node(a) || is_internal_tie_node(b);
        let counts_ok = if !tie_channel || n_tot == p_tot {
            ns == ps
        } else if n_tot > p_tot {
            ps.iter()
                .all(|(k, &pc)| ns.get(k).copied().unwrap_or(0) >= pc)
        } else {
            ns.iter()
                .all(|(k, &nc)| ps.get(k).copied().unwrap_or(0) >= nc)
        };
        if !keys_match || !counts_ok {
            violations.push(Violation {
                kind: ViolationKind::SizingAsymmetry,
                subject: format!("{a}--{b}"),
                detail: format!("complementary channel NMOS sizing {ns:?} != PMOS sizing {ps:?}"),
            });
        }
    }
    let mut cones: BTreeMap<String, [[ConeStats; 2]; 2]> = BTreeMap::new();
    let mut saw_cup = false;
    for f in resolved {
        let mut tags: BTreeSet<(String, u8, RailPolarity)> = BTreeSet::new();
        for node in [&f.d, &f.s] {
            let cone_node = cone_aliases.get(node).map_or(node.as_str(), String::as_str);
            if let Some(tag) = parse_rail_tag(cone_node) {
                saw_cup |= tag.2 == RailPolarity::Cup;
                tags.insert(tag);
            }
        }
        for (base, sym, pol) in tags {
            let p_idx = usize::from(pol == RailPolarity::Cup);
            cones.entry(base).or_default()[sym as usize][p_idx].add(f);
        }
    }
    let quad = cfg.family == Some(Family::S2lal) || (cfg.family.is_none() && saw_cup);
    let max_delta = match cfg.balance {
        BalancePolicy::Strict => Some(0usize),
        BalancePolicy::AllowDeMorganDelta(d) => Some(d),
        BalancePolicy::Disabled => None,
    };
    let mut summary = Vec::new();
    for (base, grid) in cones {
        let quad_balanced = check_quad_cone(&base, &grid, quad, max_delta, violations);
        summary.push(eval_symbol_balance(
            base,
            &grid,
            quad_balanced,
            max_delta,
            violations,
        ));
    }
    summary
}

fn check_quad_cone(
    base: &str,
    grid: &[[ConeStats; 2]; 2],
    quad: bool,
    max_delta: Option<usize>,
    violations: &mut Vec<Violation>,
) -> bool {
    if !quad {
        return true;
    }
    let mut ok = true;
    for (sym, pair) in grid.iter().enumerate() {
        let (hat, cup) = (&pair[0], &pair[1]);
        if hat.fets == 0 && cup.fets == 0 {
            continue;
        }
        let counts_ok = hat.fets == cup.fets && hat.nmos == cup.pmos && hat.pmos == cup.nmos;
        let sizes_ok = hat.total_fins == cup.total_fins
            && hat.nmos_sizes == cup.pmos_sizes
            && hat.pmos_sizes == cup.nmos_sizes;
        if !counts_ok {
            ok = false;
            if max_delta.is_some() {
                violations.push(Violation {
                    kind: ViolationKind::DualRailImbalance,
                    subject: format!("{base}{sym}"),
                    detail: format!(
                        "S2LAL quad-rail mismatch: hat=({}N/{}P) vs cup=({}N/{}P)",
                        hat.nmos, hat.pmos, cup.nmos, cup.pmos
                    ),
                });
            }
        } else if !sizes_ok && max_delta.is_some() {
            ok = false;
            violations.push(Violation {
                kind: ViolationKind::SizingAsymmetry,
                subject: format!("{base}{sym}"),
                detail: format!(
                    "S2LAL quad-rail sizing mismatch: hat fins={} vs cup fins={}",
                    hat.total_fins, cup.total_fins
                ),
            });
        }
    }
    ok
}

fn eval_symbol_balance(
    base: String,
    grid: &[[ConeStats; 2]; 2],
    quad_balanced: bool,
    max_delta: Option<usize>,
    violations: &mut Vec<Violation>,
) -> DualRailBalance {
    let s0_fets = grid[0][0].fets + grid[0][1].fets;
    let s1_fets = grid[1][0].fets + grid[1][1].fets;
    let s0_nmos = grid[0][0].nmos + grid[0][1].nmos;
    let s0_pmos = grid[0][0].pmos + grid[0][1].pmos;
    let s1_nmos = grid[1][0].nmos + grid[1][1].nmos;
    let s1_pmos = grid[1][0].pmos + grid[1][1].pmos;
    let s0_fins = grid[0][0].total_fins + grid[0][1].total_fins;
    let s1_fins = grid[1][0].total_fins + grid[1][1].total_fins;
    if let Some(delta) = max_delta {
        let missing_rail = (s0_fets == 0) != (s1_fets == 0);
        let count_bad = missing_rail
            || s0_fets.abs_diff(s1_fets) > delta
            || s0_nmos.abs_diff(s1_nmos) > delta
            || s0_pmos.abs_diff(s1_pmos) > delta;
        if count_bad {
            violations.push(Violation {
                kind: ViolationKind::DualRailImbalance,
                subject: base.clone(),
                detail: format!(
                    "dual-rail symbol count mismatch: sym0={s0_fets} ({s0_nmos}N/{s0_pmos}P) vs sym1={s1_fets} ({s1_nmos}N/{s1_pmos}P), max delta {delta}"
                ),
            });
        }
        let s0_ns = merge_multisets(&grid[0][0].nmos_sizes, &grid[0][1].nmos_sizes);
        let s1_ns = merge_multisets(&grid[1][0].nmos_sizes, &grid[1][1].nmos_sizes);
        let s0_ps = merge_multisets(&grid[0][0].pmos_sizes, &grid[0][1].pmos_sizes);
        let s1_ps = merge_multisets(&grid[1][0].pmos_sizes, &grid[1][1].pmos_sizes);
        let n_bad = !s0_ns.is_empty()
            && !s1_ns.is_empty()
            && (!s0_ns.keys().eq(s1_ns.keys()) || multiset_l1_delta(&s0_ns, &s1_ns) > delta);
        let p_bad = !s0_ps.is_empty()
            && !s1_ps.is_empty()
            && (!s0_ps.keys().eq(s1_ps.keys()) || multiset_l1_delta(&s0_ps, &s1_ps) > delta);
        let size_bad = n_bad || p_bad || (s0_fets == s1_fets && s0_fins != s1_fins);
        if size_bad {
            violations.push(Violation {
                kind: ViolationKind::SizingAsymmetry,
                subject: base.clone(),
                detail: format!(
                    "dual-rail sizing mismatch: sym0 fins={s0_fins} vs sym1 fins={s1_fins}"
                ),
            });
        }
    }
    DualRailBalance {
        base,
        symbol0_fets: s0_fets,
        symbol1_fets: s1_fets,
        symbol0_nmos: s0_nmos,
        symbol0_pmos: s0_pmos,
        symbol1_nmos: s1_nmos,
        symbol1_pmos: s1_pmos,
        symbol0_total_fins: s0_fins,
        symbol1_total_fins: s1_fins,
        quad_balanced,
    }
}
