//! Goal 2 of issue #524: the coupled 8-phase decks' `η` and `#142`'s `G`
//! step error at `cosim_steps = Some(16384)` (half-step `tmax`) on the
//! steady window (`measure_window(..., (6, 1))`, `Random`, `threads = 1`).
//! Run individual decks first or together via `cosim_step_report`.

#[cfg(feature = "opt-in")]
use recant_spice::{
    asap7,
    bank_card_key::{KEPT, model_text},
    bank_cosim::CoCycle,
    bank_cosim_jobs::{Block, Ctx},
    bank_one_mhz as om,
    bank_phases::{self as ph, Drivers, Eight},
    bank_slow_cost as cost,
    bank_trap_cap::{CONTACT_OHM_FIN, DEFAULT_BANK},
    bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv},
    bank_trap_g::GBase,
    lal2_chain_jobs::fingerprint,
};
use recant_spice::{bank::C_REF, bank_cosim::Pattern, clocks::TICKS, coupled_steady as cs};

#[cfg(feature = "opt-in")]
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
#[cfg(feature = "opt-in")]
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
#[cfg(feature = "opt-in")]
const DRIVERS: [Drivers; 2] = [Drivers::Each, Drivers::Shared];
#[cfg(feature = "opt-in")]
const STEPS: usize = 16384;

#[cfg(feature = "opt-in")]
fn ctx(pick: usize, cosim_steps: Option<usize>) -> Ctx {
    let mut c = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    assert_eq!(
        fingerprint(&model_text(c.bench.tools()).unwrap()),
        KEPT[0].1,
        "the block's card"
    );
    c.threads = 1;
    c.cosim_steps = cosim_steps;
    c
}

#[cfg(feature = "opt-in")]
struct Pick {
    plain: Ctx,
    trapped: Ctx,
    blocks: Vec<Block>,
    kept0: f64,
    del0: f64,
}

#[cfg(feature = "opt-in")]
fn pick(i: usize, cosim_steps: Option<usize>) -> Pick {
    let plain = ctx(i, cosim_steps);
    let vdd = plain.design.pick.vdd;
    let sw = tco::measure_corner_switch(
        plain.bench.tools(),
        &plain.bench.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let bank = if i == 1 {
        &CORNER_SAFE_BANK
    } else {
        &DEFAULT_BANK
    };
    let (blocks, trapped, kept0, del0) = {
        let e = TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, bank, false).unwrap();
        let blocks = e.ctx.blocks(COSIM.as_ref()).unwrap();
        let mut trapped = ctx(i, cosim_steps);
        trapped.design = e.trapped.clone();
        (blocks, trapped, e.kept0, e.del0)
    };
    Pick {
        plain,
        trapped,
        blocks,
        kept0,
        del0,
    }
}

#[cfg(feature = "opt-in")]
fn eta(d: &recant_spice::bank::Design, cycles: &[Vec<CoCycle>]) -> [[f64; 2]; 2] {
    DRIVERS.map(|x| ph::of_rails(d, cycles, x).eta)
}

#[cfg(feature = "opt-in")]
fn worst_residual(e: &Eight) -> (f64, f64) {
    let window = e
        .cycles
        .iter()
        .map(|r| {
            let (x, m) = r
                .iter()
                .fold((0.0, 0.0), |a, y| (a.0 + y.residual(), a.1 + y.res));
            (x / m).abs()
        })
        .fold(0.0, f64::max);
    let cycle = e
        .cycles
        .iter()
        .flatten()
        .map(|y| (y.residual() / y.delivered).abs())
        .fold(0.0, f64::max);
    (window, cycle)
}

#[cfg(feature = "opt-in")]
fn run_one(pick_idx: usize, trapped: bool, cosim_steps: Option<usize>) -> Eight {
    let p = pick(pick_idx, cosim_steps);
    let cx = if trapped { &p.trapped } else { &p.plain };
    let t0 = std::time::Instant::now();
    let mut out = ph::measure_window(cx, COSIM.as_ref(), &p.blocks, &[Pattern::Random], (6, 1))
        .unwrap()
        .remove(0);
    let elapsed = t0.elapsed().as_secs_f64();
    assert!(
        out.outcome.functional(),
        "pick {pick_idx} trapped={trapped}: logic failed"
    );
    assert_eq!(
        out.cycles.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![6; TICKS]
    );
    let (w, c) = worst_residual(&out);
    assert!(
        w < cs::RESIDUAL[0] && c < cs::RESIDUAL[1],
        "pick {pick_idx} trapped={trapped}: balance w={w:e} c={c:e}"
    );
    let e = eta(&cx.design, &out.cycles);
    eprintln!(
        "  {} trapped={trapped} steps={cosim_steps:?}: {elapsed:.1}s, eta={e:?}, res=({w:.2e}, {c:.2e})",
        cx.design.pick.name
    );
    out.cycles.shrink_to_fit();
    out
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (~45-90 min, 1 thread)"]
fn cosim_step_10_plain() {
    run_one(0, false, Some(STEPS));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (~45-90 min, 1 thread)"]
fn cosim_step_10_trapped() {
    run_one(0, true, Some(STEPS));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (~45-90 min, 1 thread)"]
fn cosim_step_1_plain() {
    run_one(1, false, Some(STEPS));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (~45-90 min, 1 thread)"]
fn cosim_step_1_trapped() {
    run_one(1, true, Some(STEPS));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (compares 8192 vs 16384 stored decks)"]
fn cosim_step_report() {
    for i in [0, 1] {
        let p = pick(i, None);
        let label = p.plain.design.pick.name;
        let vdd = p.plain.design.pick.vdd;
        let designs = [&p.plain.design, &p.trapped.design];
        let mut both = Vec::new();
        for steps in [None, Some(STEPS)] {
            let e_plain = run_one(i, false, steps);
            let e_trap = run_one(i, true, steps);
            let ep = eta(designs[0], &e_plain.cycles);
            let et = eta(designs[1], &e_trap.cycles);
            let g = GBase {
                base: ep.map(|e| cost::loss_per_op(p.kept0, p.del0, e)),
                eta: et,
                kept0: p.kept0,
                del0: p.del0,
                ct_v2: TICKS as f64 * (p.trapped.design.c0() + C_REF) * vdd * vdd,
            }
            .g(p.kept0, p.del0, 0.0);
            both.push((ep, et, g));
        }
        let (ep0, et0, g0) = both[0];
        let (ep1, et1, g1) = both[1];
        let max_d = |a: [[f64; 2]; 2], b: [[f64; 2]; 2]| {
            (0..2)
                .flat_map(|x| (0..2).map(move |y| (a[x][y] - b[x][y]).abs()))
                .fold(0.0, f64::max)
        };
        eprintln!(
            "### {label} cosim step 8192 -> 16384 (Random, steady (6,1)):\n  eta_plain: {ep0:?} -> {ep1:?} (max |Δ|={:.3e})\n  eta_trap:  {et0:?} -> {et1:?} (max |Δ|={:.3e})\n  G:         {g0:?} -> {g1:?} (max |Δ|={:.3e})",
            max_d(ep0, ep1),
            max_d(et0, et1),
            max_d(g0, g1)
        );
        assert!(
            max_d(ep0, ep1) > 0.0 && max_d(et0, et1) > 0.0 && max_d(g0, g1) > 0.0,
            "half-step run equal to 8192"
        );
        assert!(max_d(ep0, ep1) < 5e-6, "eta_plain moved too much");
        assert!(max_d(et0, et1) < 5e-6, "eta_trap moved too much");
        assert!(max_d(g0, g1) < 1e-4, "G moved too much");
    }
}

#[test]
fn cosim_step_coupled_decks_are_periodic() {
    use recant_spice::bank::{Cx, Load};
    use recant_spice::bank_cosim::{Drive, Split};
    use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
    use recant_spice::bank_cosim_jobs::block_body;
    use recant_spice::bank_cosim_run::{COSIM_WAVES, design};
    use recant_spice::bank_trace::Stage;
    use recant_spice::devices::{Device, Pair};
    use recant_spice::lal2_prefix as px;

    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let pair = Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    };
    let stage = Stage::of_data().unwrap();
    for i in [0usize, 1] {
        let des = design(i, &stage);
        let timing = recant_spice::bank_cosim::timing(&px::PICKS[i]);
        let ch = px::chain(&Pattern::Random.waves(COSIM_WAVES + 1));
        let blk = block_body((&ch, &pair, None), (&timing, None), None);
        let n = des.bank.harmonics().count();
        let rails: Vec<Banked> = (0..TICKS)
            .map(|ph| Banked {
                ph,
                split: Split {
                    c_block: 7e-15,
                    replicas: 1000,
                    rest: Load {
                        c: C_REF - 7e-12,
                        tau: stage.tau,
                    },
                },
                drive: Drive {
                    j: vec![Cx::new(1e-6, 2e-7); n],
                    dc: 1e-7,
                },
                control: None,
                even: None,
            })
            .collect();
        let cd = coupled_deck(&blk, &des, &timing, &rails).unwrap();
        assert_eq!(
            cs::sines_periodic(&cd, &timing, COSIM_WAVES),
            (true, TICKS * 5)
        );
    }
}

#[test]
fn cosim_steps_moves_the_store_key_and_scales_the_memory_estimate() {
    use recant_spice::bank_card_key::{sample_card, sample_tools};
    use recant_spice::bank_cosim::STEPS;
    use recant_spice::bank_cosim_coupled::{cosim_meta, cosim_tmax, trapped_peak};
    use recant_spice::vdd_flavor::Cond;

    let dir = std::env::temp_dir().join("recant-cosim-step-test");
    let tools = sample_tools(&dir, "s", &sample_card(1.0), b"osdi");
    let m = |s| {
        cosim_meta(
            (&tools, Cond::TYPICAL, s),
            ("deck", "", ""),
            ("lbl", 8, 7, 3),
        )
        .unwrap()
    };
    let (m0, m8, m1) = (m(None), m(Some(STEPS)), m(Some(16384)));
    assert_eq!(m0, m8);
    assert_ne!(m0.0, m1.0);
    assert_eq!(
        (m0.1, m1.1),
        (trapped_peak(8, 7, 3), 2 * trapped_peak(8, 7, 3))
    );
    assert!((cosim_tmax(100e-9, 2.5e-10, None) - 100e-9 / STEPS as f64).abs() < 1e-24);
    assert!((cosim_tmax(100e-9, 2.5e-10, Some(16384)) - 100e-9 / 16384.0).abs() < 1e-24);
}
