use crate::netlist_cert::NetlistError;
use crate::netlist_rev::{RevGate, RevNetlist};
use crate::smtlib::{Script, Sort, app, ite, not};
use std::collections::HashSet;

pub(crate) fn validate_partition(
    nvars: usize,
    rev: &RevNetlist,
    zero: &[usize],
) -> Result<bool, NetlistError> {
    if rev.width == 0 || rev.width > 32 || rev.vars != nvars {
        return Err(NetlistError::Malformed(
            "reversible netlist dimension mismatch".into(),
        ));
    }
    if rev.var_wires.len() != rev.vars || rev.out_wires.len() != rev.vars {
        return Err(NetlistError::Malformed(
            "wire map variable count mismatch".into(),
        ));
    }
    for &z in zero {
        if z >= nvars {
            return Err(NetlistError::Malformed(format!(
                "zero variable {z} out of range"
            )));
        }
    }
    let var_set = collect_word_wires(&rev.var_wires, rev.width, rev.total_wires, "input")?;
    let out_set = collect_word_wires(&rev.out_wires, rev.width, rev.total_wires, "output")?;
    let in_place = rev.var_wires == rev.out_wires;
    if !in_place && !out_set.is_disjoint(&var_set) {
        return Err(NetlistError::Malformed(
            "out-of-place output wires must be disjoint from input wires".into(),
        ));
    }
    let mut anc_set = HashSet::with_capacity(rev.ancilla_wires.len());
    for &a in &rev.ancilla_wires {
        if a >= rev.total_wires {
            return Err(NetlistError::Malformed(format!(
                "ancilla wire {a} out of bounds"
            )));
        }
        if !anc_set.insert(a) {
            return Err(NetlistError::Malformed(format!(
                "duplicate ancilla wire {a}"
            )));
        }
        if var_set.contains(&a) || out_set.contains(&a) {
            return Err(NetlistError::Malformed(format!(
                "ancilla wire {a} overlaps I/O wire"
            )));
        }
    }
    let classified = var_set.len() + if in_place { 0 } else { out_set.len() } + anc_set.len();
    if classified != rev.total_wires {
        return Err(NetlistError::Malformed(format!(
            "wire partition covers {classified} wires, expected {}",
            rev.total_wires
        )));
    }
    Ok(in_place)
}

fn collect_word_wires(
    words: &[Vec<usize>],
    width: usize,
    total_wires: usize,
    what: &str,
) -> Result<HashSet<usize>, NetlistError> {
    let mut seen = HashSet::with_capacity(words.len() * width);
    for row in words {
        if row.len() != width {
            return Err(NetlistError::Malformed(format!(
                "{what} wire map width mismatch"
            )));
        }
        for &wid in row {
            if wid >= total_wires {
                return Err(NetlistError::Malformed(format!(
                    "{what} wire index {wid} out of bounds"
                )));
            }
            if !seen.insert(wid) {
                return Err(NetlistError::Malformed(format!(
                    "duplicate {what} wire index {wid}"
                )));
            }
        }
    }
    Ok(seen)
}

fn check_distinct(n: usize, wires: &[usize], what: &str) -> Result<(), NetlistError> {
    for (i, &a) in wires.iter().enumerate() {
        if a >= n {
            return Err(NetlistError::Malformed(format!("gate wire {a} >= {n}")));
        }
        if wires[i + 1..].contains(&a) {
            return Err(NetlistError::Malformed(format!(
                "{what} wires must be distinct"
            )));
        }
    }
    Ok(())
}

pub(crate) fn apply_gates(
    s: &mut Script,
    init: &[String],
    gates: &[RevGate],
) -> Result<Vec<String>, NetlistError> {
    let n = init.len();
    let mut w = init.to_vec();
    for &g in gates {
        match g {
            RevGate::Not { target } => {
                check_distinct(n, &[target], "NOT")?;
                w[target] = s.define("rg", Sort::Bool, &not(&w[target]));
            }
            RevGate::Cnot { ctrl, target } => {
                check_distinct(n, &[ctrl, target], "CNOT")?;
                w[target] = s.define("rg", Sort::Bool, &app("xor", &[&w[target], &w[ctrl]]));
            }
            RevGate::Toffoli {
                ctrl1,
                ctrl2,
                target,
            } => {
                check_distinct(n, &[ctrl1, ctrl2, target], "Toffoli")?;
                let prod = app("and", &[&w[ctrl1], &w[ctrl2]]);
                w[target] = s.define("rg", Sort::Bool, &app("xor", &[&w[target], &prod]));
            }
            RevGate::Fredkin { ctrl, a, b } => {
                check_distinct(n, &[ctrl, a, b], "Fredkin")?;
                let (c, wa, wb) = (w[ctrl].clone(), w[a].clone(), w[b].clone());
                w[a] = s.define("rg", Sort::Bool, &ite(&c, &wb, &wa));
                w[b] = s.define("rg", Sort::Bool, &ite(&c, &wa, &wb));
            }
            RevGate::Swap { a, b } => {
                check_distinct(n, &[a, b], "SWAP")?;
                w.swap(a, b);
            }
        }
    }
    Ok(w)
}
