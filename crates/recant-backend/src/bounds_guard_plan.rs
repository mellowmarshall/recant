//! Site discovery, ABI selection, and assembly emission for [`crate::bounds_guard`].

use std::fmt::Write as _;

use crate::rules::rule;
use crate::{At, Compiled, Target};
use recant_emu::isa::Reg;
use recant_mir::ir::MemOp;

const MAX_NEAR_SITE_DIST: usize = 30_000;

#[derive(Clone, Copy)]
pub(crate) struct GuardedSite {
    pub(crate) target: Target,
    pub(crate) step_idx: usize,
    pub(crate) pc_start: usize,
    pub(crate) pc_len: usize,
    pub(crate) op: MemOp,
    pub(crate) is_pow2: bool,
    pub(crate) d: Reg,
    pub(crate) a: Reg,
    pub(crate) k: u16,
    pub(crate) zero_safe_mask: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct HelperAbi {
    pub(crate) h_d: Reg,
    pub(crate) h_a: Reg,
    pub(crate) h_t: Reg,
    pub(crate) h_m: Reg,
}

pub(crate) struct PlannedHelper {
    pub(crate) target: Target,
    pub(crate) op: MemOp,
    pub(crate) is_pow2: bool,
    pub(crate) k: u16,
    pub(crate) abi: HelperAbi,
    pub(crate) sites: Vec<GuardedSite>,
    pub(crate) helper_len: usize,
}

fn op_tag(op: MemOp) -> &'static str {
    match op {
        MemOp::Exch => "exch",
        MemOp::Xor => "mxor",
    }
}

fn op_mnem(op: MemOp) -> &'static str {
    match op {
        MemOp::Exch => "EXCH",
        MemOp::Xor => "MXOR",
    }
}

fn helper_labels(prefix: &str, op: MemOp) -> (String, String, String) {
    let tag = op_tag(op);
    (
        format!("{prefix}_bg_{tag}_entry"),
        format!("{prefix}_bg_{tag}_trap"),
        format!("{prefix}_bg_{tag}_exit"),
    )
}

pub(crate) fn site_call_len(site: &GuardedSite, abi: HelperAbi) -> usize {
    let mut len = 3usize;
    if site.a != abi.h_a {
        len += 2;
    }
    if site.d != abi.h_d {
        len += 2;
    }
    len
}

pub(crate) fn write_call_site(
    out: &mut String,
    site: &GuardedSite,
    abi: HelperAbi,
    lk: Reg,
    prefix: &str,
    site_ordinal: usize,
) {
    let (entry, _, exit) = helper_labels(prefix, site.op);
    let tag = op_tag(site.op);
    let site_lbl = format!("{prefix}_bg_{tag}_s{site_ordinal}");
    if site.a != abi.h_a {
        let _ = writeln!(out, "    XOR {}, {}", abi.h_a, site.a);
    }
    if site.d != abi.h_d {
        let _ = writeln!(out, "    SWAP {}, {}", site.d, abi.h_d);
    }
    let _ = writeln!(out, "    ADDI {lk}, {entry} - {site_lbl}");
    let _ = writeln!(out, "{site_lbl}: SWAPBR {lk}");
    let _ = writeln!(out, "    ADDI {lk}, {exit} - {site_lbl}");
    if site.d != abi.h_d {
        let _ = writeln!(out, "    SWAP {}, {}", site.d, abi.h_d);
    }
    if site.a != abi.h_a {
        let _ = writeln!(out, "    XOR {}, {}", abi.h_a, site.a);
    }
}

pub(crate) fn write_helper(out: &mut String, plan: &PlannedHelper, lk: Reg) {
    let prefix = plan.target.prefix();
    let (entry, trap, exit) = helper_labels(&prefix, plan.op);
    let ins = op_mnem(plan.op);
    let HelperAbi { h_d, h_a, h_t, h_m } = plan.abi;
    let _ = writeln!(out, "{entry}: SWAPBR {lk}");
    if plan.is_pow2 {
        let sh = u32::from(plan.k).trailing_zeros();
        let _ = writeln!(out, "    SRLX {h_t}, {h_a}, {sh}");
        let _ = writeln!(out, "    NEG {h_t}");
        let _ = writeln!(out, "    ORX {h_m}, {h_a}, {h_t}");
        let _ = writeln!(out, "{trap}: {ins} {h_d}, [{h_m}]");
        let _ = writeln!(out, "    ORX {h_m}, {h_a}, {h_t}");
        let _ = writeln!(out, "    NEG {h_t}");
        let _ = writeln!(out, "    SRLX {h_t}, {h_a}, {sh}");
    } else {
        let k = plan.k;
        let _ = writeln!(out, "    XORI {h_m}, {k}");
        let _ = writeln!(out, "    SLTUX {h_t}, {h_a}, {h_m}");
        let _ = writeln!(out, "    XORI {h_m}, {k}");
        let _ = writeln!(out, "    ADDI {h_t}, -1");
        let _ = writeln!(out, "    ORX {h_m}, {h_a}, {h_t}");
        let _ = writeln!(out, "{trap}: {ins} {h_d}, [{h_m}]");
        let _ = writeln!(out, "    ORX {h_m}, {h_a}, {h_t}");
        let _ = writeln!(out, "    ADDI {h_t}, 1");
        let _ = writeln!(out, "    XORI {h_m}, {k}");
        let _ = writeln!(out, "    SLTUX {h_t}, {h_a}, {h_m}");
        let _ = writeln!(out, "    XORI {h_m}, {k}");
    }
    let _ = writeln!(out, "    ADDI {lk}, {exit} - {entry}");
    let _ = writeln!(out, "    NEG {lk}");
    let _ = writeln!(out, "{exit}: SWAPBR {lk}");
}

pub(crate) fn collect_guarded_sites(
    compiled: &Compiled,
    has_label_at_pc: &[bool],
    first_temp: u32,
    last_temp: u32,
) -> Vec<GuardedSite> {
    let mut temp_pool_mask = 0u32;
    for r in first_temp..=last_temp {
        temp_pool_mask |= 1u32 << r;
    }
    let mut sites = Vec::new();
    for (step_idx, step) in compiled.steps.iter().enumerate() {
        if !matches!(step.at, At::Stmt(_)) || step.insts.iter().any(|i| i.rule == "assert-zero") {
            continue;
        }
        let step_lbl = step.target.step(step.block, step.at);
        let Some(&start) = compiled.program.labels.get(&step_lbl) else {
            continue;
        };
        let mut at = start as usize;
        for (inst_idx, inst) in step.insts.iter().enumerate() {
            let Some(r) = rule(&inst.rule) else {
                break;
            };
            let len = r.code.iter().flat_map(|c| c.lines()).count();
            let parsed_guard = match inst.rule.as_str() {
                "exch-guarded" => Some((MemOp::Exch, false)),
                "mxor-guarded" => Some((MemOp::Xor, false)),
                "exch-pow2-guarded" => Some((MemOp::Exch, true)),
                "mxor-pow2-guarded" => Some((MemOp::Xor, true)),
                _ => None,
            };
            if let Some((op, is_pow2)) = parsed_guard
                && inst.regs.len() == 4
                && at + len <= has_label_at_pc.len()
                && !has_label_at_pc[at + 1..at + len].iter().any(|&v| v)
                && let Ok(k) = u16::try_from(inst.k)
            {
                let (d, a, t, m) = (inst.regs[0], inst.regs[1], inst.regs[2], inst.regs[3]);
                let mut outer_mask = (1u32 << d.bits()) | (1u32 << a.bits());
                for (other_idx, other) in step.insts.iter().enumerate() {
                    if other_idx == inst_idx {
                        continue;
                    }
                    for &reg in &other.regs {
                        outer_mask |= 1u32 << reg.bits();
                    }
                }
                let tm_mask = ((1u32 << t.bits()) | (1u32 << m.bits())) & temp_pool_mask;
                let zero_safe_mask = (temp_pool_mask & !outer_mask) | tm_mask;
                sites.push(GuardedSite {
                    target: step.target,
                    step_idx,
                    pc_start: at,
                    pc_len: len,
                    op,
                    is_pow2,
                    d,
                    a,
                    k,
                    zero_safe_mask,
                });
            }
            at += len;
        }
    }
    sites
}

fn evaluate_abi(
    sites: &[GuardedSite],
    abi: HelperAbi,
    helper_len: usize,
    target_end_pc: usize,
    need_mask_fn: impl Fn(&GuardedSite) -> Option<u32>,
) -> Option<(isize, Vec<GuardedSite>)> {
    let mut eligible = Vec::new();
    let mut inline_total = 0usize;
    let mut call_total = 0usize;
    for &site in sites {
        if target_end_pc.saturating_sub(site.pc_start) > MAX_NEAR_SITE_DIST {
            continue;
        }
        let Some(need) = need_mask_fn(&site) else {
            continue;
        };
        if (site.zero_safe_mask & need) != need {
            continue;
        }
        eligible.push(site);
        inline_total += site.pc_len;
        call_total += site_call_len(&site, abi);
    }
    if eligible.len() < 2 {
        return None;
    }
    let shared_total = helper_len + call_total;
    let saved = inline_total as isize - shared_total as isize;
    (saved > 0).then_some((saved, eligible))
}

pub(crate) fn choose_helper_plan(
    target: Target,
    op: MemOp,
    sites: &[GuardedSite],
    target_end_pc: usize,
    resident_vars: u32,
    first_temp: u32,
    last_temp: u32,
) -> Option<PlannedHelper> {
    if sites.len() < 2 {
        return None;
    }
    let is_pow2 = sites[0].is_pow2;
    let k = sites[0].k;
    if sites.iter().any(|s| s.is_pow2 != is_pow2 || s.k != k) {
        return None;
    }
    let helper_len = if is_pow2 { 11 } else { 15 };
    let is_res = |r: Reg| r.bits() >= 1 && r.bits() <= resident_vars;
    let mut best: Option<(isize, HelperAbi, Vec<GuardedSite>)> = None;
    let mut consider = |abi: HelperAbi, cand: Option<(isize, Vec<GuardedSite>)>| {
        if let Some((saved, elig)) = cand {
            let take = match &best {
                None => true,
                Some((best_saved, _, best_elig)) => {
                    saved > *best_saved || (saved == *best_saved && elig.len() > best_elig.len())
                }
            };
            if take {
                best = Some((saved, abi, elig));
            }
        }
    };

    if last_temp >= first_temp + 3 {
        let abi = HelperAbi {
            h_d: Reg::from_bits(last_temp - 3),
            h_a: Reg::from_bits(last_temp - 2),
            h_t: Reg::from_bits(last_temp - 1),
            h_m: Reg::from_bits(last_temp),
        };
        let need = (1u32 << abi.h_d.bits())
            | (1u32 << abi.h_a.bits())
            | (1u32 << abi.h_t.bits())
            | (1u32 << abi.h_m.bits());
        let cand = evaluate_abi(sites, abi, helper_len, target_end_pc, |_| Some(need));
        consider(abi, cand);
    }

    if last_temp >= first_temp + 2 {
        let mut res_ds: Vec<Reg> = sites.iter().map(|s| s.d).filter(|&r| is_res(r)).collect();
        res_ds.sort_unstable_by_key(|r| r.bits());
        res_ds.dedup();
        for cand_d in res_ds {
            let abi = HelperAbi {
                h_d: cand_d,
                h_a: Reg::from_bits(last_temp - 2),
                h_t: Reg::from_bits(last_temp - 1),
                h_m: Reg::from_bits(last_temp),
            };
            let need =
                (1u32 << abi.h_a.bits()) | (1u32 << abi.h_t.bits()) | (1u32 << abi.h_m.bits());
            let cand = evaluate_abi(sites, abi, helper_len, target_end_pc, |s| {
                (s.d == cand_d && s.a != cand_d).then_some(need)
            });
            consider(abi, cand);
        }

        let mut res_as: Vec<Reg> = sites.iter().map(|s| s.a).filter(|&r| is_res(r)).collect();
        res_as.sort_unstable_by_key(|r| r.bits());
        res_as.dedup();
        for cand_a in res_as {
            let abi = HelperAbi {
                h_d: Reg::from_bits(last_temp - 2),
                h_a: cand_a,
                h_t: Reg::from_bits(last_temp - 1),
                h_m: Reg::from_bits(last_temp),
            };
            let need =
                (1u32 << abi.h_d.bits()) | (1u32 << abi.h_t.bits()) | (1u32 << abi.h_m.bits());
            let cand = evaluate_abi(sites, abi, helper_len, target_end_pc, |s| {
                (s.a == cand_a && s.d != cand_a).then_some(need)
            });
            consider(abi, cand);
        }
    }

    if last_temp > first_temp {
        let mut pairs: Vec<(Reg, Reg)> = sites
            .iter()
            .filter(|s| is_res(s.d) && is_res(s.a) && s.d != s.a)
            .map(|s| (s.d, s.a))
            .collect();
        pairs.sort_unstable_by_key(|(d, a)| (d.bits(), a.bits()));
        pairs.dedup();
        for (cand_d, cand_a) in pairs {
            let abi = HelperAbi {
                h_d: cand_d,
                h_a: cand_a,
                h_t: Reg::from_bits(last_temp - 1),
                h_m: Reg::from_bits(last_temp),
            };
            let need = (1u32 << abi.h_t.bits()) | (1u32 << abi.h_m.bits());
            let cand = evaluate_abi(sites, abi, helper_len, target_end_pc, |s| {
                (s.d == cand_d && s.a == cand_a).then_some(need)
            });
            consider(abi, cand);
        }
    }

    best.map(|(_, abi, elig)| PlannedHelper {
        target,
        op,
        is_pow2,
        k,
        abi,
        sites: elig,
        helper_len,
    })
}
