//! Tool-free cache-key tests for Slice 2 (`sweep_cache_key`; issues #586,
//! #2221, #2231, #2233): verifies portability across distinct temp model paths,
//! cache misses on every mutated input across all 13 builders, and fail-closed
//! errors on missing model/OSDI files with zero live `ngspice` runs.

use std::path::{Path, PathBuf};

use recant_spice::asap7::Flavor;
use recant_spice::bank_card_key::{sample_bench, sample_tools};
use recant_spice::breakeven_gate::{GateTank, TANK_Q};
use recant_spice::calibration::{self, Shift};
use recant_spice::clockgen::{Generator, Inductor, Stepwise};
use recant_spice::clockgen_run::{PHASE, Sim, Start};
use recant_spice::clockgen_sweep::LOAD;
use recant_spice::clockgen_wave::Recorded;
use recant_spice::clocks::{Shape, Timing};
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::sweep_cache_key as sk;

fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sweep-cache-keys")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn shifted_card(dn: f64, dp: f64, toxg: f64) -> String {
    let base = format!(
        ".model nmos_lvt bsimcmg_va type=1\n+ toxg={toxg:.2}e-9\n+ dvtshift=0\n\
         .model pmos_lvt bsimcmg_va type=-1\n+ toxg=1.95e-9\n+ dvtshift=0\n"
    );
    let s = [
        Shift {
            model: "nmos_lvt",
            dvtshift: dn,
        },
        Shift {
            model: "pmos_lvt",
            dvtshift: dp,
        },
    ];
    calibration::apply(&base, &s).expect("apply shifts")
}

fn sim_of(b: &Bench) -> Sim<'_> {
    Sim {
        tools: b.tools(),
        pair: &b.setup.pair,
        temp: b.setup.temp,
    }
}

#[test]
fn all_sweep_cache_key_builders_are_portable_track_inputs_and_fail_closed() {
    let dir = fresh_dir("builders");
    let card_a = shifted_card(-0.0161, -0.0062, 1.80);
    let card_sh = shifted_card(-0.0200, -0.0062, 1.80);
    let card_tx = shifted_card(-0.0161, -0.0062, 1.85);

    let tl_a1 = sample_tools(&dir.join("p1"), "a1", &card_a, b"osdi-1");
    let tl_a2 = sample_tools(&dir.join("p2"), "a2", &card_a, b"osdi-1");
    let tl_sh = sample_tools(&dir.join("p3"), "sh", &card_sh, b"osdi-1");
    let tl_tx = sample_tools(&dir.join("p4"), "tx", &card_tx, b"osdi-1");
    let tl_os = sample_tools(&dir.join("p5"), "os", &card_a, b"osdi-2");
    let tl_ol = sample_tools(&dir.join("p6"), "ol", &card_a, b"osdi-1-longer");

    let mk = |tag: &str, temp: f64, sh: (f64, f64), tl: &recant_spice::deck::Tools| {
        sample_bench(&dir.join(tag), tag, Flavor::Lvt, ("TT", temp), sh, tl)
    };
    let s0 = (-0.0161, -0.0062);
    let (b1, b2) = (mk("b1", 25.0, s0, &tl_a1), mk("b2", 25.0, s0, &tl_a2));
    let b_sh = mk("bs", 25.0, (-0.0200, -0.0062), &tl_sh);
    let b_tx = mk("bt", 25.0, s0, &tl_tx);
    let b_os = mk("bo", 25.0, s0, &tl_os);
    let b_ol = mk("bl", 25.0, s0, &tl_ol);
    let b_hot = mk("bh", 125.0, s0, &tl_a1);

    let mut b_cap = mk("bc", 25.0, s0, &tl_a1);
    b_cap.setup.gate_cap = 2e-16;
    let mut b_pair = mk("bp", 25.0, s0, &tl_a1);
    b_pair.setup.pair.nmos.l = 2.5e-8;
    let mut b_fam = mk("bf", 25.0, s0, &tl_a1);
    b_fam.setup.family = Family::S2lal;
    let mut b_no_m = mk("bnm", 25.0, s0, &tl_a1);
    b_no_m.tg.tools.tools.models = dir.join("missing.lib");
    let mut b_no_o = mk("bno", 25.0, s0, &tl_a1);
    b_no_o.tg.tools.tools.osdi = dir.join("missing.osdi");

    let t = Timing::new(0.7, 1e-9);
    let t_flat = Timing {
        flat: 0.5 * t.ramp,
        ..t
    };
    let t_harm = t.with_shape(Shape::Harmonic(Bank::ideal(7)));

    let d1 = s2lal_bench::deck(&b1.setup, Cell::Buffer, &t, false, false);
    let mut d_ideal = d1.clone();
    d_ideal.ideal_clocks = false;
    let k_cell = sk::cell_deck_key("cell", b1.tools(), &b1.setup, &t, &d1).unwrap();
    assert_eq!(
        k_cell,
        sk::cell_deck_key("cell", b2.tools(), &b2.setup, &t, &d1).unwrap()
    );
    assert!(k_cell.contains(" deck ") && k_cell.contains(" model "));
    for o in [
        sk::cell_deck_key("cell", b_sh.tools(), &b_sh.setup, &t, &d1).unwrap(),
        sk::cell_deck_key("cell", b_tx.tools(), &b_tx.setup, &t, &d1).unwrap(),
        sk::cell_deck_key("cell", b_os.tools(), &b_os.setup, &t, &d1).unwrap(),
        sk::cell_deck_key("cell", b_ol.tools(), &b_ol.setup, &t, &d1).unwrap(),
        sk::cell_deck_key("cell", b_hot.tools(), &b_hot.setup, &t, &d1).unwrap(),
        sk::cell_deck_key("cell", b1.tools(), &b1.setup, &t, &d_ideal).unwrap(),
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b1.setup,
            &t_flat,
            &s2lal_bench::deck(&b1.setup, Cell::Buffer, &t_flat, false, false),
        )
        .unwrap(),
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b1.setup,
            &t_harm,
            &s2lal_bench::deck(&b1.setup, Cell::Buffer, &t_harm, false, false),
        )
        .unwrap(),
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b1.setup,
            &t,
            &s2lal_bench::deck(&b1.setup, Cell::Buffer, &t, true, false),
        )
        .unwrap(),
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b_fam.setup,
            &t,
            &s2lal_bench::deck(&b_fam.setup, Cell::Buffer, &t, false, false),
        )
        .unwrap(),
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b_cap.setup,
            &t,
            &s2lal_bench::deck(&b_cap.setup, Cell::Buffer, &t, false, false),
        )
        .unwrap(),
    ] {
        assert_ne!(k_cell, o);
    }
    assert_ne!(
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b_fam.setup,
            &t,
            &s2lal_bench::deck(&b_fam.setup, Cell::Buffer, &t, false, false),
        )
        .unwrap(),
        sk::cell_deck_key(
            "cell",
            b1.tools(),
            &b_fam.setup,
            &t,
            &s2lal_bench::deck(&b_fam.setup, Cell::Buffer, &t, false, true),
        )
        .unwrap()
    );
    assert!(sk::cell_deck_key("cell", b_no_m.tools(), &b_no_m.setup, &t, &d1).is_err());
    assert!(sk::cell_deck_key("cell", b_no_o.tools(), &b_no_o.setup, &t, &d1).is_err());

    let k_clk = sk::cell_leak_key("lk", &b1, Cell::Buffer, 0.7).unwrap();
    assert_eq!(
        k_clk,
        sk::cell_leak_key("lk", &b2, Cell::Buffer, 0.7).unwrap()
    );
    for o in [
        sk::cell_leak_key("lk", &b_sh, Cell::Buffer, 0.7).unwrap(),
        sk::cell_leak_key("lk", &b_os, Cell::Buffer, 0.7).unwrap(),
        sk::cell_leak_key("lk", &b_fam, Cell::Buffer, 0.7).unwrap(),
        sk::cell_leak_key("lk", &b_hot, Cell::Buffer, 0.7).unwrap(),
        sk::cell_leak_key("lk", &b1, Cell::And, 0.7).unwrap(),
        sk::cell_leak_key("lk", &b1, Cell::Buffer, 0.5).unwrap(),
    ] {
        assert_ne!(k_clk, o);
    }
    assert!(sk::cell_leak_key("lk", &b_no_m, Cell::Buffer, 0.7).is_err());
    assert!(sk::cell_leak_key("lk", &b_no_o, Cell::Buffer, 0.7).is_err());

    let k_il = sk::inverter_leak_key("il", b1.tools(), &b1.setup.pair, 25.0, 0.7).unwrap();
    assert_eq!(
        k_il,
        sk::inverter_leak_key("il", b2.tools(), &b2.setup.pair, 25.0, 0.7).unwrap()
    );
    for o in [
        sk::inverter_leak_key("il", b_sh.tools(), &b_sh.setup.pair, 25.0, 0.7).unwrap(),
        sk::inverter_leak_key("il", b_os.tools(), &b_os.setup.pair, 25.0, 0.7).unwrap(),
        sk::inverter_leak_key("il", b1.tools(), &b_pair.setup.pair, 25.0, 0.7).unwrap(),
        sk::inverter_leak_key("il", b1.tools(), &b1.setup.pair, 125.0, 0.7).unwrap(),
        sk::inverter_leak_key("il", b1.tools(), &b1.setup.pair, 25.0, 0.5).unwrap(),
    ] {
        assert_ne!(k_il, o);
    }
    assert!(sk::inverter_leak_key("il", b_no_m.tools(), &b1.setup.pair, 25.0, 0.7).is_err());
    assert!(sk::inverter_leak_key("il", b_no_o.tools(), &b1.setup.pair, 25.0, 0.7).is_err());

    let k_rc = sk::rc_key("rc", b1.tools(), 0.7, (10e3, 1e-15), 1e-9).unwrap();
    assert_eq!(
        k_rc,
        sk::rc_key("rc", b2.tools(), 0.7, (10e3, 1e-15), 1e-9).unwrap()
    );
    for o in [
        sk::rc_key("rc", b_os.tools(), 0.7, (10e3, 1e-15), 1e-9).unwrap(),
        sk::rc_key("rc", b1.tools(), 0.5, (10e3, 1e-15), 1e-9).unwrap(),
        sk::rc_key("rc", b1.tools(), 0.7, (20e3, 1e-15), 1e-9).unwrap(),
        sk::rc_key("rc", b1.tools(), 0.7, (10e3, 2e-15), 1e-9).unwrap(),
        sk::rc_key("rc", b1.tools(), 0.7, (10e3, 1e-15), 2e-9).unwrap(),
    ] {
        assert_ne!(k_rc, o);
    }
    assert!(sk::rc_key("rc", b_no_m.tools(), 0.7, (10e3, 1e-15), 1e-9).is_err());
    assert!(sk::rc_key("rc", b_no_o.tools(), 0.7, (10e3, 1e-15), 1e-9).is_err());

    let k_cm = sk::cmos_key("cm", &b1, 0.7, 1e-9, 2).unwrap();
    assert_eq!(k_cm, sk::cmos_key("cm", &b2, 0.7, 1e-9, 2).unwrap());
    for o in [
        sk::cmos_key("cm", &b_sh, 0.7, 1e-9, 2).unwrap(),
        sk::cmos_key("cm", &b_os, 0.7, 1e-9, 2).unwrap(),
        sk::cmos_key("cm", &b_cap, 0.7, 1e-9, 2).unwrap(),
        sk::cmos_key("cm", &b_pair, 0.7, 1e-9, 2).unwrap(),
        sk::cmos_key("cm", &b_hot, 0.7, 1e-9, 2).unwrap(),
        sk::cmos_key("cm", &b1, 0.5, 1e-9, 2).unwrap(),
        sk::cmos_key("cm", &b1, 0.7, 2e-9, 2).unwrap(),
        sk::cmos_key("cm", &b1, 0.7, 1e-9, 4).unwrap(),
    ] {
        assert_ne!(k_cm, o);
    }
    assert!(sk::cmos_key("cm", &b_no_m, 0.7, 1e-9, 2).is_err());
    assert!(sk::cmos_key("cm", &b_no_o, 0.7, 1e-9, 2).is_err());

    let (s1, s2, s_sh, s_os, s_hot, s_pair, s_nm, s_no) = (
        sim_of(&b1),
        sim_of(&b2),
        sim_of(&b_sh),
        sim_of(&b_os),
        sim_of(&b_hot),
        sim_of(&b_pair),
        sim_of(&b_no_m),
        sim_of(&b_no_o),
    );
    let k_ch = sk::chain_key("ch", &s1, 0.7, 300, false).unwrap();
    assert_eq!(k_ch, sk::chain_key("ch", &s2, 0.7, 300, false).unwrap());
    for o in [
        sk::chain_key("ch", &s_sh, 0.7, 300, false).unwrap(),
        sk::chain_key("ch", &s_os, 0.7, 300, false).unwrap(),
        sk::chain_key("ch", &s_hot, 0.7, 300, false).unwrap(),
        sk::chain_key("ch", &s_pair, 0.7, 300, false).unwrap(),
        sk::chain_key("ch", &s1, 0.5, 300, false).unwrap(),
        sk::chain_key("ch", &s1, 0.7, 1000, false).unwrap(),
        sk::chain_key("ch", &s1, 0.7, 300, true).unwrap(),
    ] {
        assert_ne!(k_ch, o);
    }
    assert!(sk::chain_key("ch", &s_nm, 0.7, 300, false).is_err());
    assert!(sk::chain_key("ch", &s_no, 0.7, 300, false).is_err());

    let ind = Inductor {
        c_nom: LOAD,
        q: 20.0,
        fins_t: 1000,
        fins_c: 300,
        t_on: 1e-9,
    };
    let g_ind = Generator::Inductor(ind);
    let g_sw = Generator::Stepwise(Stepwise {
        steps: 4,
        fins: 1000,
        tank: 10.0 * LOAD,
    });
    let edge = 50e-12;
    let k_st = sk::standalone_key("st", &s1, &t, &g_ind, LOAD, edge).unwrap();
    assert_eq!(
        k_st,
        sk::standalone_key("st", &s2, &t, &g_ind, LOAD, edge).unwrap()
    );
    for o in [
        sk::standalone_key("st", &s_sh, &t, &g_ind, LOAD, edge).unwrap(),
        sk::standalone_key("st", &s_os, &t, &g_ind, LOAD, edge).unwrap(),
        sk::standalone_key("st", &s_hot, &t, &g_ind, LOAD, edge).unwrap(),
        sk::standalone_key("st", &s_pair, &t, &g_ind, LOAD, edge).unwrap(),
        sk::standalone_key("st", &s1, &t, &g_sw, LOAD, edge).unwrap(),
        sk::standalone_key("st", &s1, &t, &g_ind, 1.3 * LOAD, edge).unwrap(),
        sk::standalone_key("st", &s1, &t, &g_ind, LOAD, 60e-12).unwrap(),
    ] {
        assert_ne!(k_st, o);
    }
    assert!(sk::standalone_key("st", &s_nm, &t, &g_ind, LOAD, edge).is_err());
    assert!(sk::standalone_key("st", &s_no, &t, &g_ind, LOAD, edge).is_err());

    let k_cal = sk::calibrate_key("cal", &s1, &t, ind, LOAD, edge).unwrap();
    assert_eq!(
        k_cal,
        sk::calibrate_key("cal", &s2, &t, ind, LOAD, edge).unwrap()
    );
    for o in [
        sk::calibrate_key("cal", &s_sh, &t, ind, LOAD, edge).unwrap(),
        sk::calibrate_key("cal", &s_os, &t, ind, LOAD, edge).unwrap(),
        sk::calibrate_key("cal", &s_hot, &t, ind, LOAD, edge).unwrap(),
        sk::calibrate_key("cal", &s1, &t, Inductor { q: 50.0, ..ind }, LOAD, edge).unwrap(),
        sk::calibrate_key("cal", &s1, &t, ind, 0.7 * LOAD, edge).unwrap(),
        sk::calibrate_key("cal", &s1, &t, ind, LOAD, 70e-12).unwrap(),
    ] {
        assert_ne!(k_cal, o);
    }
    assert!(sk::calibrate_key("cal", &s_nm, &t, ind, LOAD, edge).is_err());
    assert!(sk::calibrate_key("cal", &s_no, &t, ind, LOAD, edge).is_err());

    let start_a = Start {
        rec: Recorded::from_values(&t, PHASE, vec![0.0, 0.35, 0.7, 0.35]),
        tanks: vec![0.25, 0.5],
    };
    let start_t = Start {
        tanks: vec![0.26, 0.5],
        ..start_a.clone()
    };
    let start_r = Start {
        rec: Recorded::from_values(&t, PHASE, vec![0.0, 0.36, 0.7, 0.35]),
        ..start_a.clone()
    };
    let k_drv_s =
        sk::driven_key("drv", &b1, &t, &g_ind, (LOAD, 1e4, edge), Some(&start_a)).unwrap();
    assert_eq!(
        k_drv_s,
        sk::driven_key("drv", &b2, &t, &g_ind, (LOAD, 1e4, edge), Some(&start_a)).unwrap()
    );
    for o in [
        sk::driven_key("drv", &b_sh, &t, &g_ind, (LOAD, 1e4, edge), Some(&start_a)).unwrap(),
        sk::driven_key("drv", &b_os, &t, &g_ind, (LOAD, 1e4, edge), Some(&start_a)).unwrap(),
        sk::driven_key("drv", &b1, &t, &g_ind, (LOAD, 2e4, edge), Some(&start_a)).unwrap(),
        sk::driven_key("drv", &b1, &t, &g_ind, (LOAD, 1e4, edge), Some(&start_t)).unwrap(),
        sk::driven_key("drv", &b1, &t, &g_ind, (LOAD, 1e4, edge), Some(&start_r)).unwrap(),
        sk::driven_key("drv", &b1, &t, &g_ind, (LOAD, 1e4, edge), None).unwrap(),
    ] {
        assert_ne!(k_drv_s, o);
    }
    let k_drv_n = sk::driven_key("drv", &b1, &t, &g_ind, (LOAD, 1e4, edge), None).unwrap();
    assert_ne!(
        k_drv_n,
        sk::driven_key("drv", &b1, &t, &g_ind, (1.2 * LOAD, 1e4, edge), None).unwrap()
    );
    assert!(sk::driven_key("drv", &b_no_m, &t, &g_ind, (LOAD, 1e4, edge), None).is_err());
    assert!(sk::driven_key("drv", &b_no_o, &t, &g_ind, (LOAD, 1e4, edge), None).is_err());

    let k_cg = sk::cgate_key("cg", &s1, 0.5, 1000).unwrap();
    assert_eq!(k_cg, sk::cgate_key("cg", &s2, 0.5, 1000).unwrap());
    for o in [
        sk::cgate_key("cg", &s_sh, 0.5, 1000).unwrap(),
        sk::cgate_key("cg", &s_os, 0.5, 1000).unwrap(),
        sk::cgate_key("cg", &s_hot, 0.5, 1000).unwrap(),
        sk::cgate_key("cg", &s_pair, 0.5, 1000).unwrap(),
        sk::cgate_key("cg", &s1, 0.7, 1000).unwrap(),
        sk::cgate_key("cg", &s1, 0.5, 3000).unwrap(),
    ] {
        assert_ne!(k_cg, o);
    }
    assert!(sk::cgate_key("cg", &s_nm, 0.5, 1000).is_err());
    assert!(sk::cgate_key("cg", &s_no, 0.5, 1000).is_err());

    let tank = GateTank {
        cell: Inductor {
            c_nom: 5e-13,
            q: TANK_Q,
            fins_t: 100,
            fins_c: 100,
            t_on: 50e-12,
        },
        half: 50e-12,
    };
    let tank_cgate = GateTank {
        cell: Inductor {
            c_nom: 6e-13,
            ..tank.cell
        },
        ..tank
    };
    let tank_q = GateTank {
        cell: Inductor {
            q: 20.0,
            ..tank.cell
        },
        ..tank
    };
    let tank_fins = GateTank {
        cell: Inductor {
            fins_t: 300,
            ..tank.cell
        },
        ..tank
    };
    let k_tk = sk::tank_cal_key("tk", &s1, &t, tank, 1000, edge).unwrap();
    assert_eq!(
        k_tk,
        sk::tank_cal_key("tk", &s2, &t, tank, 1000, edge).unwrap()
    );
    for o in [
        sk::tank_cal_key("tk", &s_sh, &t, tank, 1000, edge).unwrap(),
        sk::tank_cal_key("tk", &s_os, &t, tank, 1000, edge).unwrap(),
        sk::tank_cal_key("tk", &s_hot, &t, tank, 1000, edge).unwrap(),
        sk::tank_cal_key("tk", &s1, &t, tank_cgate, 1000, edge).unwrap(),
        sk::tank_cal_key("tk", &s1, &t, tank_q, 1000, edge).unwrap(),
        sk::tank_cal_key("tk", &s1, &t, tank_fins, 1000, edge).unwrap(),
        sk::tank_cal_key("tk", &s1, &t, tank, 3000, edge).unwrap(),
    ] {
        assert_ne!(k_tk, o);
    }
    assert!(sk::tank_cal_key("tk", &s_nm, &t, tank, 1000, edge).is_err());
    assert!(sk::tank_cal_key("tk", &s_no, &t, tank, 1000, edge).is_err());

    let k_ic = sk::in_situ_cal_key("ic", &s1, &t, (ind, &tank), (LOAD, edge)).unwrap();
    assert_eq!(
        k_ic,
        sk::in_situ_cal_key("ic", &s2, &t, (ind, &tank), (LOAD, edge)).unwrap()
    );
    for o in [
        sk::in_situ_cal_key("ic", &s_sh, &t, (ind, &tank), (LOAD, edge)).unwrap(),
        sk::in_situ_cal_key("ic", &s_os, &t, (ind, &tank), (LOAD, edge)).unwrap(),
        sk::in_situ_cal_key("ic", &s_hot, &t, (ind, &tank), (LOAD, edge)).unwrap(),
        sk::in_situ_cal_key("ic", &s1, &t, (ind, &tank_cgate), (LOAD, edge)).unwrap(),
        sk::in_situ_cal_key("ic", &s1, &t, (ind, &tank_q), (LOAD, edge)).unwrap(),
        sk::in_situ_cal_key("ic", &s1, &t, (ind, &tank), (1.3 * LOAD, edge)).unwrap(),
    ] {
        assert_ne!(k_ic, o);
    }
    assert!(sk::in_situ_cal_key("ic", &s_nm, &t, (ind, &tank), (LOAD, edge)).is_err());
    assert!(sk::in_situ_cal_key("ic", &s_no, &t, (ind, &tank), (LOAD, edge)).is_err());

    let k_is = sk::in_situ_key("is", &s1, &t, (&ind, &tank), (LOAD, edge)).unwrap();
    assert_eq!(
        k_is,
        sk::in_situ_key("is", &s2, &t, (&ind, &tank), (LOAD, edge)).unwrap()
    );
    for o in [
        sk::in_situ_key("is", &s_sh, &t, (&ind, &tank), (LOAD, edge)).unwrap(),
        sk::in_situ_key("is", &s_os, &t, (&ind, &tank), (LOAD, edge)).unwrap(),
        sk::in_situ_key("is", &s_hot, &t, (&ind, &tank), (LOAD, edge)).unwrap(),
        sk::in_situ_key("is", &s1, &t, (&ind, &tank_cgate), (LOAD, edge)).unwrap(),
        sk::in_situ_key("is", &s1, &t, (&ind, &tank_q), (LOAD, edge)).unwrap(),
        sk::in_situ_key("is", &s1, &t, (&ind, &tank_fins), (LOAD, edge)).unwrap(),
        sk::in_situ_key(
            "is",
            &s1,
            &t,
            (
                &Inductor {
                    t_on: 0.9e-9,
                    ..ind
                },
                &tank,
            ),
            (LOAD, edge),
        )
        .unwrap(),
        sk::in_situ_key("is", &s1, &t, (&ind, &tank), (0.7 * LOAD, edge)).unwrap(),
    ] {
        assert_ne!(k_is, o);
    }
    assert!(sk::in_situ_key("is", &s_nm, &t, (&ind, &tank), (LOAD, edge)).is_err());
    assert!(sk::in_situ_key("is", &s_no, &t, (&ind, &tank), (LOAD, edge)).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}
