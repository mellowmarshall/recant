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
use crate::bank_slow_block_symtree_g2::env_usize;
use crate::bank_slow_block_symtree_g2_rule::integrity;
use crate::bank_slow_block_symtree_g3::{
    DEFAULT_STORE, GIB, PLAN, SEED, copy_missing, coupled_ctx, rot_logic, store,
};
use crate::bank_slow_parity_unit::{GOLDEN_DC_NA, GOLDEN_UC};
use recant_spice::bank_cosim_rot::LEG_8;
use recant_spice::bank_g3_pass2b::{self as pb, Reading, mean};
use recant_spice::bank_slow_block as sb;
use recant_spice::bank_slow_parity::{M, ROW};
use recant_spice::bank_slow_parity_run::{ParityRun, cycles_tsv, drives_tsv, run, seam_flank};
use recant_spice::ngspice_budget::{Ledger, recording};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) const OUT: &str = "/data/Dev/recant/scratch-g3-parity-smoke";
const UNPERTURBED: &str = "/data/Dev/recant/scratch-g3-unperturbed/unperturbed-seg2.tsv";
/// Pre-registered T0 smoke seam bar (#774): every restart from `c32` onward
/// (window `c32` and `FinBallast` onset `c48` included, 8-cycle flanks) must
/// stay at or below `1.5×`, stricter than Gate 2/3's `Integrity::MAX_SEAM`.
const T0_MAX_SEAM: f64 = 1.5;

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
    let total = l.cycles[0].len();
    for g in &l.segments {
        let lg = g.logic.as_ref();
        let ok_units = lg.map_or(0, |g| g.units.iter().filter(|u| u.functional()).count());
        let n_units = lg.map_or(0, |g| g.units.len());
        let line = format!(
            "T0 seg {}: cached {}, wall {:.1} s, peak {:.3} GiB, jump {:?}, units {ok_units}/{n_units}, used {:?}",
            g.first,
            g.cached,
            g.meta.wall,
            g.meta.peak as f64 / GIB,
            g.jump,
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
    }
    for at in l.segments.iter().map(|g| g.first).filter(|&a| a >= M) {
        let Some(x) = seam_flank(d, &l.cycles, at, LEG_8.cycles) else {
            continue;
        };
        let line = format!(
            "T0 seam {at} ({}-cycle flanks): amp {:.2}x {:?}, deg {:.2}x {:?}",
            LEG_8.cycles, x.amp_ratio, x.amp, x.deg_ratio, x.deg
        );
        eprintln!("### {line}");
        s.push_str(&format!("{line}\n"));
        if !(x.amp_ratio.is_finite()
            && x.deg_ratio.is_finite()
            && x.amp_ratio <= T0_MAX_SEAM
            && x.deg_ratio <= T0_MAX_SEAM)
        {
            f.push(line);
        }
    }
    let ig = integrity(d, l, (fb, total), ledger);
    let logic = ig.logic && rot_logic(l);
    let (ig_fails, _) = ig.parity_fails(r, total, logic);
    s.push_str(&format!(
        "T0 integrity: res {:.3e}, jump {:.3e} V, judged passive seam {:.2}x, logic {logic}, failures {ig_fails:?}\n",
        ig.res, ig.jump, ig.seams
    ));
    f.extend(ig_fails);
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
    copy_missing(Path::new(DEFAULT_STORE), &dir);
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

#[test]
fn t0_seam_bar_rejects_1p59x_at_c48_while_integrity_passes() {
    use crate::bank_slow_block_symtree_g3_go::{design, pair};
    use crate::bank_slow_parity_unit::steps_and_law;
    use recant_spice::{
        bank::{Cx, ORDER},
        bank_ballast::{self as bb, FinBallast},
        bank_ballast_deck::BalCycle,
        bank_cosim::{CoCycle, Drive},
        bank_cosim_rot::segment_chain,
        bank_slow::STROBES,
        bank_slow_block::{Jump, Looped, SegRun},
        bank_slow_block_seg::{Meta, PhaseCycle},
        bank_slow_parity::ParityCtl,
        bank_slow_parity_run::Update,
        bank_trace::Stage,
        lal2_chain_logic::{Logic, UnitLogic},
        lal2_chain_run::unit_names,
    };

    let (d, _) = design();
    let st = Stage::of_data().unwrap();
    let fb = FinBallast::new(&bb::trace(), 64, &st, (&pair().nmos, d.pick.vdd)).unwrap();
    assert!(fb.toggles(48) > 0, "c48 must be a FinBallast onset");
    let (_, law) = steps_and_law();
    let units = unit_names(&segment_chain(0, PLAN).unwrap())
        .into_iter()
        .map(|name| UnitLogic {
            name,
            start: 0.0,
            swing: 0.0,
            track: 0.0,
            rule: 0.0,
        })
        .collect();
    let logic = Logic { units };
    let mut base_v = vec![Cx::default(); ORDER + 1];
    base_v[0] = Cx::new(0.5 * d.pick.vdd, 0.0);
    for k in d.bank.harmonics() {
        base_v[k] = d.target(k);
    }
    let bal = BalCycle {
        delivered: 0.0,
        recovered: 0.0,
        gate: 0.0,
        gate_net: 0.0,
    };
    let upd = Update {
        cycle: 31,
        window: true,
        sums: [0.0; 2],
        ctl: ParityCtl::new(law),
        a: [[0.0; 11]; 8],
    };
    let drv = Drive {
        j: Vec::new(),
        dc: 0.0,
    };
    let ledger = Ledger::default();
    let eval = |bump_at: Option<usize>| {
        let mk_cycle = |ph: usize, c: usize| {
            let mut v = base_v.clone();
            let bump = if ph == 0 && bump_at.is_some_and(|at| c >= at) {
                0.59e-3
            } else {
                0.0
            };
            v[3] = v[3].scale(1.0 + 1e-3 * c as f64 + bump);
            let co = CoCycle {
                v,
                wave: 0.0,
                band: 0.0,
                res: 0.0,
                delivered: 1.0,
                recovered: 1.0,
                block: (0.0, 0.0),
                sustained: 0.0,
                stored: (0.0, 0.0),
            };
            PhaseCycle {
                co,
                strobed: vec![0.0; STROBES],
            }
        };
        let cycles = (0..8)
            .map(|ph| (0..64).map(|c| mk_cycle(ph, c)).collect())
            .collect();
        let meta = Meta {
            wall: 800.0,
            peak: 0,
            points: 0,
        };
        let jump0 = Jump {
            bank: 0.0,
            block: 0.0,
            ballast: 0.0,
        };
        let segments = [0, 16, 32, 40, 48, 56]
            .into_iter()
            .map(|first| SegRun {
                first,
                meta,
                cached: first < M,
                jump: (first > 0).then_some(jump0),
                logic: Some(logic.clone()),
            })
            .collect();
        let looped = Looped {
            cycles,
            drives: vec![vec![drv.clone(); 6]; 8],
            held: vec![None; 8],
            segments,
            ballast: vec![vec![bal; 64]; 8],
        };
        let r = ParityRun {
            looped,
            log: vec![upd.clone(); 5],
            holds: vec![(0, 0); 8],
        };
        let ig = integrity(&d, &r.looped, (&fb, 64), &ledger);
        let (ig_f, dropped) = ig.parity_fails(&r, 64, ig.logic && rot_logic(&r.looped));
        let (mut f, mut s) = (Vec::new(), String::new());
        t0(&d, &r, &fb, &ledger, &mut f, &mut s);
        (ig.term_fails(true), ig_f, dropped, f)
    };
    // 1.59x seam at c48 (FinBallast onset) and c32 (window): Integrity passes, T0 is NO-GO.
    for at in [48, 32] {
        let (terms, ig_f, dropped, f) = eval(Some(at));
        assert!(
            terms.is_empty() && ig_f.is_empty() && dropped == 1,
            "c{at}: {terms:?} {ig_f:?} {dropped}"
        );
        assert_eq!(f.len(), 1, "c{at}: {f:?}");
        let want = format!("T0 seam {at} (8-cycle flanks): amp 1.59x");
        assert!(f[0].starts_with(&want), "c{at}: {}", f[0]);
    }
    // Smooth run (all seams 1.00x <= 1.5x) passes T0 (GO).
    let (terms0, ig0, dropped0, f0) = eval(None);
    assert!(
        terms0.is_empty() && ig0.is_empty() && dropped0 == 1 && f0.is_empty(),
        "{terms0:?} {ig0:?} {dropped0} {f0:?}"
    );
}
