//! Live frozen-cache replay and invalidation tests for Slice 2 call sites
//! (`breakeven_sweep::probe`, `breakeven_followup::overshoots`, and
//! `breakeven_followup::driven`; issues #586, #2221, #2231, #2233): verifies
//! relocated tools dirs hit hardened keys, decoy legacy keys are ignored, and
//! moved model cards or OSDI binaries fail closed with zero live `ngspice`.

use std::path::{Path, PathBuf};

use recant_spice::asap7::{self, Flavor};
use recant_spice::breakeven::{CLAMPS, QS, RAMPS, TRANSFER_FINS, VDDS};
use recant_spice::breakeven_followup as bf;
use recant_spice::breakeven_gate::{GateTank, TANK_HALVES, TANK_Q, TANK_SIZES, TankRun};
use recant_spice::breakeven_sweep::{self as bs, Results as BeResults};
use recant_spice::clockgen::{Generator, Inductor};
use recant_spice::clockgen_measure::GenRun;
use recant_spice::clockgen_run::{Chain, Sim};
use recant_spice::clockgen_sweep::LOAD;
use recant_spice::clocks::Timing;
use recant_spice::energy::Flow;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self, Outcome};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_load::Fanout;
use recant_spice::s2lal_reference::Cmos;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::sweep_cache_key as sk;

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
        .join("sweep-cache-replay")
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

fn write_tools_dir(dir: &Path, pm: &str, osdi: &[u8]) {
    write_file(
        &asap7::liberty_path(dir, Flavor::Lvt, "TT"),
        LIB_LVT_TT.as_bytes(),
    );
    write_file(&dir.join("asap7-lib/pex_L.sp"), PEX_LVT.as_bytes());
    write_file(
        &dir.join("src/va/bsimcmg_parameters.include"),
        PARAMS_BASE.as_bytes(),
    );
    write_file(
        &dir.join("src/asap7-models/7nm_TT_160803.pm"),
        pm.as_bytes(),
    );
    write_file(&dir.join("src/va/bsimcmg.osdi"), osdi);
}

fn sim_of(b: &Bench) -> Sim<'_> {
    Sim {
        tools: b.tools(),
        pair: &b.setup.pair,
        temp: b.setup.temp,
    }
}

fn sample_outcome() -> Outcome {
    let mut phases = vec![Flow::default(); 8];
    phases[0] = Flow {
        delivered: 2e-16,
        returned: 1.9e-16,
    };
    Outcome {
        ops: 2,
        phases,
        data: Flow::default(),
        supply: Flow {
            delivered: 1e-17,
            returned: 0.0,
        },
        clamps: Flow::default(),
        swing_error: 0.002,
        worst: "q0h".into(),
        track: Some((0.005, "q0h".into())),
        devices: None,
        loads: 0.0,
        transistors: 12,
        points: 100,
    }
}

fn sample_gen_run(fins_t: u32, fins_c: u32) -> GenRun {
    GenRun {
        circulated: 5e-12,
        load_net: 0.0,
        supply: 4e-13,
        gate_ideal: 1e-14,
        tanks: 0.0,
        hold_dev: 0.005,
        input_rms: 0.002,
        residual: 0.005,
        ramp: 0.8e-9,
        i_zero: 0.8e-9,
        r_loss: 2e-13,
        switch_loss: 1e-13,
        pulses: vec![
            (fins_c, false, 2.0),
            (fins_c, true, 2.0),
            (fins_c, false, 2.0),
            (fins_c, true, 2.0),
            (fins_t, false, 2.0),
            (fins_t, true, 2.0),
        ],
    }
}

fn sample_tank_run(tf: u32, tc: u32) -> TankRun {
    TankRun {
        supply: 2e-14,
        r_loss: 5e-15,
        i_zero: 4.5e-11,
        edge: 5e-11,
        mid: 2.5e-11,
        pulses: vec![(tf, false, 4.0), (tc, true, 4.0)],
    }
}

#[test]
fn breakeven_probe_and_followup_replay_hardened_cache_and_miss_on_moved_model() {
    let root = fresh_dir("live-be");
    let (t_a, t_b, t_pm, t_os) = (
        root.join("a"),
        root.join("b"),
        root.join("pm"),
        root.join("os"),
    );
    write_tools_dir(&t_a, PM_BASE, b"osdi-v1");
    write_tools_dir(&t_b, PM_BASE, b"osdi-v1");
    write_tools_dir(
        &t_pm,
        &PM_BASE.replace("toxg=1.80e-9", "toxg=1.90e-9"),
        b"osdi-v1",
    );
    write_tools_dir(&t_os, PM_BASE, b"osdi-v2");

    let b_a = Bench::load(&t_a, Flavor::Lvt).expect("load bench a");
    let b_b = Bench::load(&t_b, Flavor::Lvt).expect("load bench b");
    let b_pm = Bench::load(&t_pm, Flavor::Lvt).expect("load bench pm");
    let s_a = sim_of(&b_a);

    let (vdd, ramp, q, fins, clamps) = (VDDS[0], RAMPS[0], QS[0], TRANSFER_FINS[1], CLAMPS[0]);
    let t = Timing::new(vdd, ramp);
    let chain = Chain {
        e_pulse: 1e-14,
        p_leak: 1e-10,
        edge: 40e-12,
    };
    let edge = chain.pwl_edge();
    let mut sizes: Vec<u32> = TRANSFER_FINS
        .iter()
        .chain(&CLAMPS)
        .copied()
        .chain(TANK_SIZES.iter().flat_map(|&(a, b)| [a, b]))
        .collect();
    sizes.sort();
    sizes.dedup();

    let mut cache = Cache::open(None).expect("memory cache");
    let mut chains = Vec::new();
    for &sz in &sizes {
        for pmos in [false, true] {
            let legacy = format!("be chain {vdd} {sz} {pmos}");
            cache.numbers(&legacy, || Ok(vec![9.0, 9.0, 9.0])).unwrap();
            let k = sk::chain_key(&legacy, &s_a, vdd, sz, pmos).unwrap();
            cache
                .numbers(&k, || Ok(vec![chain.e_pulse, chain.p_leak, chain.edge]))
                .unwrap();
            chains.push((vdd, sz, pmos, chain));
        }
    }
    let lk_leg = format!("be cmos leak {vdd}");
    cache.numbers(&lk_leg, || Ok(vec![9.0])).unwrap();
    let lk = sk::inverter_leak_key(&lk_leg, b_a.tools(), s_a.pair, s_a.temp, vdd).unwrap();
    cache.numbers(&lk, || Ok(vec![1e-11])).unwrap();

    let cell_leg = format!("be cell {vdd} {ramp:e}");
    let cell_out = sample_outcome();
    let setup = b_a.setup.with_fanout(Fanout::Buffer);
    let deck = s2lal_bench::deck(&setup, Cell::Buffer, &t, false, false);
    let cell_k = sk::cell_deck_key(&cell_leg, b_a.tools(), &setup, &t, &deck).unwrap();
    cache.outcome(&cell_k, || Ok(cell_out.clone())).unwrap();

    let cm_leg = format!("be cmos {vdd} {ramp:e}");
    let cm_val = Cmos {
        per_cycle: 8e-16,
        supply: 7e-16,
        swing_error: 0.001,
    };
    let cm_k = sk::cmos_key(&cm_leg, &b_a, vdd, ramp, 2).unwrap();
    cache.cmos(&cm_k, || Ok(cm_val)).unwrap();

    let ind = Inductor {
        c_nom: LOAD,
        q,
        fins_t: fins,
        fins_c: clamps,
        t_on: ramp,
    };
    let cal_leg = format!("be cal {vdd} {ramp:e} {q} {fins} {clamps} {edge:e}");
    let cal_k = sk::calibrate_key(&cal_leg, &s_a, &t, ind, LOAD, edge).unwrap();
    let gen_run = sample_gen_run(fins, clamps);
    let cal_ton = 0.85 * ramp;
    cache
        .numbers(&cal_k, || Ok([vec![cal_ton], gen_run.numbers()].concat()))
        .unwrap();

    let cg_leg = format!("be cgate {vdd} {fins}");
    let cg_k = sk::cgate_key(&cg_leg, &s_a, vdd, fins).unwrap();
    let c_gate = 5e-13;
    cache.numbers(&cg_k, || Ok(vec![c_gate])).unwrap();

    for half in TANK_HALVES {
        let mut best_tf = TANK_SIZES[0];
        let mut best_ton = half;
        for (idx, (tf, tc)) in TANK_SIZES.into_iter().enumerate() {
            let tank = GateTank {
                cell: Inductor {
                    c_nom: c_gate,
                    q: TANK_Q,
                    fins_t: tf,
                    fins_c: tc,
                    t_on: half,
                },
                half,
            };
            let tk_leg = format!("be tank {vdd} {ramp:e} {fins} {tf} {tc} {half:e} {edge:e}");
            let tk_k = sk::tank_cal_key(&tk_leg, &s_a, &t, tank, fins, edge).unwrap();
            let mut tr = sample_tank_run(tf, tc);
            tr.supply = (1.0 + idx as f64) * 1e-14;
            let ton = 0.9 * half;
            cache
                .numbers(&tk_k, || Ok([vec![ton], tr.numbers()].concat()))
                .unwrap();
            if idx == 0 {
                best_tf = (tf, tc);
                best_ton = ton;
            }
        }
        let chosen = GateTank {
            cell: Inductor {
                c_nom: c_gate,
                q: TANK_Q,
                fins_t: best_tf.0,
                fins_c: best_tf.1,
                t_on: best_ton,
            },
            half,
        };
        let res_leg = format!(
            "be res {vdd} {ramp:e} {q} {fins} {clamps} {} {} {half:e} {best_ton:e} {edge:e}",
            best_tf.0, best_tf.1
        );
        let res_k = sk::in_situ_cal_key(&res_leg, &s_a, &t, (ind, &chosen), (LOAD, edge)).unwrap();
        let main = gen_run.numbers();
        let tr = sample_tank_run(best_tf.0, best_tf.1);
        cache
            .numbers(&res_k, || {
                Ok([
                    vec![cal_ton, best_ton, main.len() as f64],
                    main.clone(),
                    tr.numbers(),
                ]
                .concat())
            })
            .unwrap();
    }

    let quiet = |_: &str| {};
    cache.freeze();
    let (site, point) = bs::probe(&t_b, &mut cache, (vdd, ramp, q, fins, clamps), true, quiet)
        .expect("frozen probe replays across relocated tools dir");
    assert!((point.t_on - cal_ton).abs() < 1e-18);
    assert_eq!(point.tanks.len(), TANK_HALVES.len());
    assert!(bs::probe(&t_pm, &mut cache, (vdd, ramp, q, fins, clamps), true, quiet).is_err());
    assert!(bs::probe(&t_os, &mut cache, (vdd, ramp, q, fins, clamps), true, quiet).is_err());

    let mut fcache = Cache::open(None).expect("followup cache");
    let best_tk = point.best_tank().expect("best tank");
    let g_ov = Inductor {
        t_on: best_tk.main_t_on,
        ..ind
    };
    let gt_ov = GateTank {
        cell: Inductor {
            c_nom: best_tk.c_gate,
            q: TANK_Q,
            fins_t: best_tk.fins.0,
            fins_c: best_tk.fins.1,
            t_on: best_tk.t_on,
        },
        half: best_tk.half,
    };
    let ov_leg = format!(
        "be overshoot {vdd} {ramp:e} {q} {fins} {clamps} {:e} {:e} {:e} {edge:e}",
        best_tk.half, best_tk.main_t_on, best_tk.t_on
    );
    fcache.numbers(&ov_leg, || Ok(vec![9.9])).unwrap();
    let ov_k = sk::in_situ_key(&ov_leg, &s_a, &t, (&g_ov, &gt_ov), (LOAD, edge)).unwrap();
    fcache.numbers(&ov_k, || Ok(vec![0.042])).unwrap();

    let g_drv = Generator::Inductor(Inductor {
        t_on: point.t_on,
        ..ind
    });
    let drv_leg = format!(
        "be driven {vdd} {ramp:e} {q} {fins} {clamps} {:e} {edge:e}",
        point.t_on
    );
    let drv_k = sk::driven_key(
        &drv_leg,
        &b_a,
        &t,
        &g_drv,
        (LOAD, site.buffers(), edge),
        None,
    )
    .unwrap();
    fcache.outcome(&drv_k, || Ok(cell_out)).unwrap();
    fcache
        .numbers(&format!("gen {drv_k}"), || Ok(gen_run.numbers()))
        .unwrap();
    fcache.freeze();

    let be_res = BeResults {
        sites: vec![site],
        points: vec![point],
        chains,
        edges: vec![(vdd, edge)],
        driven: None,
        overshoots: Vec::new(),
    };
    let ovs = bf::overshoots(&mut fcache, &b_b, &be_res, &quiet).expect("overshoots hit");
    assert_eq!(ovs.len(), 1);
    assert!((ovs[0].volts - 0.042).abs() < 1e-12);
    assert!(bf::overshoots(&mut fcache, &b_pm, &be_res, &quiet).is_err());

    let drv = bf::driven(&mut fcache, &b_b, &be_res, &quiet)
        .expect("driven hit")
        .expect("some driven");
    assert_eq!(drv.run, gen_run);
    assert!(bf::driven(&mut fcache, &b_pm, &be_res, &quiet).is_err());

    let _ = std::fs::remove_dir_all(&root);
}
