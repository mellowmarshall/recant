//! Tool-free cache-key tests for Slice 1 (`vdd_flavor`, `vdd_flavor_candidates`,
//! `lal2_clampgen_report`, and `lal2_ring_run`; issues #586, #2221, #2231):
//! verifies deterministic hits across distinct temp model/tools paths, cache
//! misses on every mutated input (Liberty, PEX, cards, `bsimcmg_parameters.include`,
//! `dvtshift`, `bsimcmg.osdi`, deck/device/timing fields), fail-closed errors
//! on missing files, and live frozen-cache replay/invalidation at the call sites.

use std::path::{Path, PathBuf};

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{sample_bench, sample_tools};
use recant_spice::calibration::{self, Shift};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::energy::Flow;
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::lal2_clampgen::{self as clampgen, FINS, Generator};
use recant_spice::lal2_clampgen_report;
use recant_spice::lal2_ring_run::{self as rr, Job as RingJob, RingOutcome};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::Outcome;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_leakage::Leak;
use recant_spice::vdd_flavor::{self as vf, Cond};
use recant_spice::vdd_flavor_candidates as vc;
use recant_spice::vdd_flavor_chain::Chain;
use recant_spice::vdd_flavor_results::{Results, Run};

const LIB_LVT_TT: &str = include_str!("../data/invx1_lvt_tt.lib");
const PEX_LVT: &str = include_str!("../data/invx1_lvt_pex.sp");
const PARAMS_BASE: &str = "`MPRco(toxg, 1.8e-9, \"tox\")\n\
`MPRco(dvtshift, 0.0, \"shift\")\n\
`MPRco(hfin, 3.2e-8, \"hfin\")\n\
`MPRco(tfin, 6.5e-9, \"tfin\")\n";
const PM_BASE: &str = ".model nmos_lvt nmos level=72\n\
+ toxg=1.80e-9 dvtshift=0 hfin=3.2e-8 tfin=6.5e-9\n\
.model pmos_lvt pmos level=72\n\
+ toxg=1.95e-9 dvtshift=0 hfin=3.2e-8 tfin=6.5e-9\n";

fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("vf-cache-keys")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).expect("create parent dir");
    }
    std::fs::write(path, bytes).expect("write fixture file");
}

fn write_tools_dir(dir: &Path, lib: &str, pex: &str, params: &str, pm: &str, osdi: &[u8]) {
    for corner in ["TT", "FF", "SS"] {
        write_file(
            &asap7::liberty_path(dir, Flavor::Lvt, corner),
            lib.as_bytes(),
        );
        write_file(
            &dir.join(format!("src/asap7-models/7nm_{corner}_160803.pm")),
            pm.as_bytes(),
        );
    }
    write_file(&dir.join("asap7-lib/pex_L.sp"), pex.as_bytes());
    write_file(
        &dir.join("src/va/bsimcmg_parameters.include"),
        params.as_bytes(),
    );
    write_file(&dir.join("src/va/bsimcmg.osdi"), osdi);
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

fn flow(delivered: f64, returned: f64) -> Flow {
    Flow {
        delivered,
        returned,
    }
}

fn sample_ring_outcome() -> RingOutcome {
    RingOutcome {
        cycles: 4,
        clocks: flow(4e-16, 3.5e-16),
        clamps: flow(1e-17, 0.8e-17),
        supply: Flow::default(),
        write: Flow::default(),
        swing: [0.002, 0.002],
        track: [0.01, 0.01],
        rule: [0.001, 0.001],
        start: 0.001,
        points: 512,
    }
}

fn sample_generator() -> Generator {
    Generator {
        clocks: flow(2e-16, 1.5e-16),
        supply: flow(1e-18, 0.0),
        cycles: clampgen::HOLD,
        track: 0.01,
    }
}

fn sample_vf_results_with_pick(flavor: Flavor, vdd: f64, ramp: f64) -> Results {
    let outcome = Outcome {
        ops: 2,
        phases: vec![Flow::default(); 8],
        data: Flow::default(),
        supply: flow(1e-17, 0.0),
        clamps: Flow::default(),
        swing_error: 0.001,
        worst: "q0h".into(),
        track: Some((0.005, "q0h at 1e-7 s".into())),
        devices: None,
        loads: 0.0,
        transistors: 12,
        points: 100,
    };
    let mut r = Results::default();
    for cond in Cond::all() {
        for v in [vdd, 0.50] {
            for cell in [Cell::Buffer, Cell::And, Cell::Latch, Cell::Cswap] {
                r.runs.push(Run {
                    cell,
                    flavor,
                    cond,
                    timing: Timing::new(v, ramp),
                    outcome: Some(outcome.clone()),
                    window: Some(0.005),
                    rule: Some(0.001),
                    error: None,
                });
            }
        }
    }
    r
}

#[test]
fn shift_key_is_portable_tracks_all_fit_inputs_and_fails_closed() {
    let root = fresh_dir("shift-key");
    let t_a = root.join("tools-a");
    let t_b = root.join("tools-b");
    write_tools_dir(&t_a, LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1");
    write_tools_dir(&t_b, LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1");

    let k_a = vf::shift_key(&t_a, Flavor::Lvt, "TT").expect("shift_key a");
    let k_b = vf::shift_key(&t_b, Flavor::Lvt, "TT").expect("shift_key b");
    assert_eq!(k_a, k_b);
    assert!(k_a.starts_with("vf shift LVT TT lib "));
    assert!(k_a.contains(" pex ") && k_a.contains(" cards ") && k_a.contains(" osdi "));

    let lib_ed = format!("{LIB_LVT_TT}\n/* edited */\n");
    let pex_ed = format!("{PEX_LVT}\n* edited\n");
    let par_ed = PARAMS_BASE.replace("`MPRco(tfin, 6.5e-9, \"tfin\")\n", "");
    let pm_ed = PM_BASE.replace("toxg=1.80e-9", "toxg=1.85e-9");
    type ToolsVariant<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a [u8]);
    let variants: [ToolsVariant<'_>; 6] = [
        ("lib", &lib_ed, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1"),
        ("pex", LIB_LVT_TT, &pex_ed, PARAMS_BASE, PM_BASE, b"osdi-v1"),
        ("par", LIB_LVT_TT, PEX_LVT, &par_ed, PM_BASE, b"osdi-v1"),
        ("pm", LIB_LVT_TT, PEX_LVT, PARAMS_BASE, &pm_ed, b"osdi-v1"),
        ("ob", LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v2"),
        ("ol", LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1+"),
    ];
    for (tag, lib, pex, par, pm, osdi) in variants {
        let td = root.join(format!("tools-{tag}"));
        write_tools_dir(&td, lib, pex, par, pm, osdi);
        assert_ne!(k_a, vf::shift_key(&td, Flavor::Lvt, "TT").unwrap(), "{tag}");
    }

    for rel in [
        "asap7-lib/asap7sc7p5t_INVBUF_LVT_TT_nldm_220122.lib",
        "asap7-lib/pex_L.sp",
        "src/va/bsimcmg_parameters.include",
        "src/asap7-models/7nm_TT_160803.pm",
        "src/va/bsimcmg.osdi",
    ] {
        let td = root.join(format!("miss-{}", rel.replace(['/', '.'], "_")));
        write_tools_dir(&td, LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1");
        std::fs::remove_file(td.join(rel)).expect("remove required input");
        assert!(vf::shift_key(&td, Flavor::Lvt, "TT").is_err(), "{rel}");
    }

    let mut cache = Cache::open(None).expect("memory cache");
    cache
        .numbers("vf shift LVT TT", || Ok(vec![0.01, -0.01]))
        .unwrap();
    cache.numbers(&k_a, || Ok(vec![-0.0161, -0.0062])).unwrap();
    cache.freeze();

    let b = vf::bench(&t_b, &mut cache, Flavor::Lvt, Cond::TYPICAL).expect("relocated hit");
    assert_eq!(b.tg.shift, (-0.0161, -0.0062));
    assert!(
        vf::bench(
            &root.join("tools-lib"),
            &mut cache,
            Flavor::Lvt,
            Cond::TYPICAL
        )
        .is_err()
    );
    assert!(
        vf::bench(
            &root.join("tools-ob"),
            &mut cache,
            Flavor::Lvt,
            Cond::TYPICAL
        )
        .is_err()
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn vt_tg_chain_leak_clampgen_and_ring_keys_track_all_inputs_and_fail_closed() {
    let dir = fresh_dir("all-keys");
    let card_a = shifted_card(-0.0161, -0.0062, 1.80);
    let card_sh = shifted_card(-0.0200, -0.0062, 1.80);
    let card_tx = shifted_card(-0.0161, -0.0062, 1.85);

    let tl_a1 = sample_tools(&dir.join("p1"), "a1", &card_a, b"osdi-1");
    let tl_a2 = sample_tools(&dir.join("p2"), "a2", &card_a, b"osdi-1");
    let tl_sh = sample_tools(&dir.join("p3"), "sh", &card_sh, b"osdi-1");
    let tl_tx = sample_tools(&dir.join("p4"), "tx", &card_tx, b"osdi-1");
    let tl_os = sample_tools(&dir.join("p5"), "os", &card_a, b"osdi-2");

    let mk = |tag: &str, temp: f64, sh: (f64, f64), tl: &recant_spice::deck::Tools| {
        sample_bench(&dir.join(tag), tag, Flavor::Lvt, ("TT", temp), sh, tl)
    };
    let s0 = (-0.0161, -0.0062);
    let (b1, b2) = (mk("b1", 25.0, s0, &tl_a1), mk("b2", 25.0, s0, &tl_a2));
    let b_shift = mk("bs", 25.0, (-0.0200, -0.0062), &tl_sh);
    let b_toxg = mk("bt", 25.0, s0, &tl_tx);
    let b_osdi = mk("bo", 25.0, s0, &tl_os);

    let mut b_cell = mk("bc", 25.0, s0, &tl_a1);
    b_cell.tg.cell.nmos.nfin = 4;
    let mut b_tg = mk("bg", 25.0, s0, &tl_a1);
    b_tg.tg.tg.contact = (42.0, 42.0);
    let mut b_cap = mk("bp", 25.0, s0, &tl_a1);
    b_cap.setup.gate_cap = 2.0e-16;
    let mut b_pair = mk("br", 25.0, s0, &tl_a1);
    b_pair.setup.pair.nmos.l = 2.5e-8;
    let mut b_fam = mk("bf", 25.0, s0, &tl_a1);
    b_fam.setup.family = Family::S2lal;
    let b_temp = mk("bm", 125.0, s0, &tl_a1);
    let mut b_no_models = mk("bnm", 25.0, s0, &tl_a1);
    b_no_models.tg.tools.tools.models = dir.join("missing.lib");
    let mut b_no_osdi = mk("bno", 25.0, s0, &tl_a1);
    b_no_osdi.tg.tools.tools.osdi = dir.join("missing.osdi");

    let hot = Cond {
        corner: "TT",
        temp: 125.0,
    };
    let t = Timing::new(0.55, 100e-9);
    let t_flat = Timing {
        flat: 0.5 * t.ramp,
        ..t
    };
    let t_harm = t.with_shape(Shape::Harmonic(Bank::ideal(9)));
    let ch = Chain {
        depth: 2,
        fanout: 3,
    };

    let k_vt = vf::vt_key(&b1, Flavor::Lvt, Cond::TYPICAL).unwrap();
    assert_eq!(k_vt, vf::vt_key(&b2, Flavor::Lvt, Cond::TYPICAL).unwrap());
    assert!(k_vt.contains(" deck ") && k_vt.contains(" model "));
    for other in [
        vf::vt_key(&b_shift, Flavor::Lvt, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b_toxg, Flavor::Lvt, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b_osdi, Flavor::Lvt, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b_cell, Flavor::Lvt, Cond::TYPICAL).unwrap(),
        vf::vt_key(&b1, Flavor::Lvt, hot).unwrap(),
    ] {
        assert_ne!(k_vt, other);
    }
    assert!(vf::vt_key(&b_no_models, Flavor::Lvt, Cond::TYPICAL).is_err());
    assert!(vf::vt_key(&b_no_osdi, Flavor::Lvt, Cond::TYPICAL).is_err());

    let k_tg = vf::tg_key(&b1, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap();
    assert_eq!(
        k_tg,
        vf::tg_key(&b2, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap()
    );
    assert!(k_tg.contains(" deck ") && k_tg.contains(" model "));
    for other in [
        vf::tg_key(&b_shift, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap(),
        vf::tg_key(&b_toxg, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap(),
        vf::tg_key(&b_osdi, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap(),
        vf::tg_key(&b_tg, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap(),
        vf::tg_key(&b1, Flavor::Lvt, hot, 0.55).unwrap(),
        vf::tg_key(&b1, Flavor::Lvt, Cond::TYPICAL, 0.60).unwrap(),
    ] {
        assert_ne!(k_tg, other);
    }
    assert!(vf::tg_key(&b_no_models, Flavor::Lvt, Cond::TYPICAL, 0.55).is_err());
    assert!(vf::tg_key(&b_no_osdi, Flavor::Lvt, Cond::TYPICAL, 0.55).is_err());

    let k_ch = vf::chain_key(&b1, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap();
    assert_eq!(
        k_ch,
        vf::chain_key(&b2, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap()
    );
    assert!(k_ch.contains(" deck ") && k_ch.contains(" model "));
    for other in [
        vf::chain_key(&b_shift, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap(),
        vf::chain_key(&b_toxg, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap(),
        vf::chain_key(&b_osdi, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap(),
        vf::chain_key(&b_cap, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap(),
        vf::chain_key(&b_pair, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap(),
        vf::chain_key(&b1, Flavor::Lvt, hot, ch, &t).unwrap(),
        vf::chain_key(&b1, Flavor::Lvt, Cond::TYPICAL, ch, &t_flat).unwrap(),
        vf::chain_key(&b1, Flavor::Lvt, Cond::TYPICAL, ch, &t_harm).unwrap(),
    ] {
        assert_ne!(k_ch, other);
    }
    assert!(vf::chain_key(&b_no_models, Flavor::Lvt, Cond::TYPICAL, ch, &t).is_err());
    assert!(vf::chain_key(&b_no_osdi, Flavor::Lvt, Cond::TYPICAL, ch, &t).is_err());

    let k_lk = vc::leak_key(&b1, Cell::Buffer, Flavor::Lvt, 0.55).unwrap();
    assert_eq!(
        k_lk,
        vc::leak_key(&b2, Cell::Buffer, Flavor::Lvt, 0.55).unwrap()
    );
    assert!(k_lk.contains(" deck ") && k_lk.contains(" model "));
    for other in [
        vc::leak_key(&b_shift, Cell::Buffer, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b_toxg, Cell::Buffer, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b_osdi, Cell::Buffer, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b_pair, Cell::Buffer, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b_fam, Cell::Buffer, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b_temp, Cell::Buffer, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b1, Cell::Latch, Flavor::Lvt, 0.55).unwrap(),
        vc::leak_key(&b1, Cell::Buffer, Flavor::Lvt, 0.60).unwrap(),
    ] {
        assert_ne!(k_lk, other);
    }
    assert!(vc::leak_key(&b_no_models, Cell::Buffer, Flavor::Lvt, 0.55).is_err());
    assert!(vc::leak_key(&b_no_osdi, Cell::Buffer, Flavor::Lvt, 0.55).is_err());

    let k_gen = lal2_clampgen_report::run_key(&b1, Flavor::Lvt, &t, 1).unwrap();
    assert_eq!(
        k_gen,
        lal2_clampgen_report::run_key(&b2, Flavor::Lvt, &t, 1).unwrap()
    );
    assert!(k_gen.contains(" deck ") && k_gen.contains(" model "));
    for other in [
        lal2_clampgen_report::run_key(&b_shift, Flavor::Lvt, &t, 1).unwrap(),
        lal2_clampgen_report::run_key(&b_toxg, Flavor::Lvt, &t, 1).unwrap(),
        lal2_clampgen_report::run_key(&b_osdi, Flavor::Lvt, &t, 1).unwrap(),
        lal2_clampgen_report::run_key(&b_cap, Flavor::Lvt, &t, 1).unwrap(),
        lal2_clampgen_report::run_key(&b_pair, Flavor::Lvt, &t, 1).unwrap(),
        lal2_clampgen_report::run_key(&b1, Flavor::Lvt, &t, 2).unwrap(),
        lal2_clampgen_report::run_key(&b1, Flavor::Lvt, &t_flat, 1).unwrap(),
        lal2_clampgen_report::run_key(&b1, Flavor::Lvt, &t_harm, 1).unwrap(),
    ] {
        assert_ne!(k_gen, other);
    }
    assert!(lal2_clampgen_report::run_key(&b_no_models, Flavor::Lvt, &t, 1).is_err());
    assert!(lal2_clampgen_report::run_key(&b_no_osdi, Flavor::Lvt, &t, 1).is_err());

    let job: RingJob = (Cond::TYPICAL, t, 8, 4, false);
    let k_ring = rr::job_key(&b1, Flavor::Lvt, &job).unwrap();
    assert_eq!(k_ring, rr::job_key(&b2, Flavor::Lvt, &job).unwrap());
    assert!(k_ring.contains(" deck ") && k_ring.contains(" model "));
    for other in [
        rr::job_key(&b_shift, Flavor::Lvt, &job).unwrap(),
        rr::job_key(&b_toxg, Flavor::Lvt, &job).unwrap(),
        rr::job_key(&b_osdi, Flavor::Lvt, &job).unwrap(),
        rr::job_key(&b_pair, Flavor::Lvt, &job).unwrap(),
        rr::job_key(&b1, Flavor::Lvt, &(Cond::TYPICAL, t, 8, 4, true)).unwrap(),
        rr::job_key(&b1, Flavor::Lvt, &(Cond::TYPICAL, t, 16, 4, false)).unwrap(),
        rr::job_key(&b1, Flavor::Lvt, &(Cond::TYPICAL, t, 8, 6, false)).unwrap(),
        rr::job_key(&b1, Flavor::Lvt, &(hot, t, 8, 4, false)).unwrap(),
        rr::job_key(&b1, Flavor::Lvt, &(Cond::TYPICAL, t_flat, 8, 4, false)).unwrap(),
        rr::job_key(&b1, Flavor::Lvt, &(Cond::TYPICAL, t_harm, 8, 4, false)).unwrap(),
    ] {
        assert_ne!(k_ring, other);
    }
    assert!(rr::job_key(&b_no_models, Flavor::Lvt, &job).is_err());
    assert!(rr::job_key(&b_no_osdi, Flavor::Lvt, &job).is_err());

    let mut cache = Cache::open(None).expect("memory cache");
    let leak_val = Leak {
        power: 1e-12,
        range: (0.8e-12, 1.2e-12),
        states: 80,
    };
    cache.numbers(&k_vt, || Ok(vec![0.25, 0.24])).unwrap();
    cache.leak(&k_lk, || Ok(leak_val)).unwrap();
    cache.freeze();

    assert_eq!(
        cache.numbers(&k_vt, || Err("miss".into())).unwrap(),
        vec![0.25, 0.24]
    );
    let k_vt_sh = vf::vt_key(&b_shift, Flavor::Lvt, Cond::TYPICAL).unwrap();
    assert!(cache.numbers(&k_vt_sh, || Err("miss".into())).is_err());
    assert_eq!(cache.leak(&k_lk, || Err("miss".into())).unwrap(), leak_val);
    let k_lk_os = vc::leak_key(&b_osdi, Cell::Buffer, Flavor::Lvt, 0.55).unwrap();
    assert!(cache.leak(&k_lk_os, || Err("miss".into())).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ring_clampgen_and_grid_call_sites_replay_matching_cache_and_miss_on_moved_model() {
    let root = fresh_dir("call-sites");
    let (t_a, t_b, t_moved) = (root.join("a"), root.join("b"), root.join("moved"));
    write_tools_dir(&t_a, LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1");
    write_tools_dir(&t_b, LIB_LVT_TT, PEX_LVT, PARAMS_BASE, PM_BASE, b"osdi-v1");
    let pm_moved = PM_BASE.replace("toxg=1.80e-9", "toxg=1.90e-9");
    write_tools_dir(
        &t_moved,
        LIB_LVT_TT,
        PEX_LVT,
        PARAMS_BASE,
        &pm_moved,
        b"osdi-v1",
    );

    let mut cache = Cache::open(None).expect("memory cache");
    for corner in ["TT", "FF", "SS"] {
        let sk_a = vf::shift_key(&t_a, Flavor::Lvt, corner).unwrap();
        let sk_m = vf::shift_key(&t_moved, Flavor::Lvt, corner).unwrap();
        cache.numbers(&sk_a, || Ok(vec![-0.0161, -0.0062])).unwrap();
        cache.numbers(&sk_m, || Ok(vec![-0.0161, -0.0062])).unwrap();
    }

    let b_a = vf::bench(&t_a, &mut cache, Flavor::Lvt, Cond::TYPICAL).unwrap();
    let t = Timing::new(0.55, 100e-9);
    let ch = Chain {
        depth: 1,
        fanout: 1,
    };
    let vk = vf::vt_key(&b_a, Flavor::Lvt, Cond::TYPICAL).unwrap();
    let tk = vf::tg_key(&b_a, Flavor::Lvt, Cond::TYPICAL, 0.55).unwrap();
    let ck = vf::chain_key(&b_a, Flavor::Lvt, Cond::TYPICAL, ch, &t).unwrap();
    cache.numbers(&vk, || Ok(vec![0.25, 0.24])).unwrap();
    cache.numbers(&tk, || Ok(vec![1e4, 2e4, 4e4, 6e4])).unwrap();
    cache.numbers(&ck, || Ok(vec![0.002, 5e-11])).unwrap();
    cache
        .numbers("vf vt LVT TT 25 °C", || Ok(vec![0.99, 0.99]))
        .unwrap();
    cache
        .numbers("vf tg LVT TT 25 °C 0.55", || Ok(vec![9e4; 4]))
        .unwrap();
    cache
        .numbers("vf chain LVT TT 25 °C 0.55 1e-7 1 1", || {
            Ok(vec![0.9, 9e-9])
        })
        .unwrap();

    let ring_job: RingJob = (Cond::TYPICAL, t, 8, 4, false);
    let ring_k = rr::job_key(&b_a, Flavor::Lvt, &ring_job).unwrap();
    let ring_o = sample_ring_outcome();
    let ring_nums = vec![
        ring_o.cycles as f64,
        ring_o.clocks.delivered,
        ring_o.clocks.returned,
        ring_o.clamps.delivered,
        ring_o.clamps.returned,
        ring_o.supply.delivered,
        ring_o.supply.returned,
        ring_o.write.delivered,
        ring_o.write.returned,
        ring_o.swing[0],
        ring_o.swing[1],
        ring_o.track[0],
        ring_o.track[1],
        ring_o.rule[0],
        ring_o.rule[1],
        ring_o.start,
        ring_o.points as f64,
    ];
    let legacy_ring = rr::key(Flavor::Lvt, Cond::TYPICAL, &t, 8, 4, false);
    cache
        .numbers(&legacy_ring, || Ok(ring_nums.clone()))
        .unwrap();
    cache.numbers(&ring_k, || Ok(ring_nums)).unwrap();

    let gen_val = sample_generator();
    for fins in FINS {
        let gk = lal2_clampgen_report::run_key(&b_a, Flavor::Lvt, &t, fins).unwrap();
        cache.numbers(&gk, || Ok(gen_val.to_numbers())).unwrap();
    }
    cache.freeze();

    let quiet = |_: &str| {};
    assert_eq!(
        rr::run_jobs(&t_b, &mut cache, Flavor::Lvt, &[ring_job], &quiet).unwrap(),
        vec![(ring_job, ring_o)]
    );
    assert!(
        rr::run_jobs(&t_moved, &mut cache, Flavor::Lvt, &[ring_job], &quiet)
            .unwrap()
            .is_empty()
    );

    let res = sample_vf_results_with_pick(Flavor::Lvt, 0.55, 100e-9);
    assert!(lal2_clampgen_report::points(&res).iter().any(|(r, p, s)| {
        (*r, p.flavor, p.vdd, *s) == (100e-9, Flavor::Lvt, 0.55, Shape::Trapezoid)
    }));
    let rows_hit = lal2_clampgen_report::run_all(&t_b, &res, &mut cache, &quiet).unwrap();
    assert!(!rows_hit.is_empty() && rows_hit.iter().all(|row| row.generator == Some(gen_val)));
    let rows_miss = lal2_clampgen_report::run_all(&t_moved, &res, &mut cache, &quiet).unwrap();
    assert!(!rows_miss.is_empty() && rows_miss.iter().all(|row| row.generator.is_none()));

    let mut grid_hit = Results::default();
    vf::run_grid(&t_b, &mut cache, Flavor::Lvt, &mut grid_hit, &quiet).unwrap();
    assert!(grid_hit.tgate.iter().any(|g| {
        g.cond == Cond::TYPICAL
            && g.vdd == 0.55
            && g.r == Some((1e4, [2e4, 4e4, 6e4]))
            && g.vt == (0.25, 0.24)
    }));
    assert!(grid_hit.chain.iter().any(|c| {
        c.cond == Cond::TYPICAL && c.timing == t && c.chain == ch && c.arrival.is_some()
    }));

    let mut grid_miss = Results::default();
    vf::run_grid(&t_moved, &mut cache, Flavor::Lvt, &mut grid_miss, &quiet).unwrap();
    assert!(grid_miss.tgate.is_empty());
    assert!(grid_miss.chain.iter().all(|c| c.arrival.is_none()));

    let _ = std::fs::remove_dir_all(&root);
}
