//! Issue #774 Gate 3b, Step 1: Pass 2b on the 4-way rotated block
//! (`bank_g3_pass2b`, `bank_g3_pass2b_run`) after Gate 3's block-cal,
//! all on `RECANT_G3_STORE` (`bank_slow_block_symtree_g3::store`).
//!
//! - `gate3b_precheck`: no ngspice (every run refused). Each leg's deck:
//!   no ballast gate moves, its kept nodes ([`KEPT`]) and estimate.
//! - `gate3b_step1`: Leg A and Leg B (8 cycles each, one after the
//!   other), the diagnosis gate (halts before `new_seg0` on any miss),
//!   `new_seg0` and its closure bars (6a, 6b, 6c), then Step 1.5's
//!   forecast over 1,000 seeds. The host's load is logged before and
//!   after every run. Panics on NO-GO.
//!
//! Step 2 and Step 3 (`gate3_run`) start from [`exact_plant`].
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_symtree_g3::{self as g3, GIB, PLAN};
use crate::bank_slow_block_symtree_g3b_pins::{KEPT, forecast_rails};
use recant_spice::bank::{Cx, Design};
use recant_spice::bank_ballast::FinBallast;
use recant_spice::bank_block_cal_run::{self as bcr, Frozen, Pass};
use recant_spice::bank_cosim_coupled::Banked;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_cosim_rot::{LABEL, covers_slices, first_segment, segment_chain};
use recant_spice::bank_even::EVENS;
use recant_spice::bank_g3_pass2b::{
    self as pb, Cal, Closure, Diag, LEG_WINDOW, Reading, readings, v_mean,
};
use recant_spice::bank_g3_pass2b_run::{self as pr, LEG, LEGS};
use recant_spice::bank_g3_replay_mc::{self as mc, Coupling, Forecast, Share2};
use recant_spice::bank_slow_block::{self as sb, Plant};
use recant_spice::bank_slow_block_seg::{SEGMENT, Segment};
use recant_spice::bank_slow_cost::COST;
use recant_spice::lal2_chain::Chain;
use recant_spice::lal2_chain_logic::Logic;
use recant_spice::ngspice_budget::{Ledger, MEMORY, check, recording};
use std::path::PathBuf;

/// The store directory of the legs.
fn legs_dir() -> PathBuf {
    g3::store().join("pass2b")
}

/// The slow-loop segments' store (`old_seg0`, `new_seg0`, Step 2).
fn seg_dir() -> PathBuf {
    g3::store().join("bank-slow-block-symtree-g3")
}

/// The host's load: `uptime`, live ngspice and cargo, `MemAvailable`.
fn host(tag: &str) {
    let out = |c: &str, a: &[&str]| {
        let o = std::process::Command::new(c).args(a).output();
        o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|e| format!("{c}: {e}"))
    };
    let mem = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let avail = mem.lines().find(|l| l.starts_with("MemAvailable"));
    eprintln!(
        "### host {tag}: {} | ngspice [{}] | cargo [{}] | {}",
        out("uptime", &[]),
        out("pgrep", &["-a", "ngspice"]).replace('\n', "; "),
        out("pgrep", &["-c", "cargo"]),
        avail.unwrap_or("MemAvailable ?")
    );
}

/// Pass 2's rail phasors `0 ..= 9` per rail: the target's odd
/// harmonics and the coupled even start (ideal `SIN` rails).
fn pass2_phasors(cx: &Ctx, f: &Frozen, fb: &FinBallast) -> Vec<Vec<Cx>> {
    let d = &cx.design;
    let r = fb.rails(d, &f.rails).unwrap();
    r.iter()
        .map(|x| {
            let mut v = vec![Cx::default(); 10];
            v[0] = Cx::new(0.5 * d.pick.vdd, 0.0);
            for k in d.bank.harmonics() {
                v[k] = d.target(k);
            }
            for (k, e) in EVENS.iter().zip(x.even.unwrap_or_default()) {
                v[*k] = e;
            }
            v
        })
        .collect()
}

fn logic_ok(chain: &Chain, g: &Option<Logic>) -> bool {
    g.as_ref().is_some_and(|g| {
        let n: Vec<String> = g.units.iter().map(|u| u.name.clone()).collect();
        g.functional() && g.used() <= 1.0 && covers_slices(chain, &n)
    })
}

/// Pass 2b: the block-cal's plant, both legs and their calibration.
pub(crate) struct Pass2b {
    pub(crate) pre: Vec<Banked>,
    pub(crate) fb: FinBallast,
    pub(crate) passes: (Pass, Pass),
    pub(crate) p2v: Vec<Vec<Cx>>,
    pub(crate) legs: Vec<(Segment, bool, Option<Logic>)>,
    pub(crate) read: Vec<Vec<Vec<Reading>>>,
    pub(crate) v_b: [f64; 8],
    pub(crate) cal: Cal,
    pub(crate) diag: Diag,
}

fn mv(v: &[f64]) -> Vec<f64> {
    v.iter().map(|x| (x * 1e7).round() / 1e4).collect()
}

/// Run (or read) Pass 2b on `cx` (Gate 3's context) and log it.
pub(crate) fn pass2b(cx: &Ctx, ledger: &Ledger) -> Pass2b {
    let d = &cx.design;
    let fb = g3::ballast(cx);
    let (p1, f, p2) = g3::block_cal(cx, &fb, ledger);
    let pre = bcr::plant_rails(cx, &f, &p2).unwrap();
    let p2v = pass2_phasors(cx, &f, &fb);
    let mut lx = g3::coupled_ctx();
    lx.leg = Some(LEG);
    let dir = legs_dir();
    let mut legs = Vec::new();
    let mut fits = true;
    for (name, di) in LEGS {
        let (_, kept) = pr::leg_deck(&lx, &pre, &fb, (di, PLAN)).unwrap();
        let est = pr::run_bytes(&lx, (LEG.cycles, kept));
        fits &= est <= MEMORY;
        eprintln!(
            "### Leg {name}: kept {kept}, estimate {:.3} GiB",
            est as f64 / GIB
        );
        host(&format!("before Leg {name}"));
        let r = recording(ledger, || pr::run_leg(&lx, &pre, &fb, (di, PLAN, &dir))).unwrap();
        host(&format!("after Leg {name}"));
        eprintln!(
            "### Leg {name}: cached {}, wall {:.0} s, peak {:.3} GiB",
            r.1,
            r.0.meta.wall,
            r.0.meta.peak as f64 / GIB
        );
        legs.push(r);
    }
    let read: Vec<_> = legs
        .iter()
        .map(|l| readings(d, &l.0.cycles, &p2v))
        .collect();
    let (v_a, v_b) = (v_mean(&read[0], LEG_WINDOW), v_mean(&read[1], LEG_WINDOW));
    let dv0_a = pb::window(&read[0], LEG_WINDOW, |r| r.dv0);
    let drives: Vec<_> = pre.iter().map(|r| r.drive.clone()).collect();
    let cal = pb::calibrate(&drives, (&v_a, &v_b), &dv0_a);
    let chain = LEG.chain(0, PLAN).unwrap();
    let (_, bad) = check(ledger);
    let diag = Diag {
        budget: bad.is_empty() && fits,
        wall: [legs[0].0.meta.wall, legs[1].0.meta.wall],
        logic: [logic_ok(&chain, &legs[0].2), logic_ok(&chain, &legs[1].2)],
        v_a,
        g_fast: cal.g_fast,
        recip_v: pb::recip(&read[0], &read[1], Reading::v_l),
        recip_h: pb::recip(&read[0], &read[1], |r| r.h_odd),
        c_dc: pb::c_dc_fit(&read[0], &read[1], cx.timing.cycle()),
        cycle: cx.timing.cycle(),
    };
    log(&read, &cal, &diag, &pre);
    Pass2b {
        pre,
        fb,
        passes: (p1, p2),
        p2v,
        legs,
        read,
        v_b,
        cal,
        diag,
    }
}

/// `old_seg0` from the store (never run: every run refused).
pub(crate) fn old_seg0(cx: &Ctx, b: &Pass2b) -> Segment {
    let _refuse = recant_spice::ngspice::refuse_runs();
    let (s, cached, _) = first_segment(cx, &b.pre, &b.fb, (PLAN, &seg_dir())).unwrap();
    assert!(cached, "old_seg0 was not read from the store");
    s
}

/// `new_seg0`'s pinned-form prediction from `old_seg0` `old` and the legs
/// (Gate 3c's eigenvector bar, `bank_g3_pass2b::predict`).
pub(crate) fn prediction(cx: &Ctx, b: &Pass2b, old: &Segment) -> pb::Pair {
    let r_old = readings(&cx.design, &old.cycles, &b.p2v);
    let t = pb::shares(&b.diag.v_a, &b.v_b);
    pb::predict(&r_old, (&b.read[0], &b.read[1]), &t)
}

/// The predicted (and measured, if any) `dV0` and `H_odd` per window, mV.
pub(crate) fn eigen_log(t: &[f64; 8], pred: &pb::Pair, got: Option<&pb::Pair>) {
    for (w, name) in ["2..4", "8..13"].iter().enumerate() {
        for p in 0..8 {
            let (d, h) = (pred[w][0][p] * 1e3, pred[w][1][p] * 1e3);
            let m = got.map_or(String::new(), |g| {
                let (gd, gh) = (g[w][0][p] * 1e3, g[w][1][p] * 1e3);
                format!(
                    " | measured dV0 {gd:+.4} H_odd {gh:+.4} | off {:+.4} {:+.4}",
                    gd - d,
                    gh - h
                )
            });
            eprintln!(
                "### eigen {name} φ{p} t {:.4}: pred dV0 {d:+.4} H_odd {h:+.4} V_L {:+.4}{m}",
                t[p],
                d + h
            );
        }
    }
}

fn log(read: &[Vec<Vec<Reading>>], cal: &Cal, x: &Diag, pre: &[Banked]) {
    for (leg, r) in ["A", "B"].iter().zip(read) {
        let w = |f: fn(&Reading) -> f64| mv(&pb::window(r, LEG_WINDOW, f));
        eprintln!(
            "### Leg {leg} c 4..8 mV: V_L {:?}; dV0 {:?}; H_odd {:?}; H_even vs 0 (diagnostic) {:?}; H_even vs Pass 2 (ideal SIN rails) {:?}; S_sin {:?}",
            w(Reading::v_l),
            w(|r| r.dv0),
            w(|r| r.h_odd),
            w(|r| r.h_even),
            w(|r| r.h_even_p2),
            w(|r| r.s_sin)
        );
    }
    let na = |v: &[f64]| -> Vec<f64> { v.iter().map(|x| (x * 1e10).round() / 10.0).collect() };
    let us = |v: &[f64]| -> Vec<f64> { v.iter().map(|x| (x * 1e7).round() / 1e4).collect() };
    let i_p2: Vec<f64> = pre.iter().map(|r| r.drive.dc).collect();
    let exact: Vec<f64> = cal.exact.iter().map(|e| e.dc).collect();
    eprintln!(
        "### Pass 2b: G_fast mS {:?}; ΔI_cal nA {:?}; I_p2 nA {:?}; I_dc_exact nA {:?}; raw I_p2 − G dV0_A nA {:?}",
        us(&cal.g_fast),
        na(&cal.di_cal),
        na(&i_p2),
        na(&exact),
        na(&cal.raw)
    );
    eprintln!(
        "### reciprocity c7 − c4 mV: V_L {:?}, H_odd {:?}; wall {:?} s, logic {:?}, budget {}",
        mv(&x.recip_v),
        mv(&x.recip_h),
        x.wall,
        x.logic,
        x.budget
    );
    let tails: Vec<f64> = x.g_fast.iter().map(|g| pb::tail(*g, x.cycle)).collect();
    let c1a: Vec<f64> = x.recip_v.iter().zip(&tails).map(|(r, t)| r - t).collect();
    eprintln!(
        "### Gate 3c: C1a tail mV {:?}, C1a residual mV {:?}; C_DC fit even/odd {:.2}/{:.2} pF",
        mv(&tails),
        mv(&c1a),
        x.c_dc[0] * 1e12,
        x.c_dc[1] * 1e12
    );
}

/// Per leg, per rail, the window-mean phasors `0 ..= 9` (V; logged).
fn phasor_log(p: &Pass2b) {
    for (leg, l) in ["A", "B"].iter().zip(&p.legs) {
        for (ph, c) in l.0.cycles.iter().enumerate() {
            let n = LEG_WINDOW.len() as f64;
            let v: Vec<String> = (0..10)
                .map(|k| {
                    let s = c[LEG_WINDOW]
                        .iter()
                        .fold(Cx::default(), |a, y| a + y.co.v[k]);
                    let z = s.scale(1.0 / n);
                    format!("{:+.4}{:+.4}j", z.re * 1e3, z.im * 1e3)
                })
                .collect();
            eprintln!("### Leg {leg} φ{ph} V_0..9 mV: {}", v.join(" "));
        }
    }
}

/// The plant on Pass 2b's calibrated drives (Step 2 and Step 3): its
/// diagnosis must pass. Also the passes.
pub(crate) fn exact_plant<'a>(
    cx: &'a Ctx,
    ledger: &Ledger,
) -> (Plant<'a>, FinBallast, (Pass, Pass)) {
    // Step 2 and Step 3 read Pass 2b; they never run it
    let b = {
        let _refuse = recant_spice::ngspice::refuse_runs();
        pass2b(cx, ledger)
    };
    assert!(b.legs.iter().all(|l| l.1), "Pass 2b's legs are not stored");
    let f = pb::diagnose(&b.diag);
    assert!(f.is_empty(), "Pass 2b diagnosis NO-GO: {}", f.join("; "));
    let p = Plant {
        cx,
        pattern: LABEL,
        rails: pr::exact_rails(&b.pre, &b.cal),
        ballast: Some(b.fb.clone()),
    };
    (p, b.fb, b.passes)
}

/// Step 2's diagnostic (Gate 3c, non-gating): per rail of `rails`,
/// `dV0` and `H_odd` means in 32-cycle windows over `16 .. 256` of the
/// phasors `v[p][c]`, and each one's peak to peak, mV.
pub(crate) fn step2_windows(
    d: &Design,
    label: &str,
    v: &[Vec<Vec<Cx>>],
    rails: std::ops::Range<usize>,
) {
    let none = vec![Cx::default(); 10];
    for p in rails {
        let r: Vec<Reading> = v[p][16..256]
            .iter()
            .map(|x| pb::reading(d, x, &none))
            .collect();
        let w = |f: fn(&Reading) -> f64| -> Vec<f64> {
            let m = r
                .chunks(32)
                .map(|c| c.iter().map(f).sum::<f64>() / c.len() as f64);
            m.map(|x| (x * 1e7).round() / 1e4).collect()
        };
        let pp = |f: fn(&Reading) -> f64| {
            let (lo, hi) = r
                .iter()
                .map(f)
                .fold((f64::MAX, f64::MIN), |a, x| (a.0.min(x), a.1.max(x)));
            (hi - lo) * 1e3
        };
        eprintln!(
            "### Step 2 {label} φ{p} 32-cycle chunk means 16..256 (the last, 240..256, 16 cycles) mV: dV0 {:?} (p-p {:.4}); H_odd {:?} (p-p {:.4})",
            w(|x| x.dv0),
            pp(|x| x.dv0),
            w(|x| x.h_odd),
            pp(|x| x.h_odd)
        );
    }
}

/// [`step2_windows`] of Gate 2's stored run on φ1..φ6, if its store is
/// on this host.
pub(crate) fn gate2_windows(d: &Design) {
    let root = std::path::Path::new(crate::bank_slow_block_symtree_g3_cached::GATE2_STORE);
    if !root.join("bank-slow-block-symtree-g2").is_dir() {
        eprintln!("### Step 2 Gate 2 comparison: store absent");
        return;
    }
    let (_, v) = crate::bank_slow_block_symtree_g3_cached::gate2_cycles(root);
    step2_windows(d, "Gate 2", &v, 1..7);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads stores; no ngspice)"]
fn gate3b_precheck() {
    let _refuse = recant_spice::ngspice::refuse_runs();
    let cx = g3::coupled_ctx();
    let ledger = Ledger::default();
    let fb = g3::ballast(&cx);
    let (_, f, p2) = g3::block_cal(&cx, &fb, &ledger);
    let pre = bcr::plant_rails(&cx, &f, &p2).unwrap();
    let mut lx = g3::coupled_ctx();
    lx.leg = Some(LEG);
    for (name, di) in LEGS {
        let (deck, kept) = pr::leg_deck(&lx, &pre, &fb, (di, PLAN)).unwrap();
        // the ballast gates hold: one PWL point each (no edge)
        let gates: Vec<&str> = deck.lines().filter(|l| l.starts_with("Vblw")).collect();
        let moving = gates.iter().filter(|l| l.matches(' ').count() > 4).count();
        assert_eq!(gates.len(), 8 * 8 * 2, "every rail's 8 bit pairs");
        let est = pr::run_bytes(&lx, (LEG.cycles, kept));
        eprintln!(
            "### Leg {name}: {kept} kept, {moving} moving gates, estimate {:.4} GiB",
            est as f64 / GIB
        );
        assert_eq!((kept, moving), (KEPT, 0), "Leg {name}");
        assert!(deck.contains("* leg 8 cycles [Seeded(101)"), "Leg {name}");
        assert!(est <= MEMORY);
    }
    assert_eq!(
        recant_spice::ngspice::audit().0,
        0,
        "an ngspice run was made"
    );
}

/// Step 1.5's forecast on `new_seg0` with `G_fast` `g` from the `V_L`
/// residuals `v_res` (V), over 1,000 seeds. With `resting`, every run
/// starts from the measured resting error `v_res − H_odd` (`sub = 1`);
/// `α_s` scales only the dynamic shunt response. Without it the start
/// is `v_res` as it is (a sensitivity line only).
fn forecast(
    cx: &Ctx,
    new: &Segment,
    (g, v_res): (&[f64; 8], &[f64; 8]),
    resting: bool,
) -> Forecast {
    let (d, tau) = (&cx.design, cx.stage.tau);
    let run = |gs: f64, a_s: f64| -> (Share2, usize) {
        let sub = if resting { 1.0 } else { 0.0 };
        let rails = forecast_rails(d, &new.cycles, (&g.map(|x| gs * x), v_res), sub);
        let cp = Coupling {
            c_dc: mc::C_DC,
            a_s,
            sigma: mc::sigma_of_fwhm(10.0),
            two_way: true,
            noise: 10e-6,
        };
        let s = mc::share2(
            d,
            (&LOOP, &LAW),
            tau,
            (&rails, &cp),
            (0..1000, 1023, 1536),
            4,
        );
        let h0 = mc::holds2(d, (&LOOP, &LAW), tau, (&rails, &cp), (1536, 0));
        (
            s,
            h0.iter()
                .filter(|x| x.held.is_some_and(|c| c <= 1023))
                .count(),
        )
    };
    let (nominal, seed0) = run(1.0, 1.0);
    Forecast {
        seed0,
        nominal,
        a_s: [run(1.0, 0.5).0, run(1.0, 1.5).0],
        g_high: run(1.5, 1.0).0,
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn gate3b_step1() {
    let ledger = Ledger::default();
    let cx = g3::coupled_ctx();
    let d = &cx.design;
    // the legs are stored: Step 1 reads them, never runs them
    let b = {
        let _refuse = recant_spice::ngspice::refuse_runs();
        pass2b(&cx, &ledger)
    };
    phasor_log(&b);
    let f = pb::diagnose(&b.diag);
    eprintln!(
        "### PASS 2b DIAGNOSIS: {}",
        if f.is_empty() {
            "GO".into()
        } else {
            f.join("; ")
        }
    );
    assert!(b.legs.iter().all(|l| l.1), "Leg A and Leg B are not stored");
    assert!(f.is_empty(), "Pass 2b diagnosis NO-GO: new_seg0 not run");
    let dir = seg_dir();
    let old = (old_seg0(&cx, &b), true);
    let pred = prediction(&cx, &b, &old.0);
    let t = pb::shares(&b.diag.v_a, &b.v_b);
    eigen_log(&t, &pred, None);
    let (_, kept) = {
        let mut lx = g3::coupled_ctx();
        lx.leg = Some(LEG);
        pr::leg_deck(&lx, &b.pre, &b.fb, (0.0, PLAN)).unwrap()
    };
    let est = pr::run_bytes(&cx, (SEGMENT, kept));
    eprintln!("### new_seg0 estimate {:.3} GiB", est as f64 / GIB);
    host("before new_seg0");
    let run = || pr::run_new_seg0(&cx, &b.pre, &b.fb, (&b.cal, PLAN, &dir));
    let (new, cached, logic) = recording(&ledger, run).unwrap();
    host("after new_seg0");
    let r_new = readings(d, &new.cycles, &b.p2v);
    let r_old = readings(d, &old.0.cycles, &b.p2v);
    let steady: Vec<_> = new.cycles.iter().map(|c| c[1..16].to_vec()).collect();
    let e = sb::energy(d, (&LOOP, &COST), &steady, 0);
    let (_, bad) = check(&ledger);
    let x = Closure {
        new_8_16: v_mean(&r_new, 8..16),
        old_8_16: v_mean(&r_old, 8..16),
        v_a: b.diag.v_a,
        new_2_4: v_mean(&r_new, 2..4),
        new_8_13: v_mean(&r_new, 8..13),
        got: pb::measured(&r_new),
        pred,
        logic: logic_ok(&segment_chain(0, PLAN).unwrap(), &logic),
        eta: (e.eta[1][0], e.eta[1][1]),
        budget: bad.is_empty() && est <= MEMORY,
        wall: new.meta.wall,
    };
    eprintln!(
        "### new_seg0 (cached {cached}, {:.0} s, peak {:.3} GiB): V_L mV 8..16 {:?} (old {:?}), 2..4 {:?}, 8..13 {:?}; η {:.5}/{:.5}",
        new.meta.wall,
        new.meta.peak as f64 / GIB,
        mv(&x.new_8_16),
        mv(&x.old_8_16),
        mv(&x.new_2_4),
        mv(&x.new_8_13),
        x.eta.0,
        x.eta.1
    );
    eigen_log(&t, &x.pred, Some(&x.got));
    let fc = pb::closure(&x);
    eprintln!(
        "### CLOSURE 6a/6b/6c + eigenvector (32): {}",
        if fc.is_empty() {
            "closed".into()
        } else {
            fc.join("; ")
        }
    );
    // Step 1.5: an unvalidated, necessary sanity check only (Gate 3c §2);
    // Δ_sw = 0, the resting error V_new(8..13) − H_odd_new(8..13)
    let v_res = x.new_8_13;
    let fx = forecast(&cx, &new, (&b.cal.g_fast, &v_res), true);
    let line = |s: &Share2| format!("{:.1} % ({} departed)", 100.0 * s.pass_share(), s.departed);
    eprintln!(
        "### Step 1.5 (unvalidated, necessary sanity check only; V_new(8..13) mV {:?}): seed 0 {}/8; 1.0× G α_s 1 {}; α_s 0.5 {}; α_s 1.5 {}; 1.5× G {}",
        mv(&v_res),
        fx.seed0,
        line(&fx.nominal),
        line(&fx.a_s[0]),
        line(&fx.a_s[1]),
        line(&fx.g_high)
    );
    // sensitivity only (not in the GO rule): the readings as resting errors
    for (what, dv) in [("raw V_L(8..13)", v_res), ("V_L(2..4)", x.new_2_4)] {
        let s = forecast(&cx, &new, (&b.cal.g_fast, &dv), false);
        eprintln!(
            "### Step 1.5 sensitivity (diagnostic) from {what}: nominal {}",
            line(&s.nominal)
        );
    }
    let ff = mc::forecast_go(&fx);
    let all: Vec<String> = fc.into_iter().chain(ff).collect();
    eprintln!(
        "### GATE 3c STEP 1: {}",
        if all.is_empty() {
            "GO".into()
        } else {
            format!("NO-GO: {}", all.join("; "))
        }
    );
    assert!(all.is_empty(), "Step 1 NO-GO");
}
