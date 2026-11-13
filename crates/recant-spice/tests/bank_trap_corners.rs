//! ASAP7 `SS`/`TT`/`FF` × `(−40, 25, 125 °C)` BSIM-CMG OSDI `.op`/`.ac` switch &
//! `0 V` FEOL MOS+MOM characterization, `CORNER_SAFE_BANK` sizing, and `3072`-cycle
//! `SS`/`FF` transient + 8-phase `Shape::Evens` block verification (issue #491).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx, Design};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_even as be;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, CapBank, CapCode, CapTrim, DEFAULT_BANK,
    PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::TrapCapCycle;
use recant_spice::bank_trap_corners::{
    self as tco, CORNER_SAFE_BANK, CapJobSpec, CornerSwitch, TrappedEnv,
};
use recant_spice::bank_trap_feol::{GATE_OHM_FIN, MosCapSpec};
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::clocks::Shape;
use recant_spice::s2lal_cache::Cache;
use recant_spice::tgate_sweep::CORNERS;
use recant_spice::vdd_flavor::{self as vf, Cond, GRID_TEMPS};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
/// The steady window: cycles 2560–3071, about one beat of the k = 2 ring.
const STEADY: usize = 512;
const SEED_BASE: u64 = 0x478;
/// Source orders per corner case.
const SEEDS: u64 = 3;
/// At most 2 ngspice runs at once (this host's memory rule).
const WORKERS: usize = 2;
/// The block of [`rl::block_spread`]: 4 blocks in the steady window.
const BLOCK: usize = 128;
const RESIDUAL_PCT: f64 = 5.5;
const RESIDUAL_ABS_V: f64 = 6e-6;
const LOSS_FRAC: f64 = 0.035;
const LOSS_ABS_J: f64 = 5e-18;

fn mv(v: &[Cx; 3]) -> String {
    v.iter()
        .map(|x| format!("{:.3}", x.abs() * 1e3))
        .collect::<Vec<_>>()
        .join("/")
}

fn characterize_all_corners(
    tools: &std::path::Path,
    d0: &Design,
    d1: &Design,
) -> Vec<(Cond, CornerSwitch)> {
    let dir = Some(STORE.as_ref());
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let bank_lsb18 = CapBank {
        nfin_lsb: 18,
        ..DEFAULT_BANK
    };
    let (mut sw_070, mut sw_060, mut mos_0v) = (Vec::new(), Vec::new(), Vec::new());
    for &corner in &CORNERS {
        for &temp in &GRID_TEMPS {
            let cond = Cond { corner, temp };
            let b = vf::bench(tools, &mut cache, Flavor::Sram, cond).unwrap();
            let (bt, pair) = (b.tools(), &b.setup.pair);
            let s7 = tco::measure_corner_switch(bt, &pair.nmos, CONTACT_OHM_FIN, 0.70, temp, dir)
                .unwrap();
            let s6 = tco::measure_corner_switch(bt, &pair.nmos, CONTACT_OHM_FIN, 0.60, temp, dir)
                .unwrap();
            let mk = |dev, is_pmos| MosCapSpec {
                dev,
                is_pmos,
                rc: CONTACT_OHM_FIN,
                rg: GATE_OHM_FIN,
                vdd: 0.70,
                v_dc: 0.0,
                temp,
            };
            let nm0 = tco::measure_corner_mos_cap(bt, mk(&pair.nmos, false), dir).unwrap();
            let pm0 = tco::measure_corner_mos_cap(bt, mk(&pair.pmos, true), dir).unwrap();
            assert!(tco::max_act_series_r(&bank_lsb18, &s7.sw, d0).2 > 2.0);
            assert!(nm0.i_leak_a <= 1e-16 && pm0.i_leak_a <= 1e-16);
            sw_070.push((cond, s7));
            sw_060.push((cond, s6));
            mos_0v.push((cond, nm0, pm0));
        }
    }
    let pts_070: Vec<_> = sw_070.iter().map(|(_, s)| (&s.sw, d0)).collect();
    assert_eq!(
        tco::size_corner_bank(&DEFAULT_BANK, &pts_070, 2.0),
        Some(CORNER_SAFE_BANK)
    );
    let ss_hot = sw_070
        .iter()
        .find(|(c, _)| c.corner == "SS" && c.temp == 125.0)
        .unwrap()
        .1
        .sw;
    let tt_25 = sw_070
        .iter()
        .find(|(c, _)| *c == Cond::TYPICAL)
        .unwrap()
        .1
        .sw;
    assert!(tco::max_act_series_r(&DEFAULT_BANK, &tt_25, d0).2 <= 2.0);
    for bad in [
        CapBank {
            nfin_bypass: CORNER_SAFE_BANK.nfin_bypass - 3,
            ..CORNER_SAFE_BANK
        },
        CapBank {
            nfin_lsb: CORNER_SAFE_BANK.nfin_lsb - 1,
            ..CORNER_SAFE_BANK
        },
    ] {
        assert!(tco::max_act_series_r(&bad, &ss_hot, d0).2 > 2.0);
    }
    let rm1 = d1.res.iter().find(|r| r.k == 2).unwrap().rm;
    for (&(cond, s7), &(_, s6)) in sw_070.iter().zip(&sw_060) {
        let r_def = tco::max_act_series_r(&DEFAULT_BANK, &s7.sw, d0).2;
        let (wc, _, rs) = tco::max_act_series_r(&CORNER_SAFE_BANK, &s7.sw, d0);
        let (wc1, _, rs1) = tco::max_act_series_r(&CORNER_SAFE_BANK, &s6.sw, d1);
        assert!(rs <= 2.0);
        // at 0.60 V the bank holds 2 Ω on TT and FF at −40 and 25 °C only:
        // SS at every temperature and every corner at 125 °C pass it
        let ok_060 = cond.corner != "SS" && cond.temp <= 25.0;
        assert_eq!(rs1 <= 2.0, ok_060, "{cond:?} 0.60 V: {rs1}");
        if cond.corner == "SS" || (cond.corner == "TT" && cond.temp == 125.0) {
            assert!(r_def > 2.0);
        }
        let pl = tc::drifted_plant(d0, -286.0, 0.0);
        let act = CapAct::new(&CORNER_SAFE_BANK, &s7.sw, CapCode::Code(40));
        for k in d0.bank.harmonics() {
            let pct = 100.0 * tc::odd_cap_delta(d0, &pl, act, k).abs() / (d0.c0() + C_REF);
            assert!(pct < 0.005);
        }
        let r_c26 = tc::act_series_r(
            CapAct::new(&CORNER_SAFE_BANK, &s6.sw, CapCode::Code(26)),
            d1.w(2),
        );
        assert!(r_c26 / rm1 < 0.06);
        eprintln!(
            "  sw [{} {:>5.1}°C] 0.70V: R_on={:6.1} C_on={:5.2} C_off={:5.2}aF G_off={:6.4}nS I_off={:.2e}A | def={r_def:.3}Ω safe={rs:.3}Ω@{wc:?} || 0.60V: R_on={:7.1} safe={rs1:.3}Ω@{wc1:?}",
            cond.corner,
            cond.temp,
            s7.sw.r_on_fin,
            s7.sw.c_on_fin * 1e18,
            s7.sw.c_off_fin * 1e18,
            s7.sw.g_off_fin * 1e9,
            s7.i_off_vdd_fin,
            s6.sw.r_on_fin,
        );
    }
    let a_def = tc::estimate_area(&DEFAULT_BANK, CapCode::Code(40));
    let a_safe = tc::estimate_area(&CORNER_SAFE_BANK, CapCode::Code(40));
    assert!(a_safe.switch_mm2 > a_def.switch_mm2 && a_safe.switch_mm2 < 0.002);
    eprintln!(
        "  switch bank [I]: DEFAULT={:.5} mm² -> CORNER_SAFE(bp={},lsb={})={:.5} mm²",
        a_def.switch_mm2,
        CORNER_SAFE_BANK.nfin_bypass,
        CORNER_SAFE_BANK.nfin_lsb,
        a_safe.switch_mm2
    );
    let (_, nm_tt, pm_tt) = mos_0v
        .iter()
        .find(|(c, _, _)| *c == Cond::TYPICAL)
        .copied()
        .unwrap();
    let feol_tt = 0.5 * (nm_tt.density_decap_fill() + pm_tt.density_decap_fill());
    let pl_pre = tc::drifted_plant(d0, 0.0, PREBIAS_PPM);
    let c26 = tc::pick_code(
        d0,
        &CORNER_SAFE_BANK,
        &tt_25,
        0.0,
        CapTrim::new(0.0, 0.0, PREBIAS_PPM),
    );
    for &(cond, nm, pm) in &mos_0v {
        let feol = 0.5 * (nm.density_decap_fill() + pm.density_decap_fill());
        let sh =
            tco::stack_corner_shift(d0, &pl_pre, &CORNER_SAFE_BANK, &tt_25, c26, feol_tt, feol);
        assert!(sh.pulled_f2_shift_ppm.abs() < 9.0);
        if cond.corner != "TT" {
            assert!(sh.tank_f_shift_ppm.abs() > 8000.0 && sh.pulled_f2_shift_ppm.abs() > 7.5);
        }
        eprintln!(
            "  0V MOS [{} {:>5.1}°C]: C_n={:.3} C_p={:.3}aF | FEOL={:.3}fF/µm²({:+.2}%) stack={:.3}fF/µm²({:+.0}ppm) tankΔf={:+.1}ppm pulledΔf2={:+.2}ppm",
            cond.corner,
            cond.temp,
            nm.c_f[0] * 1e18,
            pm.c_f[0] * 1e18,
            sh.feol_f_per_m2 * 1e3,
            sh.feol_delta_pct,
            sh.stacked_f_per_m2 * 1e3,
            sh.stack_delta_ppm,
            sh.tank_f_shift_ppm,
            sh.pulled_f2_shift_ppm,
        );
    }
    sw_070
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn corner_characterization_and_ss_ff_transient_sweeps() {
    let tools = asap7::tools_dir();
    let plain0 = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let plain1 = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    let d0 = be::with_traps(&plain0.design, CM);
    let d1 = be::with_traps(&plain1.design, CM);
    let sw_070 = characterize_all_corners(&tools, &d0, &d1);
    let sw_of = |corner: &'static str, temp: f64| {
        sw_070
            .iter()
            .find(|(c, _)| c.corner == corner && c.temp == temp)
            .unwrap()
            .1
            .sw
    };

    let (c_ssh, c_ssc, c_ffh) = (
        Cond {
            corner: "SS",
            temp: 125.0,
        },
        Cond {
            corner: "SS",
            temp: -40.0,
        },
        Cond {
            corner: "FF",
            temp: 125.0,
        },
    );
    let p_ssh = Ctx::new_at(&tools, COSIM.as_ref(), 0, c_ssh).unwrap();
    let p_ssc = Ctx::new_at(&tools, COSIM.as_ref(), 0, c_ssc).unwrap();
    let p_ffh = Ctx::new_at(&tools, COSIM.as_ref(), 0, c_ffh).unwrap();
    let envs = [
        TrappedEnv::build(
            &p_ssh,
            COSIM.as_ref(),
            CM,
            sw_of("SS", 125.0),
            &CORNER_SAFE_BANK,
            true,
        )
        .unwrap(),
        TrappedEnv::build(
            &p_ssc,
            COSIM.as_ref(),
            CM,
            sw_of("SS", -40.0),
            &CORNER_SAFE_BANK,
            true,
        )
        .unwrap(),
        TrappedEnv::build(
            &p_ffh,
            COSIM.as_ref(),
            CM,
            sw_of("FF", 125.0),
            &CORNER_SAFE_BANK,
            true,
        )
        .unwrap(),
    ];

    let (b, p) = (BIAS_12_PCT, PREBIAS_PPM);
    let dm = tco::directional_trim(-286.0, 0.25, b, 0.0);
    let dp_pos = tco::directional_trim(286.0, 0.25, b, p);
    let d0_pre = tco::directional_trim(0.0, 0.0, b, p);
    let mut specs = Vec::new();
    // 3 source orders per case (#502; #491 ran 1–2), none used to tune
    for (ei, tag, ppm, trim) in [
        (
            0usize,
            "SS 125°C 0ppm bypass",
            0.0,
            CapTrim::new(0.0, 0.0, 0.0),
        ),
        (0, "SS 125°C -286+25%", -286.0, dm),
        (0, "SS 125°C +286+25% dir", 286.0, dp_pos),
        (1, "SS -40°C -286+25%", -286.0, dm),
        (2, "FF 125°C 0ppm pre500", 0.0, d0_pre),
        (2, "FF 125°C -286+25%", -286.0, dm),
        (2, "FF 125°C +286+25% dir", 286.0, dp_pos),
    ] {
        for seed in 0..SEEDS {
            specs.push(CapJobSpec {
                env_idx: ei,
                tag,
                ph: 2,
                ppm,
                trim,
                seed,
            });
        }
    }

    let done =
        tco::run_cap_jobs(&envs, &specs, CYCLES, SEED_BASE, WORKERS, STORE.as_ref()).unwrap();

    let mut fails = Vec::new();
    let mut st_out = Vec::with_capacity(specs.len());
    let mut r_span = [(f64::INFINITY, f64::NEG_INFINITY); 3];
    let mut l_span = [(f64::INFINITY, f64::NEG_INFINITY); 3];
    let mut t_span = (f64::INFINITY, f64::NEG_INFINITY);
    for (sp, cy) in specs.iter().zip(&done) {
        let (ei, tag, ppm, trim, seed) = (sp.env_idx, sp.tag, sp.ppm, sp.trim, sp.seed);
        let e = &envs[ei];
        let code = tc::pick_code(&e.trapped, &CORNER_SAFE_BANK, &e.sw, ppm, trim);
        let act = CapAct::new(&CORNER_SAFE_BANK, &e.sw, code);
        let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
        let tcy: Vec<_> = cy.iter().map(TrapCapCycle::as_trap_cycle).collect();
        let st = rl::steady(&tcy, STEADY);
        // printed, not bounded: the beat's swing inside the window
        let (lo, hi) = rl::block_spread(&tcy, STEADY, BLOCK);
        t_span = (t_span.0.min(lo), t_span.1.max(hi));
        let (mv_raw, gm) = e.model_phasors(&pl, act, 2);
        for (q, gm_q) in gm.iter().enumerate() {
            let dp = 100.0 * (st.mean[q].abs() / gm_q.abs() - 1.0);
            if gm_q.abs() >= 5e-5 {
                r_span[ei].0 = r_span[ei].0.min(dp);
                r_span[ei].1 = r_span[ei].1.max(dp);
            }
            if dp.abs() > RESIDUAL_PCT && (st.mean[q].abs() - gm_q.abs()).abs() > RESIDUAL_ABS_V {
                fails.push(format!("{tag} s{seed} q={q}: {dp:+.2}%"));
            }
        }
        let (mot_j, sw_j) = rl::steady_cap_loss(cy, STEADY);
        let (mod_mot, mod_sw) = tc::trap_cap_loss(&e.trapped, &pl, act, mv_raw);
        let lp = 100.0 * ((mot_j + sw_j) / (mod_mot + mod_sw) - 1.0);
        l_span[ei].0 = l_span[ei].0.min(lp);
        l_span[ei].1 = l_span[ei].1.max(lp);
        let bad_mot =
            (mot_j / mod_mot - 1.0).abs() > LOSS_FRAC && (mot_j - mod_mot).abs() > LOSS_ABS_J;
        let bad_sw = (sw_j / mod_sw - 1.0).abs() > LOSS_FRAC && (sw_j - mod_sw).abs() > LOSS_ABS_J;
        if cy.len() != CYCLES || bad_mot || bad_sw {
            fails.push(format!("{tag} s{seed} loss mismatch"));
        }
        if seed == 0 {
            eprintln!(
                "  tran {tag:<24} ({code:?}): SPICE={} (worst {}) mV | mot={:.3}({:.3}) sw={:.3}({:.3}) fJ",
                mv(&st.mean),
                mv(&st.worst),
                mot_j * 1e15,
                mod_mot * 1e15,
                sw_j * 1e15,
                mod_sw * 1e15
            );
        }
        st_out.push(st);
    }
    // the seed spread per case: k = 2 (window mean, worst cycle) and the
    // switched-trap loss, largest less smallest over the source orders
    let mut spread = [0.0f64; 3];
    for (sp, st) in specs.iter().zip(&st_out).filter(|(s, _)| s.seed == 0) {
        let same: Vec<_> = specs
            .iter()
            .zip(&st_out)
            .zip(&done)
            .filter(|((s, _), _)| s.tag == sp.tag)
            .collect();
        let sp3 = |f: &dyn Fn(&Steady, &[TrapCapCycle]) -> f64| {
            let v: Vec<f64> = same.iter().map(|((_, x), c)| f(x, c)).collect();
            v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - v.iter().copied().fold(f64::INFINITY, f64::min)
        };
        let m = sp3(&|x, _| x.mean[0].abs() * 1e3);
        let w = sp3(&|x, _| x.worst[0].abs() * 1e3);
        let l = sp3(&|_, c| {
            let (a, b) = rl::steady_cap_loss(c, STEADY);
            (a + b) * 1e15
        });
        let _ = st;
        spread = [spread[0].max(m), spread[1].max(w), spread[2].max(l)];
        eprintln!(
            "  seeds {:<24} ({} orders): k=2 spread {m:.4} mV (worst cycle {w:.4} mV), loss spread {l:.4} fJ",
            sp.tag,
            same.len()
        );
    }
    eprintln!(
        "  largest seed spread: k=2 {:.4} mV, worst cycle {:.4} mV, loss {:.4} fJ",
        spread[0], spread[1], spread[2]
    );
    // replay check of the printed spread (4 decimals)
    for (got, want) in spread.iter().zip([0.0003, 0.0026, 0.0005]) {
        assert!((got - want).abs() < 5e-5, "seed spread {spread:?}");
    }
    eprintln!(
        "  128-cycle block k=2 means vs the window mean over all runs: [{:+.4}, {:+.4}]",
        t_span.0, t_span.1
    );
    // the error bars with 3 source orders per case (#502; with #491's 1–2
    // orders FF 125 °C's k = 2 low end was within −1.0 %, now −1.04 %):
    // replay checks of the printed spans (2 decimals, %)
    let bars = [
        ([-0.89, 2.74], [-0.55, -0.31]),
        ([-0.99, 0.28], [-0.56, -0.56]),
        ([-1.04, 2.86], [-0.55, -0.29]),
    ];
    for (ei, nm) in [(0, "SS 125°C"), (1, "SS -40°C"), (2, "FF 125°C")] {
        eprintln!(
            "  residuals {nm}: |V|>=50µV [{:+.2}%, {:+.2}%], mot+sw loss [{:+.2}%, {:+.2}%]",
            r_span[ei].0, r_span[ei].1, l_span[ei].0, l_span[ei].1
        );
        let (r, l) = bars[ei];
        let got = [r_span[ei].0, r_span[ei].1, l_span[ei].0, l_span[ei].1];
        if got
            .iter()
            .zip([r[0], r[1], l[0], l[1]])
            .any(|(g, w)| (g - w).abs() > 5e-3)
        {
            fails.push(format!("{nm}: model error bars {got:?} moved"));
        }
    }

    for (ei, tag, ppm, trim) in [
        (0usize, "SS 125°C -286+25%", -286.0, dm),
        (1, "SS -40°C -286+25%", -286.0, dm),
        (2, "FF 125°C 0ppm pre500", 0.0, d0_pre),
    ] {
        let e = &envs[ei];
        let code = tc::pick_code(&e.trapped, &CORNER_SAFE_BANK, &e.sw, ppm, trim);
        let act = CapAct::new(&CORNER_SAFE_BANK, &e.sw, code);
        let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
        let mut es = e.model_evens(&pl, act);
        let vs: Vec<[Cx; 3]> = specs
            .iter()
            .zip(&st_out)
            .filter(|(s, _)| s.env_idx == ei && s.tag == tag)
            .map(|(_, st)| st.mean)
            .collect();
        es[2] = be::even_of(rl::largest(&vs), e.trapped.pick.vdd);
        let eb = e
            .ctx
            .blocks_at(
                COSIM.as_ref(),
                Pattern::Random,
                &[e.ctx.timing.with_shape(Shape::Evens(e.trapped.bank, es))],
            )
            .unwrap();
        assert!(
            eb[0].outcome.functional(),
            "{tag} Shape::Evens block failed"
        );
        let (_, kb) = rl::block_energy(&eb[0]);
        let pt = 100.0 * (kb - e.kept0) / e.del0;
        assert!(pt.abs() <= 0.03, "{tag}: Δkept/D {pt:+.3} pt");
        eprintln!(
            "  corner block {tag:<22}: functional=true Δkept/D={pt:+.3}pt (del0={:.2}fJ kept0={:.2}fJ)",
            e.del0 * 1e15,
            e.kept0 * 1e15
        );
    }

    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
