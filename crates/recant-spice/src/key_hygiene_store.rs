use super::*;
use crate::bank_cosim_wire;
use crate::bank_trap_cap::{self, CONTACT_OHM_FIN};
use crate::bank_trap_feol as feol;
use crate::clockgen::{Generator, Inductor};
use crate::clockgen_run::Sim;
use crate::clockgen_sweep::LOAD;
use crate::lal2_chain_run;
use crate::lal2_sweep;
use crate::lal2_wire::{Mapping, Quantile, StageLoad};
use crate::s2lal_cache::Cache;
use crate::s2lal_sweep::{self, Bench};
use crate::wire::Wire;

const F: Flavor = Flavor::Sram;
const C: Cond = Cond::TYPICAL;
const CH: Chain = Chain {
    depth: 2,
    fanout: 2,
};

fn bench(dir: &Path, f: Flavor) -> Bench {
    let tools = bck::sample_tools(dir, "tools", &bck::sample_card(1.80), b"osdi-A");
    bck::sample_bench(dir, "cell", f, (C.corner, C.temp), (0.001, -0.002), &tools)
}

fn job(b: &Bench, t: Timing) -> Job<'_> {
    Job {
        bench: b,
        cell: Cell::Buffer,
        flavor: b.tg.flavor,
        cond: C,
        timing: t,
        wire: None,
    }
}

fn bank_keys(b: &Bench, t: &Timing, step: f64) -> Vec<String> {
    let f = b.tg.flavor;
    let jobs = [(t.ramp, None), (t.ramp, Some(Error::None))];
    let mut keys = bm::bench_keys_on_at(b, (f, t.vdd), &jobs, |_| step).unwrap();
    keys.push(bsp::split_key(b, f, t, step).unwrap());
    keys.push(bsp::mixed_key(b, f, (t, t), step).unwrap());
    keys.push(vfr::job_key_at(&job(b, *t), step).unwrap());
    keys
}

#[test]
fn adjacent_steps_and_flat_times_never_replay_the_default_row() {
    let dir = ScratchDir::new("adjacent");
    let b = bench(dir.path(), F);
    let t = Timing::new(0.60, RAMPS[1]);
    let step = sb::tmax(&t);
    let base = bank_keys(&b, &t, step);
    assert_eq!(base, bank_keys(&b, &t, step));
    assert_eq!(
        base[0],
        bm::bench_keys_on(&b, (F, t.vdd), &[(t.ramp, None)]).unwrap()[0]
    );
    assert_eq!(base[4], job(&b, t).key().unwrap());
    let mut all = base.clone();
    for moved in [step.next_up(), step.next_down(), step / 2.0] {
        let other = bank_keys(&b, &t, moved);
        for (a, b) in base.iter().zip(&other) {
            assert_ne!(a, b);
            assert!(b.contains(&format!(" tmax {moved:e}")));
        }
        all.extend(other);
    }
    assert_all_unique("margin, split, mixed and vf steps", &all);
    assert_eq!(sb::STORED_FLAT_FRACTION, 0.25);
    assert_eq!(sb::flat_suffix(&t), "");
    let mut flat_keys = Vec::new();
    for flat in [t.flat, t.flat.next_up(), t.flat.next_down()] {
        let w = Timing { flat, ..t };
        flat_keys.push(job(&b, w).key().unwrap());
        flat_keys.push(bsp::split_key(&b, F, &w, step).unwrap());
        flat_keys.push(clampgen_bench::real_c_key(&b, F, &w, (Step::trap(400), 0)).unwrap());
    }
    assert_all_unique("flat times", &flat_keys);
}

#[test]
fn bank_and_vf_key_grid_separates_bench_card_binary_flavor_and_step() {
    let dir = ScratchDir::new("bank-vf");
    let t = Timing::new(0.60, RAMPS[0]);
    let mut all = Vec::new();
    for f in Flavor::ALL {
        let mut b = bench(dir.path(), f);
        for card in [1.80, 1.81] {
            std::fs::write(&b.tools().models, bck::sample_card(card)).unwrap();
            for osdi in [b"osdi-A", b"osdi-B"] {
                std::fs::write(&b.tools().osdi, osdi).unwrap();
                for shift in [0.001, 0.002] {
                    b.tg.shift.0 = shift;
                    for step in [sb::tmax(&t), sb::tmax(&t) / 2.0] {
                        all.extend(bank_keys(&b, &t, step));
                    }
                    for step in [Step::trap(400), Step::trap(800), Step::gear(400)] {
                        for after in [0, 1] {
                            let k = clampgen_bench::real_c_key(&b, f, &t, (step, after)).unwrap();
                            assert!(k.ends_with(&bck::bench_suffix(&b)));
                            all.push(k);
                        }
                    }
                    all.push(vf::vt_key(&b, f, C).unwrap());
                    all.push(vf::tg_key(&b, f, C, t.vdd).unwrap());
                    let chain = vf::chain_key(&b, f, C, CH, &t).unwrap();
                    assert!(chain.contains(&format!(" tmax {:e} ", sb::tmax(&t))));
                    all.push(chain);
                    all.push(ring_run::job_key(&b, f, &(C, t, 8, 2, false)).unwrap());
                }
            }
        }
    }
    assert_eq!(all.len(), 640);
    assert_all_unique("bank and vf", &all);
}

#[test]
fn wired_job_replays_only_with_its_checked_key() {
    let dir = ScratchDir::new("wire");
    let b = bench(dir.path(), F);
    let mut moved = bench(dir.path(), F);
    moved.tg.shift.0 += 0.01;
    let t = Timing::new(0.60, RAMPS[1]);
    let load = StageLoad {
        out: Wire { r: 8.0, c: 1e-15 },
        rail: Wire { r: 2.0, c: 2e-15 },
        cell_c: 1e-16,
        q: Quantile::P90,
        mapping: Mapping::of(Cell::Buffer).unwrap(),
    };
    let wired = |b| Job {
        wire: Some(("w=p90", &load)),
        ..job(b, t)
    };
    let j = wired(&b);
    let key = j.key().unwrap();
    assert_eq!(key, vfr::job_key_at(&j, sb::tmax(&t)).unwrap());
    assert_ne!(key, job(&b, t).key().unwrap());
    let mut cache = Cache::default();
    cache.put_error(&key, "recorded").unwrap();
    cache.freeze();
    assert_eq!(
        vfr::run_jobs(&mut cache, &[j], &|_| ()).unwrap()[0]
            .error
            .as_deref(),
        Some("recorded")
    );
    assert!(
        vfr::run_jobs_at(&mut cache, &[j], |_| sb::tmax(&t).next_up(), &|_| ())
            .unwrap()
            .is_empty()
    );
    assert!(
        vfr::run_jobs(&mut cache, &[wired(&moved)], &|_| ())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn sweep_plans_and_clock_generators_follow_model_bytes_across_paths() {
    let dir = ScratchDir::new("sweep-model");
    let t = Timing::new(0.7, 1e-9);
    let keys = |b: &Bench| {
        let sim = Sim {
            tools: b.tools(),
            pair: &b.setup.pair,
            temp: b.setup.temp,
        };
        let ind = Inductor {
            c_nom: LOAD,
            q: 20.0,
            fins_t: 1000,
            fins_c: 300,
            t_on: t.ramp,
        };
        let g = Generator::Inductor(ind);
        let edge = 50e-12;
        let mut out = vec![
            sck::chain_key("chain", &sim, t.vdd, 300, false).unwrap(),
            sck::chain_key("chain", &sim, t.vdd, 300, true).unwrap(),
            sck::calibrate_key("cal", &sim, &t, ind, LOAD, edge).unwrap(),
            sck::standalone_key("start", &sim, &t, &g, LOAD, edge).unwrap(),
            sck::driven_key("driven", b, &t, &g, (LOAD, 8.0, edge), None).unwrap(),
        ];
        for wave in [t, t.with_shape(Shape::FlatTopSine)] {
            for cell in [Cell::Buffer, Cell::And] {
                out.push(lal2_sweep::key(b, cell, &wave).unwrap().0);
                for (meter, null) in [(false, false), (true, false), (false, true)] {
                    let (key, setup, deck) =
                        s2lal_sweep::key(b, cell, Fanout::Buffer, &wave, meter, null).unwrap();
                    let (base, _) = key.split_once(" deck ").unwrap();
                    assert_eq!(
                        key,
                        sck::cell_deck_key(base, b.tools(), &setup, &wave, &deck).unwrap()
                    );
                    out.push(key);
                }
            }
        }
        out
    };
    let mut all = Vec::new();
    for f in s2lal_sweep::FLAVORS {
        let b = bench(dir.path(), f).of_family(Family::S2lal);
        let other = bench(&dir.path().join("other"), f).of_family(Family::S2lal);
        assert_eq!(keys(&b), keys(&other));
        for card in [1.80, 1.81] {
            std::fs::write(&b.tools().models, bck::sample_card(card)).unwrap();
            for osdi in [b"osdi-A", b"osdi-B"] {
                std::fs::write(&b.tools().osdi, osdi).unwrap();
                all.extend(keys(&b));
            }
        }
        std::fs::remove_file(&b.tools().osdi).unwrap();
        assert!(s2lal_sweep::key(&b, Cell::Buffer, Fanout::Buffer, &t, false, false).is_err());
        assert!(lal2_sweep::key(&b, Cell::Buffer, &t).is_err());
    }
    assert_eq!(all.len(), 168);
    assert_all_unique("sweep plans", &all);
}

#[test]
fn chain_keys_keep_exact_ramps_flats_and_shapes_beyond_deck_precision() {
    let dir = ScratchDir::new("chain-clocks");
    let b = bench(dir.path(), F);
    let chain = crate::lal2_prefix::chain(&[[false; 7]; 5]);
    let plan = |t| {
        let j = lal2_chain_jobs::Job {
            key: "same".into(),
            chain: &chain,
            cond: C,
            t,
            wiring: None,
        };
        lal2_chain_jobs::plan_job(&b, F, &j).unwrap()
    };
    let t = Timing::new(0.6, 1.0e-8);
    let mut keys = vec![plan(t).0];
    for flat in [2.5e-9_f64.next_up(), 2.5000001e-9] {
        keys.push(plan(Timing { flat, ..t }).0);
    }
    let a = Timing::new(t.vdd, t.ramp.next_up());
    let b = Timing::new(t.vdd, a.ramp.next_up());
    assert_eq!(lal2_chain_run::tmax(&a), lal2_chain_run::tmax(&b));
    let (ka, da) = plan(a);
    let (moved, other) = plan(Timing {
        flat: a.flat.next_up(),
        ..a
    });
    assert!(da == other);
    keys.extend([ka, moved, plan(b).0]);
    let sine = |ramp| {
        plan(Timing {
            ramp,
            shape: Shape::FlatTopSine,
            ..t
        })
    };
    let (ka, da) = sine(a.ramp);
    let (kb, db) = sine(b.ramp);
    assert!(da == db);
    keys.extend([ka, kb]);
    let bank = Bank::ideal(1);
    let (k1, d1) = plan(t.with_shape(Shape::Harmonic(bank)));
    let (k2, d2) = plan(t.with_shape(Shape::Harmonic(bank.with_phase(3, 0.1))));
    assert!(d1 == d2);
    keys.extend([k1, k2, plan(t.with_shape(Shape::FlatTopSine)).0]);
    assert_all_unique("chain clocks", &keys);
    let labels: Vec<_> = keys
        .iter()
        .map(|k| k.split_once(" tmax ").unwrap().0.to_owned())
        .collect();
    assert_all_unique("chain timing labels", &labels);
}

#[test]
fn direct_cell_keys_keep_default_bytes_and_distinguish_adjacent_flats() {
    let dir = ScratchDir::new("cell-flat");
    let b = bench(dir.path(), F);
    let t = Timing::new(0.6, 1.0e-8);
    let d = sb::deck(&b.setup, Cell::Buffer, &t, false, false);
    let spec = format!(
        ".temp {} vdd {} cycles {} tmax {:e} ideal={}\n{}",
        b.setup.temp,
        t.vdd,
        d.cycles,
        sb::tmax(&t),
        d.ideal_clocks,
        d.text
    );
    let model = bck::model_text(b.tools()).unwrap();
    let old = lal2_chain_jobs::run_key("same", &spec, &model);
    let key =
        |timing: &Timing| sck::cell_deck_key("same", b.tools(), &b.setup, timing, &d).unwrap();
    assert_eq!(key(&t), old);
    let mut keys = vec![old];
    for flat in [2.5e-9_f64.next_up(), 2.5000001e-9] {
        keys.push(key(&Timing { flat, ..t }));
    }
    assert_all_unique("cell flat times", &keys);
}

#[test]
fn direct_cell_keys_reject_invalid_clock_and_temperature() {
    let dir = ScratchDir::new("cell-invalid");
    let b = bench(dir.path(), F);
    let t = Timing::new(0.6, 1.0e-8);
    let d = sb::deck(&b.setup, Cell::Buffer, &t, false, false);
    let key = |s: &sb::Setup, timing: &Timing| sck::cell_deck_key("same", b.tools(), s, timing, &d);
    for vdd in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(key(&b.setup, &Timing { vdd, ..t }).is_err());
    }
    for flat in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(key(&b.setup, &Timing { flat, ..t }).is_err());
    }
    let mut setup = b.setup.clone();
    setup.temp = f64::NAN;
    assert!(key(&setup, &t).is_err());
}

#[test]
fn chain_and_ring_keys_bind_the_deck_model_temperature_and_actual_step() {
    let dir = ScratchDir::new("chains");
    let b = bench(dir.path(), F);
    let t = Timing::new(0.6, RAMPS[0]);
    let chain = crate::lal2_prefix::chain(&[[false; 7]; 4]);
    let j = lal2_chain_jobs::Job {
        key: "same".into(),
        chain: &chain,
        cond: C,
        t,
        wiring: None,
    };
    assert!(lal2_chain_jobs::plan_job(&b, Flavor::Rvt, &j).is_err());
    let mut keys = Vec::new();
    for card in [1.80, 1.81] {
        std::fs::write(&b.tools().models, bck::sample_card(card)).unwrap();
        for osdi in [b"osdi-A", b"osdi-B"] {
            std::fs::write(&b.tools().osdi, osdi).unwrap();
            for temp in [25.0, 125.0] {
                let c = Cond { temp, ..C };
                let run = lal2_chain_jobs::Job {
                    cond: c,
                    ..j.clone()
                };
                let (key, body) = lal2_chain_jobs::plan_job(&b, F, &run).unwrap();
                assert_eq!(key, lal2_chain_jobs::plan_job(&b, F, &run).unwrap().0);
                let step = lal2_chain_run::tmax(&t);
                assert!(key.contains(&format!(" tmax {step:e} ")));
                assert!(key.contains(&format!(
                    " deck {:016x} ",
                    lal2_chain_jobs::fingerprint(&body)
                )));
                keys.push(key);
                let ring = ring_run::job_key(&b, F, &(c, t, 8, 2, false)).unwrap();
                assert!(ring.contains(&format!(" tmax {:e} ", ring_run::tmax(&t))));
                keys.push(ring);
            }
        }
    }
    for step in [sb::tmax(&t), sb::tmax(&t).next_up()] {
        keys.push(lal2_chain_jobs::transient_key("same", "body", "model", step).unwrap());
    }
    assert_all_unique("chain plans", &keys);
}

#[test]
fn feol_and_switch_file_names_follow_the_card_and_binary() {
    let dir = ScratchDir::new("feol");
    let b = bench(dir.path(), F);
    let tl = b.tools();
    let rc = CONTACT_OHM_FIN;
    let (n, p) = (&b.setup.pair.nmos, &b.setup.pair.pmos);
    let mut all = Vec::new();
    for card in [1.80, 1.81] {
        std::fs::write(&tl.models, bck::sample_card(card)).unwrap();
        for osdi in [b"osdi-A", b"osdi-B"] {
            std::fs::write(&tl.osdi, osdi).unwrap();
            for vdd in [0.6, 0.7] {
                let deck = feol::pmos_switch_deck(tl, p, rc, vdd, C.temp);
                let spec = feol::feol_spec(tl, &deck).unwrap();
                assert_eq!(spec, feol::feol_spec(tl, &deck).unwrap());
                assert!(!spec.contains(dir.path().to_str().unwrap()));
                let pkey = bank_cosim_wire::key("cap-psw", &p.model, &spec);
                let nspec = bank_trap_cap::switch_key(tl, n, rc, vdd, C.temp).unwrap();
                let nkey = bank_cosim_wire::key("cap-sw", &n.model, &nspec);
                for key in [&nkey, &pkey] {
                    let path = dir.path().join(format!("{key}.txt"));
                    assert!(!path.exists());
                    std::fs::write(path, "50 1e-17 1e-17 0\n").unwrap();
                }
                let store = Some(dir.path());
                assert_eq!(
                    feol::measure_pmos_switch(tl, p, rc, vdd, C.temp, store)
                        .unwrap()
                        .r_on_fin,
                    50.0
                );
                assert_eq!(
                    bank_trap_cap::measure_switch(tl, n, rc, vdd, C.temp, store)
                        .unwrap()
                        .r_on_fin,
                    50.0
                );
                all.extend([nkey, pkey]);
            }
        }
    }
    assert_all_unique("switch stores", &all);
    std::fs::remove_file(&tl.osdi).unwrap();
    assert!(feol::measure_pmos_switch(tl, p, rc, 0.7, C.temp, Some(dir.path())).is_err());
    assert!(bank_trap_cap::measure_switch(tl, n, rc, 0.7, C.temp, Some(dir.path())).is_err());
}

fn shift_inputs(root: &Path) {
    for sub in ["asap7-lib", "src/asap7-models", "src/va"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    std::fs::write(
        root.join("src/va/bsimcmg_parameters.include"),
        "`MPRco(toxg, 1.8e-9, \"tox\")\n",
    )
    .unwrap();
}

#[test]
fn fit_keys_follow_replaced_card_and_osdi_bytes_at_the_same_path() {
    let dir = ScratchDir::new("shift");
    let root = dir.path();
    shift_inputs(root);
    let bin = root.join("src/va/bsimcmg.osdi");
    let mut keys = Vec::new();
    for f in Flavor::ALL {
        std::fs::write(root.join(format!("asap7-lib/pex_{}.sp", f.suffix())), "pex").unwrap();
        for c in crate::tgate_sweep::CORNERS {
            std::fs::write(crate::asap7::liberty_path(root, f, c), "cell").unwrap();
            let path = root.join(format!("src/asap7-models/7nm_{c}_160803.pm"));
            for card in [1.80, 1.81] {
                std::fs::write(&path, bck::sample_card(card)).unwrap();
                for osdi in [b"osdi-A", b"osdi-B"] {
                    std::fs::write(&bin, osdi).unwrap();
                    let key = vf::shift_key(root, f, c).unwrap();
                    assert_eq!(key, vf::shift_key(root, f, c).unwrap());
                    keys.push(key);
                }
            }
        }
    }
    assert_eq!(keys.len(), 48);
    assert_all_unique("shift fit", &keys);
    std::fs::remove_file(bin).unwrap();
    assert!(vf::shift_key(root, F, C.corner).is_err());
}

#[path = "key_hygiene_validation.rs"]
mod validation;
