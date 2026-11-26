//! Issue #774 Gate 3c, Law (b) S9/S10: the pre-registered 32-cycle
//! closed-loop smoke check (`c = 32 .. 63`, four 8-cycle segments, seed 0)
//! of the parity-mode run ([`recant_spice::bank_slow_parity_run`]) on a
//! scratch copy of Gate 3's store (`RECANT_G3_STORE`, never the original):
//! seg 0 and seg 1 are its stored segments (runs refused). Writes the
//! per-cycle TSV, the drive log and the summary to [`OUT`], then judges
//! T0 (integrity), T1 (the controller's first update), T2 (the plant
//! model, `D = smoke − unperturbed` when [`UNPERTURBED`] is there) and T3
//! (the sanity envelope over `c = 48 .. 63`).
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_ballast::harmonics;
use crate::bank_slow_block_ballast_cal::ballast_checks;
use crate::bank_slow_block_symtree_g2::env_usize;
use crate::bank_slow_block_symtree_g2_rule::logic_table;
use crate::bank_slow_block_symtree_g3::{DEFAULT_STORE, PLAN, SEED, coupled_ctx, store};
use crate::bank_slow_parity_unit::{GOLDEN_DC_NA, GOLDEN_UC};
use recant_spice::bank_cosim_rot::{LEG_8, covers_slices, segment_chain};
use recant_spice::bank_g3_pass2b::{self as pb, Reading};
use recant_spice::bank_slow_block as sb;
use recant_spice::bank_slow_parity::ROW;
use recant_spice::bank_slow_parity_run::{ParityRun, cycles_tsv, drives_tsv, run, seam_flank};
use recant_spice::ngspice_budget::{Ledger, check, recording};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) const OUT: &str = "/data/Dev/recant/scratch-g3-parity-smoke";
const UNPERTURBED: &str = "/data/Dev/recant/scratch-g3-unperturbed/unperturbed-seg2.tsv";

/// Copy every file of `from` missing in `to` (recursively).
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let q = to.join(p.file_name().unwrap());
        if p.is_dir() {
            copy_tree(&p, &q);
        } else if !q.exists() {
            std::fs::copy(&p, &q).unwrap();
        }
    }
}

pub(crate) fn mean(x: impl Iterator<Item = f64>) -> f64 {
    let v: Vec<f64> = x.collect();
    v.iter().sum::<f64>() / v.len() as f64
}

/// The least-squares slope of `y` over its index, per index.
fn slope(y: &[f64]) -> f64 {
    let n = y.len() as f64;
    let xm = (n - 1.0) / 2.0;
    let ym = y.iter().sum::<f64>() / n;
    let num: f64 = y
        .iter()
        .enumerate()
        .map(|(i, v)| (i as f64 - xm) * (v - ym))
        .sum();
    num / y
        .iter()
        .enumerate()
        .map(|(i, _)| (i as f64 - xm).powi(2))
        .sum::<f64>()
}

/// A band check: pushes a failure unless `lo <= x <= hi`.
fn band(f: &mut Vec<String>, log: &mut String, what: &str, x: f64, (lo, hi): (f64, f64)) {
    let ok = (lo..=hi).contains(&x);
    let line = format!(
        "{what}: {x:.4} in [{lo}, {hi}] {}",
        if ok { "ok" } else { "FAIL" }
    );
    eprintln!("### {line}");
    log.push_str(&line);
    log.push('\n');
    if !ok {
        f.push(line);
    }
}

/// `(dv0, h_odd, v_l)` per `(ph, c)` of the unperturbed control, V.
fn unperturbed(path: &Path) -> Option<BTreeMap<(usize, usize), [f64; 3]>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut m = BTreeMap::new();
    for l in text.lines().skip(1) {
        let w: Vec<&str> = l.split('\t').collect();
        let x = |i: usize| w[i].parse::<f64>().unwrap();
        m.insert(
            (w[0].parse().unwrap(), w[1].parse().unwrap()),
            [x(2), x(3), x(4)],
        );
    }
    Some(m)
}

fn t0(
    d: &recant_spice::bank::Design,
    r: &ParityRun,
    fb: &recant_spice::bank_ballast::FinBallast,
    ledger: &Ledger,
    f: &mut Vec<String>,
    s: &mut String,
) {
    let l = &r.looped;
    for g in &l.segments {
        let lg = g.logic.as_ref();
        let names: Vec<String> = lg.map_or(Vec::new(), |g| {
            g.units.iter().map(|u| u.name.clone()).collect()
        });
        let ok_units = lg.map_or(0, |g| g.units.iter().filter(|u| u.functional()).count());
        let line = format!(
            "T0 seg {}: cached {}, wall {:.1} s, peak {:.3} GiB, jump {:?}, units {ok_units}/{}, used {:?}",
            g.first,
            g.cached,
            g.meta.wall,
            g.meta.peak as f64 / (1u64 << 30) as f64,
            g.jump,
            names.len(),
            lg.map(|g| g.used())
        );
        eprintln!("### {line}");
        s.push_str(&format!("{line}\n"));
        if g.first < 32 && !g.cached {
            f.push(format!("T0 seg {} was not a store hit", g.first));
        }
        if !g.cached && g.meta.wall > 1150.0 {
            f.push(format!(
                "T0 seg {} wall {:.0} s > 1,150",
                g.first, g.meta.wall
            ));
        }
        if g.jump
            .is_some_and(|j| j.bank.max(j.block).max(j.ballast) > 1e-6)
        {
            f.push(format!("T0 seg {} .ic jump {:?} > 1e-6 V", g.first, g.jump));
        }
        let lg_ok = lg.is_some_and(|g| g.functional() && g.used() <= 1.0);
        if !(lg_ok
            && ok_units == 36
            && names.len() == 36
            && covers_slices(&segment_chain(0, PLAN).unwrap(), &names))
        {
            f.push(format!(
                "T0 seg {} logic {ok_units}/{} units",
                g.first,
                names.len()
            ));
        }
    }
    for at in l.segments.iter().map(|g| g.first).filter(|a| *a >= 32) {
        let Some(x) = seam_flank(d, &l.cycles, at, LEG_8.cycles) else {
            continue;
        };
        let line = format!(
            "T0 seam {at} (8-cycle flanks): amp {:.2}x {:?}, deg {:.2}x {:?}",
            x.amp_ratio, x.amp, x.deg_ratio, x.deg
        );
        eprintln!("### {line}");
        s.push_str(&format!("{line}\n"));
        if x.amp_ratio.max(x.deg_ratio) > 1.5 {
            f.push(line);
        }
    }
    let res = harmonics(d, l)
        .iter()
        .map(|x| x.2.abs())
        .fold(0.0, f64::max);
    if res > 1e-4 {
        f.push(format!("T0 res {res:e} > 1e-4"));
    }
    let mut more = ballast_checks(l, fb, l.cycles[0].len());
    more.extend(check(ledger).1);
    more.extend(recant_spice::ngspice::audit().1);
    if !logic_table(l) {
        more.push("T0 a segment's logic failed".into());
    }
    s.push_str(&format!("T0 res {res:.3e}, other failures {more:?}\n"));
    f.extend(more);
}

fn t1(r: &ParityRun, d0: f64, f: &mut Vec<String>, s: &mut String) {
    let u = &r.log[0];
    let dc: Vec<f64> = u.a.iter().map(|a| a[0] * d0 * 1e9).collect();
    let line = format!(
        "T1 c {}: sums {:?}, uC {:?}, DC nA {dc:.4?}",
        u.cycle, u.sums, u.ctl.uc
    );
    eprintln!("### {line}");
    s.push_str(&format!("{line}\n"));
    let ok = u.cycle == 31
        && u.window
        && u.sums == [42.0, 88.0]
        && (0..2).all(|q| (u.ctl.uc[q] - GOLDEN_UC[q]).abs() <= 1e-5)
        && (0..8).all(|p| (dc[p] - GOLDEN_DC_NA[p]).abs() <= 1e-3);
    if !ok {
        f.push(format!("T1 failed: {line}"));
    }
}

fn t2(rd: &[Vec<Reading>], r: &ParityRun, f: &mut Vec<String>, s: &mut String) {
    let Some(u) = unperturbed(Path::new(UNPERTURBED)) else {
        eprintln!("### T2 skipped: no {UNPERTURBED}");
        s.push_str("T2 skipped\n");
        return;
    };
    // D per rail and cycle, mV: [dV0, H_odd, V_L, V_H]
    let dd = |p: usize, c: usize| {
        let (x, b) = (&rd[p][c], u[&(p, c)]);
        let v = [x.dv0 - b[0], x.h_odd - b[1], x.v_l() - b[2]];
        [v[0], v[1], v[2], v[0] - v[1]].map(|y| y * 1e3)
    };
    let pm = |q: usize, c: usize, i: usize| mean((0..4).map(|j| dd(q + 2 * j, c)[i]));
    let vh39 = [pm(0, 39, 3), pm(1, 39, 3)];
    band(f, s, "T2 even DV_H c39 mV", vh39[0], (0.034, 0.070));
    band(f, s, "T2 odd DV_H c39 mV", vh39[1], (0.071, 0.147));
    band(f, s, "T2 odd/even DV_H c39", vh39[1] / vh39[0], (1.6, 2.7));
    for (q, (want, lo, hi)) in [(6.5, 0.012, 0.036), (13.6, 0.030, 0.066)]
        .into_iter()
        .enumerate()
    {
        let name = ["even", "odd"][q];
        let sl = slope(&(36..40).map(|c| pm(q, c, 3)).collect::<Vec<_>>()) * 1e3;
        band(
            f,
            s,
            &format!("T2 {name} DV_H slope c36..39 µV/cyc"),
            sl,
            (0.65 * want, 1.35 * want),
        );
        band(
            f,
            s,
            &format!("T2 {name} DdV0 mean c36..39 mV"),
            mean((36..40).map(|c| pm(q, c, 0))),
            (lo, hi),
        );
        // c40..47 against Σ g_ch × the parity-mean drive after c = 39
        let a = &r
            .log
            .iter()
            .find(|x| x.cycle == 39)
            .expect("the c = 39 step")
            .a;
        let g =
            |p: usize| ROW[0] * a[p][0] + (0..5).map(|k| ROW[1 + k] * a[p][1 + 2 * k]).sum::<f64>();
        let pred = mean((0..4).map(|j| g(q + 2 * j))) * 1e3;
        let sl = slope(&(40..48).map(|c| pm(q, c, 3)).collect::<Vec<_>>()) * 1e3;
        band(
            f,
            s,
            &format!("T2 {name} DV_H slope c40..47 / Σ g·drive ({pred:.3} µV/cyc)"),
            sl / pred,
            (0.65, 1.35),
        );
    }
    for p in 0..8 {
        band(
            f,
            s,
            &format!("T2 φ{p} DV_H c39 mV (> 0)"),
            dd(p, 39)[3],
            (1e-12, f64::INFINITY),
        );
        let m = |i: usize| mean((36..40).map(|c| dd(p, c)[i]));
        band(
            f,
            s,
            &format!("T2 φ{p} DH_odd mean c36..39 mV (< 0)"),
            m(1),
            (f64::NEG_INFINITY, -1e-12),
        );
        band(
            f,
            s,
            &format!("T2 φ{p} DV_L mean c36..39 mV"),
            m(2),
            (-0.015, 0.030),
        );
    }
}

fn t3(rd: &[Vec<Reading>], r: &ParityRun, f: &mut Vec<String>, s: &mut String) {
    let w = 48..64;
    let m = |p: usize, g: fn(&Reading) -> f64, w: std::ops::Range<usize>| {
        mean(w.map(|c| g(&rd[p][c]))) * 1e3
    };
    let worst =
        |g: fn(&Reading) -> f64| (0..8).map(|p| m(p, g, w.clone()).abs()).fold(0.0, f64::max);
    band(
        f,
        s,
        "T3 worst |mean dV0| c48..63 mV",
        worst(|x| x.dv0),
        (0.0, 0.23),
    );
    band(
        f,
        s,
        "T3 worst |mean H_odd| c48..63 mV",
        worst(|x| x.h_odd),
        (0.0, 0.22),
    );
    for q in 0..2 {
        let vh = mean((0..4).map(|j| m(q + 2 * j, Reading::v_h, 56..64)));
        band(
            f,
            s,
            &format!("T3 {} V_H c56..63 mV", ["even", "odd"][q]),
            vh,
            (-0.29, 0.34),
        );
    }
    for p in 0..8 {
        band(
            f,
            s,
            &format!("T3 φ{p} V_L mean c48..63 mV"),
            m(p, Reading::v_l, w.clone()),
            (-0.13, 0.09),
        );
    }
    let a = r.log.iter().flat_map(|u| u.a.iter());
    let dc = a.clone().map(|x| x[0].abs()).fold(0.0, f64::max);
    let harm = a
        .flat_map(|x| x[1..].iter().map(|v| v.abs()))
        .fold(0.0, f64::max);
    band(f, s, "T3 max |DC| d0", dc, (0.0, 5.7));
    band(f, s, "T3 max |harm| steps", harm, (0.0, 3.5));
    for c in [32, 40, 48, 56] {
        let st = (0..8)
            .map(|p| (rd[p][c].dv0 - rd[p][c - 1].dv0).abs())
            .fold(0.0, f64::max)
            * 1e3;
        if c >= 48 {
            band(
                f,
                s,
                &format!("T3 max dV0 step at c{c} mV"),
                st,
                (0.0, 0.33),
            );
        } else {
            s.push_str(&format!("dV0 step at c{c}: {st:.4} mV (logged)\n"));
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools: four 8-cycle ngspice segments (~1 h)"]
fn bank_slow_parity_smoke() {
    let dir = store();
    assert_ne!(
        dir,
        PathBuf::from(DEFAULT_STORE),
        "RECANT_G3_STORE must be a scratch store"
    );
    copy_tree(Path::new(DEFAULT_STORE), &dir);
    let total = env_usize("RECANT_PARITY_CYCLES", 64);
    assert!((64..=PLAN).contains(&total), "{total} cycles");
    let ledger = Ledger::default();
    let cx = coupled_ctx();
    let mut cx8 = coupled_ctx();
    cx8.leg = Some(LEG_8);
    let d = &cx.design;
    let (p, fb, _) = crate::bank_slow_block_symtree_g3b::exact_plant(&cx, &ledger);
    let steps = LAW.steps(&LOOP, d, cx.stage.tau, &sb::BLOCK);
    let seg_dir = dir.join("bank-slow-block-symtree-g3");
    let r = recording(&ledger, || {
        run(
            &p,
            &cx8,
            (&LOOP, &steps),
            (total, SEED, 32),
            &seg_dir,
            |g, _| {
                eprintln!(
                    "### seg {}: cached {}, wall {:.1} s, jump {:?}",
                    g.first, g.cached, g.meta.wall, g.jump
                );
            },
        )
    })
    .unwrap();
    std::fs::create_dir_all(OUT).unwrap();
    std::fs::write(
        Path::new(OUT).join("smoke-cycles.tsv"),
        cycles_tsv(d, &r.looped.cycles),
    )
    .unwrap();
    std::fs::write(
        Path::new(OUT).join("smoke-drives.tsv"),
        drives_tsv(&r.log, steps.0),
    )
    .unwrap();
    let none = vec![recant_spice::bank::Cx::default(); 10];
    let rd: Vec<Vec<Reading>> = r
        .looped
        .cycles
        .iter()
        .map(|c| c.iter().map(|y| pb::reading(d, &y.co.v, &none)).collect())
        .collect();
    let (mut f, mut s) = (Vec::new(), String::new());
    t0(d, &r, &fb, &ledger, &mut f, &mut s);
    t1(&r, steps.0, &mut f, &mut s);
    t2(&rd, &r, &mut f, &mut s);
    t3(&rd, &r, &mut f, &mut s);
    let verdict = if f.is_empty() {
        "GO".to_string()
    } else {
        format!("NO-GO: {}", f.join("; "))
    };
    s.push_str(&format!("GATE 3c LAW (b) SMOKE: {verdict}\n"));
    std::fs::write(Path::new(OUT).join("summary.txt"), &s).unwrap();
    eprintln!("### GATE 3c LAW (b) SMOKE: {verdict}");
    assert!(f.is_empty(), "{}", f.join("\n"));
}
