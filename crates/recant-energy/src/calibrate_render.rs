use crate::WORD_BITS;
use crate::calibrate::{
    ASSUMPTIONS, CORNER_ASSUMPTIONS, CORNER_SETS, CORNER_SRAM_VT_TT, CRITERIA, Corner, Inputs,
    PICKS, Pair, Pick, SLICE_LEVELS, TYPICAL, WORD_LEVELS, corners, gate_closed, pick, set_name,
    sram_vt_from_tt,
};
use crate::exch;

fn calibration(hz: f64, corner: Corner, name: &str, memory: bool) -> String {
    let mhz = hz / 1e6;
    let stays = match memory {
        true => {
            "every assume line and every class cost below but memory ([SIM on I], #996) stays [I]"
        }
        false => "every assume line and class cost below stays [I]",
    };
    let (c, t) = corner;
    let head = match corner == TYPICAL {
        true => format!(
            "stage 2 of the simulation gate (#23) at the {mhz} MHz pick: E_cell, D and eta from our simulations"
        ),
        false => format!(
            "stage 2 of the simulation gate (#23) at the {mhz} MHz pick, {c} {t} °C: E_cell and D from our simulations \
             at this corner; eta, r, the memory class and E_CMOS the TT 25 °C values [I], no run at this corner"
        ),
    };
    match (gate_closed(hz, corner), gate_closed(hz, TYPICAL)) {
        (true, _) => format!(
            "calibration  CALIBRATED  {name}  gate-closed  {head}; CALIBRATED as all four #2 §2 criteria pass \
             at TT 25 °C / {mhz} MHz: {CRITERIA}; {stays}"
        ),
        (false, true) => format!(
            "calibration  UNCALIBRATED  {name}  gate-open  {head}; UNCALIBRATED as criterion 3 is open at this corner: \
             the c1536 power-clock lock (#774, PR #952) ran at TT 25 °C only (the bank's corners: #586); criterion 4 \
             passes at {c} {t} °C too (#301, PR #303)"
        ),
        (false, false) => format!(
            "calibration  UNCALIBRATED  {name}  gate-open  {head}; UNCALIBRATED as criterion 3 is open at this pick: \
             the c1536 power-clock lock (#774, PR #952) ran at 10 MHz only; criterion 4 passes at {mhz} MHz too (#301, PR #303)"
        ),
    }
}

fn n(x: f64) -> String {
    format!("{x:.4e}")
}

fn fj(x: Pair) -> String {
    format!("{:.1}..{:.1} fJ", x.0 * 1e15, x.1 * 1e15)
}

fn pj(x: Pair) -> String {
    format!("{:.2}..{:.2} pJ", x.0 * 1e12, x.1 * 1e12)
}

fn corner_sets(hz: f64) -> Vec<String> {
    let pick = PICKS.iter().find(|p| p.0 == hz).map_or("", |p| p.1);
    CORNER_SETS
        .iter()
        .filter(|s| s.0 == hz)
        .map(|s| set_name(pick, s.1))
        .collect()
}

fn listed(xs: &[String]) -> String {
    match xs.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// What no figure of the set at `p` (pick `hz`, `corner`) includes; `held`
/// the corners of the pick's datapath runs ([`corners`]).
pub fn omitted(p: &Pick, hz: f64, corner: Corner, held: &[(String, String)]) -> String {
    let tt = match corner == TYPICAL {
        true => "",
        false => "TT value, no run at this corner: ",
    };
    let memory = match &p.memory {
        Some(w) => format!(
            "the data memory beyond one bank slice's word EXCH: the bank's standing hold ({tt}{:.1}..{:.1} aJ per held bit and cycle \
             with its bank share at the memory class's ends, PR #745; a stopped sub-column pays only #301's stop and restart), \
             its bank select and the routing between slices",
            w.hold.0 * 1e18,
            w.hold.1 * 1e18
        ),
        None => "the data memory beyond its [I] class cost".to_string(),
    };
    let runs: Vec<String> = held.iter().map(|(c, t)| format!("{c} {t} °C")).collect();
    let runs = match runs.is_empty() {
        true => "no corner".to_string(),
        false => listed(&runs),
    };
    let (lo, hi) = p.hot;
    let (c, t) = corner;
    let corners = match (corner == TYPICAL, corner_sets(hz).as_slice()) {
        (true, []) => format!(
            "every corner but TT 25 °C (at SS 125 °C E_cell is {lo:.2}..{hi:.2}x; no set at this pick)"
        ),
        (true, [set]) => format!(
            "every corner but TT 25 °C (at SS 125 °C E_cell is {lo:.2}..{hi:.2}x: the set {set})"
        ),
        (true, sets) => format!(
            "every corner but TT 25 °C (at SS 125 °C E_cell is {lo:.2}..{hi:.2}x; the corner sets {})",
            listed(sets)
        ),
        (false, _) => {
            let sram_vt = match sram_vt_from_tt(corner) {
                true => {
                    " and on the SRAM Vt shift (the TT 25 °C fit in this corner's runs, [I], assume corner-sram-vt-tt)"
                }
                false => "",
            };
            format!(
                "every corner but {c} {t} °C, and this corner's effect on eta, r, the memory class and E_CMOS (TT 25 °C values here, [I]; \
                 at {c} {t} °C E_cell is {:.2}..{:.2}x TT 25 °C's){sram_vt}",
                p.ratio.0, p.ratio.1
            )
        }
    };
    format!(
        "instruction fetch and decode and the control logic; {memory}; {corners}; the datapath runs hold {runs} only; \
         the 100 MHz pick (no bank run, no p90 pick)"
    )
}

/// The text of the set `name` at pick `hz` and `corner`.
pub fn stage2(i: &Inputs, hz: f64, corner: Corner, name: &str) -> Result<String, String> {
    let p = pick(i, hz, corner)?;
    let mhz = hz / 1e6;
    let typical = corner == TYPICAL;
    let sram_tt = sram_vt_from_tt(corner);
    let (sram, sram_d) = match sram_tt {
        true => (
            " with the SRAM Vt shift fitted at TT 25 °C (assume corner-sram-vt-tt)",
            "; SRAM Vt shift fitted at TT 25 °C: assume corner-sram-vt-tt",
        ),
        false => ("", ""),
    };
    let (tt, cmos_tt, eta_tag, eta_tt) = match typical {
        true => ("", "", "SIM on I", ""),
        false => (
            "; r: TT value, no run at this corner (assume corner-r-tt)",
            "; TT value, no run at this corner (assume corner-cmos-tt)",
            "I",
            "TT value, no run at this corner: ",
        ),
    };
    let mut etas: Vec<String> = Vec::new();
    for x in p.eta {
        let s = format!("{x}");
        if !etas.contains(&s) {
            etas.push(s);
        }
    }
    let measured = match &p.memory {
        Some(_) => &exch::ASSUMPTIONS[..],
        None => &[],
    };
    let at_corner = match typical {
        true => &[][..],
        false => &CORNER_ASSUMPTIONS[..],
    };
    let sram_assume = match sram_tt {
        true => std::slice::from_ref(&CORNER_SRAM_VT_TT),
        false => &[][..],
    };
    let assumes: String = ASSUMPTIONS
        .iter()
        .chain(measured)
        .chain(at_corner)
        .chain(sram_assume)
        .map(|(a, s)| format!("assume  {a}  {s}\n"))
        .collect();
    let eta = (
        p.eta.iter().copied().fold(f64::INFINITY, f64::min),
        p.eta.iter().copied().fold(0.0, f64::max),
    );
    let memory = p
        .memory
        .as_ref()
        .map(|w| exch::class_line(w, p.cmos, eta, p.r, mhz, typical));
    let classes: Vec<&str> = i
        .assumed
        .lines()
        .filter(|l| l.starts_with("class "))
        .map(|l| match (&memory, l.starts_with("class memory ")) {
            (Some(m), true) => m.as_str(),
            _ => l,
        })
        .collect();
    let held = corners(i.datapath, hz)?;
    let (c, t) = corner;
    Ok(format!(
        "# GENERATED from crates/recant-energy/data/lal2_datapath.tsv and crates/recant-energy/data/baseline_a.tsv and crates/recant-energy/model/bank_eta.tsv and crates/recant-energy/params/assumed.params and crates/recant-energy/data/lal2_exch_hier.tsv by crates/recant-energy (recant-calibrate); do not edit\n\
         # crates/recant-energy/src/calibrate.rs states the composition; scripts/generate/all.sh regenerates this file.\n\
         # The format: crates/recant-energy/src/params.rs.\n\n\
         {}\n\n\
         E_cell/E_CMOS  {}..{}  [SIM on I]  one PISA-T step at {mhz} MHz, {c} {t} °C{sram}: E_cell {} = slice {:.1} aJ (median wire) .. {:.1} aJ \
         (p90 wire; = median where the pick has none) per bit with copies x W {WORD_BITS} x L {WORD_LEVELS}/{SLICE_LEVELS} = {}; held bits {}..{} \
         x hold {:.1} aJ per bit per cycle = {} (#20 PR #294); over E_CMOS {:.2}..{:.2} pJ per RV32 instruction, the lowest and highest of \
         Baseline A's {} workloads (gated PicoRV32 at 500 MHz, #22, the #960 run{cmos_tt}); the low end divides the low E_cell by the high E_CMOS\n\n\
         D/E_CMOS  {}..{}  [SIM on I]  the C_T·V² per step: clocks' delivered energy {} (#20 decks{sram_d}) x C_T·V² per delivered {:.3}..{:.3} \
         (the #18 bank, PR #296, sized for 20 pF: assume bank-20pF{tt}) = {}; over the same E_CMOS\n\n\
         eta  {}  [{eta_tag}]  {eta_tt}the #18 bank at {mhz} MHz (PR #296, #142's basis): lowest locked run {} (Q models, alternating trace), \
         main gcd runs {}..{} (class-cost ends, driver efficiency 0.5..0.8 [I])\n\n\
         omitted  {}\n\n{assumes}\n{}\n",
        calibration(hz, corner, name, p.memory.is_some()),
        n(p.e_cell.0 / p.cmos.1),
        n(p.e_cell.1 / p.cmos.0),
        fj(p.e_cell),
        p.slice.0 * 1e18,
        p.slice.1 * 1e18,
        fj(p.e_dp),
        p.bits.0,
        p.bits.1,
        p.hold_bit * 1e18,
        fj((p.bits.0 * p.hold_bit, p.bits.1 * p.hold_bit)),
        p.cmos.0 * 1e12,
        p.cmos.1 * 1e12,
        i.baseline.rows.len(),
        n(p.d.0 / p.cmos.1),
        n(p.d.1 / p.cmos.0),
        fj(p.dlv),
        p.r.0,
        p.r.1,
        pj(p.d),
        etas.join(","),
        p.eta[0],
        p.eta[1],
        p.eta[2],
        omitted(&p, hz, corner, &held),
        classes.join("\n\n"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibrate::pick_detail;
    use crate::measured::Table;

    #[test]
    fn pick_detail_matches_typical_and_ss125_picks() {
        let dp = Table::parse(crate::DATAPATH_TSV, "unit").expect("datapath");
        let base = Table::parse(crate::BASELINE_A_TSV, "workload").expect("baseline");
        let bank = Table::parse(include_str!("../model/bank_eta.tsv"), "kind").expect("bank");
        let exch = Table::parse(crate::EXCH_HIER_TSV, "point").expect("exch");
        let inp = Inputs {
            datapath: &dp,
            baseline: &base,
            bank: &bank,
            assumed: crate::ASSUMED,
            exch: &exch,
        };
        let detail = pick_detail(&inp, 10e6, TYPICAL).expect("detail");
        let p_ss = pick(&inp, 10e6, ("SS", "125")).expect("ss125");
        assert_eq!(detail.e_ss125, p_ss.e_cell);
        assert_eq!(detail.d_ss125, p_ss.d);
        let rf = dp
            .one(&[
                ("unit", "rf"),
                ("clock_hz", "10000000"),
                ("wire", "median"),
                ("corner", "TT"),
                ("temp_c", "25"),
            ])
            .expect("rf");
        assert_eq!(detail.rf_dlv_bit, rf.num("clocks_delivered_j").unwrap());
    }
}
