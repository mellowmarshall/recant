//! `recant-tgate [OUT.md] [--curves CURVES.csv] [--tau SUMMARY.tsv]`
//!
//! Runs the transmission-gate sweep of issues #86 and #94 (Vdd 0.40–0.70 V
//! × SLVT, LVT, RVT × TT, FF, SS × −40 to 125 °C × the cells' TG sizes; see
//! `recant_spice::tgate_sweep`), each case on its own fitted shifts, one
//! ngspice run at a time, and writes a markdown report to OUT.md, or to
//! standard output. With `--curves` it also writes every R_on(V_in) curve
//! as CSV; with `--tau` the τ_stage summary of `recant_spice::tgate_tau`
//! (the committed source of `recant-sim`'s preset). Needs the tools of
//! `scripts/spice/setup.sh` (`RECANT_TOOLS`, default in `config/tools-dir`).

use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use recant_spice::asap7::{self, Case};
use recant_spice::pex_tg::{self, REFERENCE_CELLS};
use recant_spice::tgate::Sweep;
use recant_spice::tgate_sweep::{
    self, Bench, COLLAPSE_FACTOR, CORNERS, CaseResult, FLAVORS, TEMPS, VDDS,
};
use recant_spice::tgate_tau::{self, BARE, FIT, LVT_TT, Row, Values};
use recant_spice::{s2lal_load, tgate_cap, threshold};

/// Absolute on-resistance levels the report lists the lowest supply for,
/// ohms (reporting levels, not targets).
const LEVELS: [f64; 3] = [20e3, 50e3, 100e3];

/// Ratios to a case's own 0.70 V value the report lists the lowest supply
/// for.
const FACTORS: [f64; 3] = [2.0, 3.0, COLLAPSE_FACTOR];

const USAGE: &str = "usage: recant-tgate [OUT.md] [--curves CURVES.csv] [--tau SUMMARY.tsv]";

/// The results of one TG size: its reference cell, fins and cases.
struct Size {
    cell: String,
    nfin: u32,
    cases: Vec<CaseResult>,
}

fn main() -> ExitCode {
    let (mut out, mut curves, mut tau) = (None, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let slot = match a.as_str() {
            "--curves" if curves.is_none() => &mut curves,
            "--tau" if tau.is_none() => &mut tau,
            s if !s.starts_with('-') && out.is_none() => {
                out = Some(a);
                continue;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        };
        match args.next() {
            Some(p) => *slot = Some(p),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let (sizes, rows) = match run(&asap7::tools_dir()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let text = match report(&sizes, &rows) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let files = [
        (curves.as_deref(), csv(&sizes)),
        (tau.as_deref(), tgate_tau::tsv(TAU_HEAD, &rows)),
        (out.as_deref(), text.clone()),
    ];
    for (path, body) in files {
        if let Some(p) = path
            && let Err(e) = std::fs::write(p, body)
        {
            eprintln!("{p}: {e}");
            return ExitCode::from(2);
        }
    }
    if out.is_none() {
        print!("{text}");
    }
    ExitCode::SUCCESS
}

/// The head of the summary file.
const TAU_HEAD: &str = "T-gate sweep summary (issue #94): real ngspice output of \
`cargo run --release -p recant-spice --bin recant-tgate -- OUT.md --tau THIS_FILE`.\n\
Each row: one flavor and corner at its Liberty temperature and Vdd 0.70 V. shift = fit: the \
case's own dvtshift pair (Case::fit); lvt_tt: the #86 LVT TT pair. tg: the reference cell of \
the TG (contacts from its PEX networks, R_np/2 per device and node), or bare 1-fin devices.\n\
r_on over the signal swing V_in 0..Vdd. Load = c_gates (one S2LAL buffer, 3 one-fin gates) + \
c_device (the TG's own output capacitance, .ac, largest at V_in 0, Vdd/2, Vdd) + c_net (the \
node's extracted capacitance in the reference cell), on the TG side with the larger \
c_device + c_net; no wiring between stages (#17). lvt_tt rows: gate-only load, as in #86. \
This table is the measured record of ngspice runs, which CI cannot run: the source of its facts in the repo (not a generated file, PLAYBOOK §4); a new sweep is a new measurement; scripts/generate/all.sh reads this file.";

/// Run every flavor, corner and TG size, and the summary rows.
fn run(t: &Path) -> Result<(Vec<Size>, Vec<Row>), String> {
    // sequential: each run takes milliseconds, and parallel ngspice
    // processes oversubscribe the cores (ngspice uses OpenMP)
    let mut sizes: Vec<Size> = Vec::new();
    let mut rows = Vec::new();
    for flavor in FLAVORS {
        let c_gates = s2lal_load::BUFFER_GATES as f64 * s2lal_load::gate_cap(t, flavor, 3)?;
        for corner in CORNERS {
            let case = Case::load(t, flavor, corner)?;
            let shift = case.fit()?;
            eprintln!("{} {corner}: dvtshift {shift:?}", flavor.lib());
            for (k, (_, nfin)) in REFERENCE_CELLS.iter().enumerate() {
                let (cell, tg) = pex_tg::reference(t, flavor, *nfin)?;
                let b = Bench::new(case.clone(), shift, tg.tg())?;
                if sizes.len() <= k {
                    let base = cell.split("_ASAP7").next().unwrap_or(&cell).to_string();
                    sizes.push(Size {
                        cell: base,
                        nfin: *nfin,
                        cases: Vec::new(),
                    });
                }
                for temp in TEMPS {
                    sizes[k].cases.push(tgate_sweep::run_case(&b, temp, &VDDS)?);
                }
                let name = sizes[k].cell.clone();
                rows.push(summary_row(&b, FIT, &name, c_gates, Some(tg.c_net))?);
            }
            let before = Bench::lvt_tt_bare(t, flavor, corner)?;
            rows.push(summary_row(&before, LVT_TT, BARE, c_gates, None)?);
        }
    }
    Ok((sizes, rows))
}

/// The summary row of bench `b` at its Liberty temperature and
/// [`tgate_tau::VDD`]. With the cell's net capacitances `c_net` the load
/// adds the TG's own capacitance and the net's on the output side (the
/// side with the larger sum); without, it is the gate-only #86 load.
fn summary_row(
    b: &Bench,
    shift: &str,
    tg: &str,
    c_gates: f64,
    c_net: Option<[f64; 2]>,
) -> Result<Row, String> {
    let temp = b.liberty_temp();
    let (c_device, c_node) = match c_net {
        Some(net) => {
            let mut best = (0.0, 0.0);
            for (side, cn) in net.iter().enumerate() {
                let cd =
                    tgate_cap::max_over_swing(&b.tools.tools, &b.tg, tgate_tau::VDD, temp, side)?;
                if cd + cn > best.0 + best.1 {
                    best = (cd, *cn);
                }
            }
            best
        }
        None => (0.0, 0.0),
    };
    let c = b.run(&b.sweep(tgate_tau::VDD, temp))?;
    let m = tgate_sweep::summary(&c);
    let g_max = c.chain[0].iter().copied().fold(0.0, f64::max);
    let v = Values {
        temp,
        nfin: b.tg.nfin(),
        shift: b.shift,
        contact: b.tg.contact,
        r_on: (1.0 / g_max, m.r_mid, m.worst[0].r),
        c_load: (c_gates, c_device, c_node),
    };
    Ok(tgate_tau::row(b.flavor.lib(), &b.corner, shift, tg, &v))
}

fn kohm(r: f64) -> String {
    format!("{:.2}", r / 1e3)
}

fn report(sizes: &[Size], rows: &[Row]) -> Result<String, String> {
    let mut s = String::new();
    let sweep = Sweep::new(VDDS[VDDS.len() - 1], 25.0);
    let temps: Vec<String> = TEMPS.iter().map(|t| t.to_string()).collect();
    let cells: Vec<String> = sizes
        .iter()
        .map(|z| {
            format!(
                "{} fin{} ({})",
                z.nfin,
                if z.nfin == 1 { "" } else { "s" },
                z.cell
            )
        })
        .collect();
    let _ = writeln!(
        s,
        "# Transmission-gate on-resistance (issues #86, #94)\n\n\
One TG = the NMOS and PMOS of a cell's TG, as extracted: {}; L = 20 nm, NMOS gate at Vdd, \
PMOS gate at 0, bodies at the rails. Each device has its own source/drain contact resistance \
from the cell's PEX networks (N/P_src_drn, V0LISD, LISD and M1: half the resistance between \
the NMOS and the PMOS contact of each net, per device). Cards: each flavor and corner with its \
own dvtshift pair, fitted to its INVx1 Liberty leakage (table below). \
R_on = 2·dv / (I(V_in−dv) − I(V_in+dv)) with dv = {} mV, V_in from 0 to Vdd in {} mV steps.\n\n\
Every corner card (TT, FF, SS) at every temperature of the industrial range, {} °C, at the \
swept supply. The ASAP7 Liberty files are characterized only at TT 25 °C, FF 0 °C and \
SS 100 °C; the cards state no temperature validity limit (tnom 25 °C), so the other \
corner-temperature pairs use the models outside their library's characterization. \
\"Worst case\" below is over all corners and temperatures of a flavor.\n\n\
|Vt|: constant current I_crit = {:.0} nA × W_eff/L at |Vds| = {:.0} mV on the INVx1 devices \
(3 fins), source and body at 0. Collapse: the highest swept Vdd whose worst-point \
R_on exceeds {COLLAPSE_FACTOR}× the same case's value at 0.70 V (log-interpolated crossing \
in brackets).\n\n\
## τ_stage = R_on · C_load per case (Liberty temperature, Vdd {:.2} V)\n\n\
C_load = gates (one S2LAL buffer, 3 one-fin gates) + device (the TG's own capacitance on its \
output node, largest over the swing) + net (the node's extracted capacitance in the reference \
cell); NO wiring between stages (#17). The 3-fin rows use the same 3-gate fan-out: they are \
not a speed-up, since a 3-fin TG serves larger loads. Split bound: the contact split puts each \
device within ±R_np/2 per net of the value used. #86: the LVT TT shifts on every case, bare \
1-fin devices and the gate-only load. ΔR_on max: this row's highest R_on against #86's.\n\n{}",
        cells.join(", "),
        sweep.dv * 1e3,
        sweep.step * 1e3,
        temps.join(", "),
        threshold::I0 * 1e9,
        threshold::VDS * 1e3,
        tgate_tau::VDD,
        tgate_tau::table(rows)?
    );
    for z in sizes {
        let _ = writeln!(s, "\n# TG of {} fin(s) ({})", z.nfin, z.cell);
        body(&mut s, &z.cases);
    }
    Ok(s)
}

fn body(s: &mut String, results: &[CaseResult]) {
    let vdds: Vec<String> = VDDS.iter().map(|v| format!("{v:.2}")).collect();
    let _ = writeln!(
        s,
        "\n## Worst case per flavor\n\n\
| flavor | max Vtn (V) | max \\|Vtp\\| (V) | 2·max\\|Vt\\| (V) | highest collapse Vdd (V) |\n\
|---|---|---|---|---|"
    );
    let at = |c: &CaseResult| format!("{} {} °C", c.corner, c.temp);
    let by_flavor = |f| -> Vec<&CaseResult> { results.iter().filter(|c| c.flavor == f).collect() };
    for flavor in FLAVORS {
        let cases = by_flavor(flavor);
        let max_by = |key: &dyn Fn(&CaseResult) -> f64| {
            cases
                .iter()
                .copied()
                .max_by(|a, b| key(a).total_cmp(&key(b)))
        };
        let (Some(n), Some(p)) = (max_by(&|c| c.threshold.vtn), max_by(&|c| c.threshold.vtp))
        else {
            continue;
        };
        let collapse = cases
            .iter()
            .filter_map(|c| c.collapse.map(|x| (x, *c)))
            .max_by(|a, b| a.0.crossing.total_cmp(&b.0.crossing))
            .map_or("< 0.40".to_string(), |(x, c)| {
                format!("{:.2} ({:.3}), {}", x.grid, x.crossing, at(c))
            });
        let _ = writeln!(
            s,
            "| {} | {:.3} ({}) | {:.3} ({}) | {:.3} | {collapse} |",
            flavor.lib(),
            n.threshold.vtn,
            at(n),
            p.threshold.vtp,
            at(p),
            2.0 * n.threshold.vtn.max(p.threshold.vtp),
        );
    }
    let _ = writeln!(
        s,
        "\n## Lowest supply per flavor: ratio rule (data)\n\n\
For each factor, the lowest swept Vdd at which every corner and temperature keeps, at that \
Vdd and every higher swept one, its worst-point R_on within the factor times its own value \
at 0.70 V; and the largest worst-point R_on over all corners and temperatures there. \
\"≤ 0.40\": no case exceeds the factor in the swept range.\n\n\
| flavor | factor | lowest Vdd (V) | worst R_on there (kΩ) |\n|---|---|---|---|"
    );
    for flavor in FLAVORS {
        let r: Vec<Vec<f64>> = by_flavor(flavor).iter().map(|c| c.worst_r()).collect();
        let env = tgate_sweep::envelope(&r);
        for factor in FACTORS {
            let i = tgate_sweep::lowest_by_ratio(&r, factor);
            let _ = writeln!(
                s,
                "| {} | {factor} | {} | {} |",
                flavor.lib(),
                lowest(i),
                env.get(i).map_or("–".into(), |&r| kohm(r))
            );
        }
    }
    let levels: Vec<String> = LEVELS.iter().map(|l| format!("≤ {} kΩ", l / 1e3)).collect();
    let _ = writeln!(
        s,
        "\n## Lowest supply per flavor: absolute levels (data)\n\n\
Worst-point R_on, worst over all corners and temperatures (kΩ), at each swept Vdd; then the \
lowest swept Vdd from which it stays at or below each level (reporting levels, not targets; \
\"> 0.70\": above the level even at 0.70 V).\n\n\
| flavor | {} | {} |\n|---|{}{}",
        vdds.join(" | "),
        levels.join(" | "),
        "---|".repeat(VDDS.len()),
        "---|".repeat(LEVELS.len())
    );
    for flavor in FLAVORS {
        let r: Vec<Vec<f64>> = by_flavor(flavor).iter().map(|c| c.worst_r()).collect();
        let env = tgate_sweep::envelope(&r);
        let vals: Vec<String> = env.iter().map(|&r| kohm(r)).collect();
        let lows: Vec<String> = LEVELS
            .iter()
            .map(|&l| lowest(tgate_sweep::lowest_under(&env, l)))
            .collect();
        let _ = writeln!(
            s,
            "| {} | {} | {} |",
            flavor.lib(),
            vals.join(" | "),
            lows.join(" | ")
        );
    }
    let _ = writeln!(
        s,
        "\n## Detail: thresholds and collapse per corner and temperature\n\n\
| flavor | corner | T (°C) | Vtn (V) | \\|Vtp\\| (V) | I_crit n/p (µA) | 2·max\\|Vt\\| (V) | R_worst @0.70 V (kΩ) | collapse Vdd (grid) | collapse Vdd (interp.) |\n\
|---|---|---|---|---|---|---|---|---|---|"
    );
    for c in results {
        let th = &c.threshold;
        let (grid, interp) = c.collapse.map_or(("< 0.40".into(), "–".into()), |x| {
            (format!("{:.2}", x.grid), format!("{:.3}", x.crossing))
        });
        let r07 = c.points.last().map_or(f64::NAN, |p| p.summary.worst[0].r);
        let _ = writeln!(
            s,
            "| {} | {} | {} | {:.3} | {:.3} | {:.3}/{:.3} | {:.3} | {} | {grid} | {interp} |",
            c.flavor.lib(),
            c.corner,
            c.temp,
            th.vtn,
            th.vtp,
            th.icrit_n * 1e6,
            th.icrit_p * 1e6,
            2.0 * th.vtn.max(th.vtp),
            kohm(r07)
        );
    }
    detail(s, results);
}

/// The swept supply at index `i` for the lowest-supply tables: "≤ 0.40" at
/// the lowest, "> 0.70" past the highest.
fn lowest(i: usize) -> String {
    match VDDS.get(i) {
        Some(v) if i == 0 => format!("≤ {v:.2}"),
        Some(v) => format!("{v:.2}"),
        None => format!("> {:.2}", VDDS[VDDS.len() - 1]),
    }
}

/// The per-supply detail table.
fn detail(s: &mut String, results: &[CaseResult]) {
    let _ = writeln!(
        s,
        "\n## Detail: on-resistance per corner, temperature and supply\n\n\
Worst = largest R_on over V_in, and where. Mid = R_on at V_in = Vdd/2. Shares = NMOS-only and \
PMOS-only conductance over the TG's. Lin. = max |G(dv/2)/G(dv) − 1|. k = 2, 3: chains of k \
TGs; dev = R_k,worst / (k·R_1,worst) − 1, max dev = max over V_in of |R_k/(k·R_1) − 1|.\n\n\
| flavor | corner | T (°C) | Vdd | R_worst (kΩ) | at V_in | R_mid (kΩ) | R(0) (kΩ) | R(Vdd) (kΩ) | n share @0 | p share @Vdd | n/p share @worst | lin. (%) | k=2 worst (kΩ) @V_in | k=2 dev (%) | k=3 worst (kΩ) @V_in | k=3 dev (%) | max dev k=2/k=3 (%) |\n\
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for c in results {
        for p in &c.points {
            let m = &p.summary;
            let _ = writeln!(
                s,
                "| {} | {} | {} | {:.2} | {} | {:.2} | {} | {} | {} | {:.3} | {:.3} | {:.2}/{:.2} | {:.3} | {} @{:.2} | {:+.3} | {} @{:.2} | {:+.3} | {:.3}/{:.3} |",
                c.flavor.lib(),
                c.corner,
                c.temp,
                p.vdd,
                kohm(m.worst[0].r),
                m.worst[0].v_in,
                kohm(m.r_mid),
                kohm(m.r_edges.0),
                kohm(m.r_edges.1),
                m.nmos_share_low,
                m.pmos_share_high,
                m.shares_worst.0,
                m.shares_worst.1,
                100.0 * m.linearity,
                kohm(m.worst[1].r),
                m.worst[1].v_in,
                100.0 * m.chain_worst_dev[1],
                kohm(m.worst[2].r),
                m.worst[2].v_in,
                100.0 * m.chain_worst_dev[2],
                100.0 * m.chain_dev[1],
                100.0 * m.chain_dev[2],
            );
        }
    }
}

fn csv(sizes: &[Size]) -> String {
    let mut s = String::from(
        "nfin,flavor,corner,temp_c,vdd,v_in,r_tg_ohm,g_nmos_s,g_pmos_s,r_k2_ohm,r_k3_ohm\n",
    );
    for z in sizes {
        for c in &z.cases {
            for p in &c.points {
                let k = &p.curve;
                for i in 0..k.v_in.len() {
                    let _ = writeln!(
                        s,
                        "{},{},{},{},{:.2},{:.3},{:.6e},{:.6e},{:.6e},{:.6e},{:.6e}",
                        z.nfin,
                        c.flavor.lib(),
                        c.corner,
                        c.temp,
                        p.vdd,
                        k.v_in[i],
                        1.0 / k.chain[0][i],
                        k.nmos[i],
                        k.pmos[i],
                        1.0 / k.chain[1][i],
                        1.0 / k.chain[2][i],
                    );
                }
            }
        }
    }
    s
}
