//! The comparisons the gate report (#23) quotes, computed from the same
//! tables and composition as the stage-2 sets ([`crate::calibrate`]):
//! `recant-calibrate CRATE_DIR --headline` prints them. Each one states its
//! unit, because the units differ:
//!
//! 1. per clock cycle, whole core: one Recant-Core step (E_cell plus the
//!    clock loss (1 − η)·D) against Baseline A's energy per cycle;
//! 2. per instruction: the same step against Baseline A's energy per
//!    retired instruction, a ratio driven by PicoRV32's cycles per
//!    instruction;
//! 3. throughput and corner: steps per second against Baseline A's
//!    instructions per second, and the SS 125 °C factor;
//! 4. datapath only: the step's adder part (with its share of the clock
//!    loss) against Baseline A's Combinational power group, per cycle and
//!    per instruction.
//!
//! The step's ends: low with every input low, high with every input high
//! (the stage-2 sets' rule); a multiplier M is a CMOS energy over a step's,
//! low with the low CMOS end over the high step end.

use crate::calibrate::{Inputs, PICKS, Pair, TYPICAL, pick};
use crate::measured::Table;

/// One step at η: (low, high), joules.
fn step(e: Pair, d: Pair, eta: f64) -> Pair {
    (e.0 + (1.0 - eta) * d.0, e.1 + (1.0 - eta) * d.1)
}

/// CMOS energy `c` over step `s`: M (low, high).
fn m(c: Pair, s: Pair) -> Pair {
    (c.0 / s.1, c.1 / s.0)
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    match v.len() % 2 {
        1 => v[v.len() / 2],
        _ => (v[v.len() / 2 - 1] + v[v.len() / 2]) / 2.0,
    }
}

fn r2(x: Pair, scale: f64) -> String {
    format!("{:.2}–{:.2}", x.0 * scale, x.1 * scale)
}

fn r1(x: Pair) -> String {
    format!("{:.1}–{:.1}", x.0, x.1)
}

fn push_span(bounds: &mut Pair, x: f64) {
    bounds.0 = bounds.0.min(x);
    bounds.1 = bounds.1.max(x);
}

/// The comparisons at every pick, as markdown.
pub fn headline(i: &Inputs) -> Result<String, String> {
    let base = i.baseline;
    if base.rows.is_empty() {
        return Err("baseline_a.tsv has no workload rows".into());
    }
    let workload_col = base.col("workload")?;
    let energy_col = base.col("energy_nj")?;
    let cycles_col = base.col("cycles")?;
    let retired_col = base.col("retired")?;
    let comb_col = base.col("combinational_nj").ok();
    let pj_col = base.col("pj_per_instr")?;
    let mut per_instr = Vec::with_capacity(base.rows.len());
    let mut cyc = (f64::INFINITY, f64::NEG_INFINITY);
    let mut ins = (f64::INFINITY, f64::NEG_INFINITY);
    let mut cpi = (f64::INFINITY, f64::NEG_INFINITY);
    let mut comb_cyc = (f64::INFINITY, f64::NEG_INFINITY);
    let mut comb_ins = (f64::INFINITY, f64::NEG_INFINITY);
    let mut comb_len = 0usize;
    let mut top = ("", 0.0);
    for (idx, r) in base.rows.iter().enumerate() {
        let workload = r[workload_col].as_str();
        let e = Table::parse_cell(idx, "energy_nj", &r[energy_col])? * 1e-9;
        let cycles = Table::parse_cell(idx, "cycles", &r[cycles_col])?;
        let ret = Table::parse_cell(idx, "retired", &r[retired_col])?;
        if !cycles.is_finite() || cycles <= 0.0 || !ret.is_finite() || ret <= 0.0 {
            let msg = format!(
                "baseline_a.tsv `{workload}`: non-positive cycles ({cycles}) or retired ({ret})"
            );
            return Err(msg);
        }
        let per_c = e / cycles;
        let per_i = e / ret;
        push_span(&mut cyc, per_c);
        push_span(&mut ins, per_i);
        per_instr.push(per_i);
        push_span(&mut cpi, cycles / ret);
        if let Some(col) = comb_col
            && let Ok(c) = Table::parse_cell(idx, "combinational_nj", &r[col])
        {
            comb_len += 1;
            push_span(&mut comb_cyc, c * 1e-9 / cycles);
            push_span(&mut comb_ins, c * 1e-9 / ret);
        }
        let pj = Table::parse_cell(idx, "pj_per_instr", &r[pj_col])?;
        if pj > top.1 {
            top = (workload, pj);
        }
    }
    let clock = base.named_num("clock_hz")?;
    let mid = median(&mut per_instr);
    let mut s = format!(
        "Baseline A ({} workloads, gated PicoRV32 at {:.0} MHz): {} pJ per cycle, {} pJ per instruction \
         (median {:.2} pJ; the highest is {}), {:.1}–{:.1} cycles per instruction, so {:.0}–{:.0} MIPS. \
         Combinational group ({} timed workloads): {} pJ per cycle, {} pJ per instruction.\n",
        base.rows.len(),
        clock / 1e6,
        r2(cyc, 1e12),
        r2(ins, 1e12),
        mid * 1e12,
        top.0,
        cpi.0,
        cpi.1,
        clock / cpi.1 / 1e6,
        clock / cpi.0 / 1e6,
        comb_len,
        r2(comb_cyc, 1e12),
        r2(comb_ins, 1e12),
    );
    for (hz, name, _) in PICKS {
        let p = pick(i, hz, TYPICAL)?;
        s += &format!(
            "\n**{name}** ({:.0} M steps/s against {:.0}–{:.0} MIPS; TT 25 °C only, SS 125 °C: E_cell {:.1}–{:.1}×)\n\n\
             | η | step (pJ) | 1. per cycle M | 2. per instruction M (median workload) | 4. datapath part (pJ) | 4. datapath M per cycle / per instruction |\n\
             |---|---|---|---|---|---|\n",
            hz / 1e6,
            clock / cpi.1 / 1e6,
            clock / cpi.0 / 1e6,
            p.hot.0,
            p.hot.1,
        );
        for eta in [p.eta[0], p.eta[2]] {
            let st = step(p.e_cell, p.d, eta);
            let dp = step(p.e_dp, (p.r.0 * p.dlv_dp.0, p.r.1 * p.dlv_dp.1), eta);
            s += &format!(
                "| {eta} | {} | {} | {} ({}) | {} | {} / {} |\n",
                r2(st, 1e12),
                r1(m(cyc, st)),
                r1(m(ins, st)),
                r1(m((mid, mid), st)),
                r2(dp, 1e12),
                r1(m(comb_cyc, dp)),
                r1(m(comb_ins, dp)),
            );
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with_baseline(text: &str) -> Result<String, String> {
        let dp = Table::parse(crate::DATAPATH_TSV, "unit").expect("datapath");
        let base = Table::parse(text, "workload").expect("baseline");
        let bank = Table::parse(include_str!("../model/bank_eta.tsv"), "kind").expect("bank");
        let exch = Table::parse(crate::EXCH_HIER_TSV, "point").expect("exch");
        let inp = Inputs {
            datapath: &dp,
            baseline: &base,
            bank: &bank,
            assumed: crate::ASSUMED,
            exch: &exch,
        };
        headline(&inp)
    }

    #[test]
    fn headline_rejects_empty_table_and_non_positive_divisors() {
        let hdr = "flops\t1953\n\
                   clock_hz\t500000000\n\
                   workload\tfigure\tcycles\tretired\tenergy_nj\tpj_per_instr\talpha_cmos\tcombinational_nj\treport\n";
        let empty_err = run_with_baseline(hdr).unwrap_err();
        assert!(empty_err.contains("no workload rows"), "{empty_err}");
        for bad in [
            "w\tmeasured\t0\t10\t1.0\t10.0\t0.02\t0.5\t1\n",
            "w\tmeasured\t-5\t10\t1.0\t10.0\t0.02\t0.5\t1\n",
            "w\tmeasured\t10\t0\t1.0\t10.0\t0.02\t0.5\t1\n",
            "w\tmeasured\t10\t-3\t1.0\t10.0\t0.02\t0.5\t1\n",
        ] {
            let err = run_with_baseline(&format!("{hdr}{bad}")).unwrap_err();
            assert!(err.contains("non-positive"), "{err}");
        }
    }

    #[test]
    fn headline_succeeds_on_committed_tables() {
        let md = run_with_baseline(crate::BASELINE_A_TSV).expect("committed headline");
        assert!(md.contains("Baseline A"));
        assert!(md.contains("stage2-10MHz"));
        assert!(!md.contains("NaN"));
        assert!(!md.contains("inf–") && !md.contains("–inf"));
    }
}
