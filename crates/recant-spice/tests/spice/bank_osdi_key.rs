//! A rebuilt BSIM-CMG binary (`bsimcmg.osdi`) or a refit card changes every
//! bank and cell store key kind, and the slow-loop, switch, and FEOL MOS/decap
//! run call sites enforce those keys end to end (issues #494, #502, #586).
//! The binaries, cards, and caches here are stand-ins: no ngspice, no tools.

use recant_spice::asap7::Flavor;
use recant_spice::bank::{C_REF, Cx, Design, Load, ORDER, PICKS, QModel};
use recant_spice::bank_card_key::{sample_bench, sample_card, sample_tools};
use recant_spice::bank_cosim::{Split, timing};
use recant_spice::bank_cosim_deck::{self as cdeck, Rail};
use recant_spice::bank_cosim_jobs::cond_deck;
use recant_spice::bank_cosim_wire as wire;
use recant_spice::bank_even::with_traps;
use recant_spice::bank_even_taps::taps_key;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_relock::Law;
use recant_spice::bank_settle::Schedule;
use recant_spice::bank_slow::{SLOW, STROBES, Slow};
use recant_spice::bank_slow_run::{self as sr, CASES, Plant};
use recant_spice::bank_slow_segment::{self as sg, SEGMENT};
use recant_spice::bank_split as bsp;
use recant_spice::bank_trap_cap::{self as tc, CONTACT_OHM_FIN, DEFAULT_BANK, switch_key};
use recant_spice::bank_trap_cap_run::{corner_card, segment_key};
use recant_spice::bank_trap_corners::portable_spec;
use recant_spice::bank_trap_feol::{
    self as feol, BranchSpec, DECAP_CELL, GATE_OHM_FIN, MosCapSpec, decap_pex_deck, feol_spec,
    mos_cap_deck, pmos_switch_deck, vdd_branch_deck,
};
use recant_spice::bank_trap_run as tr;
use recant_spice::clocks::{Shape, Timing};
use recant_spice::deck::Tools;
use recant_spice::devices::Device;
use recant_spice::harmonic::Bank;
use recant_spice::lal2_prefix as px;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_bench as sb;
use recant_spice::vdd_flavor::Cond;
use std::path::Path;

const PEX_FIXTURE: &str = ".subckt DECAPx10_ASAP7_75t_SRAM VSS VDD\nCdec VDD VSS 1e-15\n.ends\n";

fn sample_design() -> Design {
    let loads = (
        Load {
            c: C_REF,
            tau: 1e-11,
        },
        Load { c: 0.0, tau: 1e-11 },
    );
    with_traps(&Design::new(PICKS[0], loads, QModel::Equal), 1e-13)
}

fn plant_of<'a>(tl: &'a Tools, temp: f64, d: &'a Design, t: &'a Timing) -> Plant<'a> {
    Plant {
        tools: tl,
        temp,
        design: d,
        timing: t,
        ph: 3,
        tau: 1e-11,
    }
}

/// Every key kind of the bank and cell stores at `cond` with `tools`: 18 keys.
fn keys(dir: &Path, tag: &str, tools: &Tools, cond: Cond) -> Vec<String> {
    let d = sample_design();
    let t = timing(&px::PICKS[0]);
    let p = plant_of(tools, cond.temp, &d, &t);
    let n = Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let pm = Device {
        model: "pmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let split = tr::reduced(&Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: C_REF,
            tau: 1e-11,
        },
    });
    let src = [[Cx::new(1e-5, 0.0), Cx::default(), Cx::default()]];
    let r = tr::Trapped {
        tools,
        temp: cond.temp,
        design: &d,
        timing: &t,
        ph: 5,
        split: &split,
        source: &src,
        trim: None,
    };
    let card = corner_card(tools, cond).unwrap();
    let jobs = [(RAMPS[1], None), (RAMPS[1], Some(Error::None))];
    let mspec = MosCapSpec {
        dev: &n,
        is_pmos: false,
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd: 0.70,
        v_dc: 0.0,
        temp: cond.temp,
    };
    let bspec = BranchSpec {
        nmos: &n,
        pmos: &pm,
        bank: &DEFAULT_BANK,
        code: 40,
        pmos_nfin_lsb: 80,
        mos_share: 0.5,
        c_pmos_fin: 2e-16,
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd: 0.70,
        temp: cond.temp,
        mos_array: false,
        dc_bleed_tp: false,
    };
    let sram_b = sample_bench(
        dir,
        tag,
        Flavor::Sram,
        (cond.corner, cond.temp),
        (0.0003, -0.0081),
        tools,
    );
    let lvt_b = sample_bench(
        dir,
        &format!("{tag}-lvt"),
        FLAVOR,
        (cond.corner, cond.temp),
        (-0.0156, 0.0080),
        tools,
    );
    let tr_w = Timing::new(0.60, RAMPS[1]);
    let hm_w = tr_w.with_shape(Shape::Harmonic(Bank::ideal(9)));
    let mut v = vec![
        segment_key("deck\n", card.as_deref(), 286.0, cond.temp),
        cond_deck(tools, cond, "deck").unwrap(),
        tr::card_key_with("deck\n", &tr::stored_card(&r).unwrap(), 0.0, cond.temp),
        tr::card_key("deck\n", tools, 0.0, cond.temp).unwrap(),
        taps_key(tools, cond, "random", "deck\n").unwrap(),
        sg::card_stored(
            &p,
            &CASES[2],
            "deck\n",
            &sg::stored_card(&p).unwrap(),
            Path::new("store"),
        )
        .display()
        .to_string(),
        switch_key(tools, &n, CONTACT_OHM_FIN, 0.70, cond.temp).unwrap(),
        portable_spec(tools, "deck\n").unwrap(),
        feol_spec(tools, &mos_cap_deck(tools, mspec)).unwrap(),
        feol_spec(
            tools,
            &decap_pex_deck(tools, PEX_FIXTURE, 0.70, 0.0, cond.temp).unwrap(),
        )
        .unwrap(),
        feol_spec(
            tools,
            &pmos_switch_deck(tools, &pm, CONTACT_OHM_FIN, 0.70, cond.temp),
        )
        .unwrap(),
        feol_spec(tools, &vdd_branch_deck(tools, bspec)).unwrap(),
        bsp::split_key(&sram_b, Flavor::Sram, &hm_w, sb::tmax(&hm_w)).unwrap(),
        bsp::mixed_key(&sram_b, Flavor::Sram, (&tr_w, &hm_w), sb::tmax(&hm_w)).unwrap(),
    ];
    v.push(
        recant_spice::bank_clampgen_bench::real_c_key(
            &sram_b,
            Flavor::Sram,
            &hm_w,
            (recant_spice::bank_step::Step::trap(3200), 1),
        )
        .unwrap(),
    );
    v.push(
        recant_spice::vdd_flavor_runs::job_key_at(
            &recant_spice::vdd_flavor_runs::Job {
                bench: &sram_b,
                cell: recant_spice::s2lal::Cell::Buffer,
                flavor: Flavor::Sram,
                cond,
                timing: hm_w,
                wire: None,
            },
            sb::tmax(&hm_w),
        )
        .unwrap(),
    );
    v.extend(bm::bench_keys_on(&lvt_b, (FLAVOR, VDD), &jobs).unwrap());
    v.extend(bm::bench_keys_on_at(&sram_b, (Flavor::Sram, 0.60), &jobs, sb::tmax).unwrap());
    v
}

#[test]
fn a_rebuilt_binary_and_refit_card_change_every_key_kind_at_typical_and_at_a_corner() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("osdi-key");
    let (card_a, card_b) = (sample_card(1.80), sample_card(1.81));
    let a = sample_tools(&dir, "a", &card_a, b"bsimcmg build 1");
    let b_bin = sample_tools(&dir, "b", &card_a, b"bsimcmg build 2");
    let b_card = sample_tools(&dir, "bc", &card_b, b"bsimcmg build 1");
    for cond in [
        Cond::TYPICAL,
        Cond {
            corner: "SS",
            temp: 125.0,
        },
    ] {
        let ka = keys(&dir, "ka", &a, cond);
        let kb = keys(&dir, "kb", &b_bin, cond);
        let kc = keys(&dir, "kc", &b_card, cond);
        assert_eq!(ka.len(), 20);
        for (i, ((x, y), z)) in ka.iter().zip(&kb).zip(&kc).enumerate() {
            assert_ne!(x, y, "key kind {i} at {cond:?} ignores the binary");
            assert_ne!(x, z, "key kind {i} at {cond:?} ignores the card");
        }
        let same_other_dir = sample_tools(&dir.join("other"), "c", &card_a, b"bsimcmg build 1");
        assert_eq!(ka, keys(&dir.join("other"), "ko", &same_other_dir, cond));
    }
}

#[test]
fn slow_loop_switch_and_feol_call_sites_replay_matching_keys_and_refuse_moved_card_or_osdi() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("call-sites-bank");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("asap7-lib")).unwrap();
    std::fs::write(dir.join("asap7-lib/pex_SRAM.sp"), PEX_FIXTURE).unwrap();

    let card_a = sample_card(1.80);
    let mut tl_a = sample_tools(&dir, "a", &card_a, b"osdi v1");
    let mut tl_same = sample_tools(&dir.join("moved"), "a2", &card_a, b"osdi v1");
    let mut tl_osdi = sample_tools(&dir, "bo", &card_a, b"osdi v2");
    let mut tl_card = sample_tools(&dir, "bc", &sample_card(1.81), b"osdi v1");
    for t in [&mut tl_a, &mut tl_same, &mut tl_osdi, &mut tl_card] {
        t.ngspice = "/nonexistent-ngspice".into();
    }
    let store = dir.join("store");
    std::fs::create_dir_all(&store).unwrap();

    let d = sample_design();
    let t_pick = timing(&px::PICKS[0]);
    let slow16 = Slow { m: SEGMENT, ..SLOW };
    let law = Law {
        scaled: true,
        ff: None,
        turn: true,
        env: false,
    };
    let start = law.start(&d, 1e-11, &CASES[0]);
    let plant_shifted = d.shifted(CASES[0].drift_ppm);
    let sp_load = sr::split(1e-11, CASES[0].offset);
    let rail = Rail {
        ph: 3,
        split: &sp_load,
        drive: cdeck::sines(&plant_shifted, &t_pick, 3, &start),
        even: None,
    };
    let seg_deck = cdeck::deck("Vph3 ph3 0 0\n", &plant_shifted, &t_pick, &[rail]).unwrap();
    let pa = plant_of(&tl_a, 25.0, &d, &t_pick);
    let seg_path = sg::card_stored(
        &pa,
        &CASES[0],
        &seg_deck,
        &sg::stored_card(&pa).unwrap(),
        &store,
    );
    let c_line = format!(
        "c {}\n",
        vec!["0e0"; 1 + 2 * (ORDER + 1) + STROBES].join(" ")
    );
    let s_line = format!("s {}\n", vec!["0e0"; 2 + 2 * d.res.len()].join(" "));
    std::fs::write(&seg_path, c_line.repeat(SEGMENT) + &s_line).unwrap();
    assert_eq!(
        sr::run_held(
            &pa,
            &CASES[0],
            (&slow16, &law, &Schedule::None),
            (SEGMENT, 0),
            &store
        )
        .unwrap()
        .cycles
        .len(),
        SEGMENT
    );
    assert!(
        sr::run_held(
            &plant_of(&tl_same, 25.0, &d, &t_pick),
            &CASES[0],
            (&slow16, &law, &Schedule::None),
            (SEGMENT, 0),
            &store
        )
        .is_ok()
    );
    for bad_p in [
        plant_of(&tl_osdi, 25.0, &d, &t_pick),
        plant_of(&tl_card, 25.0, &d, &t_pick),
        plant_of(&tl_a, 125.0, &d, &t_pick),
    ] {
        assert!(
            sr::run_held(
                &bad_p,
                &CASES[0],
                (&slow16, &law, &Schedule::None),
                (SEGMENT, 0),
                &store
            )
            .is_err()
        );
    }

    let nm = Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let pm = Device {
        model: "pmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let sw_key = wire::key(
        "cap-sw",
        &nm.model,
        &switch_key(&tl_a, &nm, CONTACT_OHM_FIN, 0.70, 25.0).unwrap(),
    );
    std::fs::write(
        store.join(format!("{sw_key}.txt")),
        "5.6e3 3.5e-17 2.2e-17 1e-10\n",
    )
    .unwrap();
    assert_eq!(
        tc::measure_switch(&tl_a, &nm, CONTACT_OHM_FIN, 0.70, 25.0, Some(&store))
            .unwrap()
            .r_on_fin,
        5.6e3
    );
    assert!(tc::measure_switch(&tl_same, &nm, CONTACT_OHM_FIN, 0.70, 25.0, Some(&store)).is_ok());
    for bad in [&tl_osdi, &tl_card] {
        assert!(tc::measure_switch(bad, &nm, CONTACT_OHM_FIN, 0.70, 25.0, Some(&store)).is_err());
    }

    let mspec = MosCapSpec {
        dev: &nm,
        is_pmos: false,
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd: 0.70,
        v_dc: 0.0,
        temp: 25.0,
    };
    let bspec = BranchSpec {
        nmos: &nm,
        pmos: &pm,
        bank: &DEFAULT_BANK,
        code: 40,
        pmos_nfin_lsb: 80,
        mos_share: 0.5,
        c_pmos_fin: 2e-16,
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd: 0.70,
        temp: 25.0,
        mos_array: false,
        dc_bleed_tp: false,
    };
    for (kind, tag, deck, vals) in [
        (
            "mos-cap",
            nm.model.as_str(),
            mos_cap_deck(&tl_a, mspec),
            "2e-16 2e-16 2e-16 1e2 1e2 1e2 1e-12\n",
        ),
        (
            "decap-pex",
            DECAP_CELL,
            decap_pex_deck(&tl_a, PEX_FIXTURE, 0.70, 0.0, 25.0).unwrap(),
            "1e-14 1e-14 1e-14 1e1 1e1 1e1 1e-11\n",
        ),
        (
            "cap-psw",
            pm.model.as_str(),
            pmos_switch_deck(&tl_a, &pm, CONTACT_OHM_FIN, 0.70, 25.0),
            "6e3 3e-17 2e-17 1e-10\n",
        ),
        (
            "vdd-br",
            pm.model.as_str(),
            vdd_branch_deck(&tl_a, bspec),
            "0.0 0.0 0.0 1.2e-10 1.5 1e-11\n",
        ),
    ] {
        let fk = wire::key(kind, tag, &feol_spec(&tl_a, &deck).unwrap());
        std::fs::write(store.join(format!("{fk}.txt")), vals).unwrap();
    }
    let (c0, c1) = (sample_card(1.80), sample_card(1.81));
    let feol_raw = ".include /host/m.lib\npre_osdi /host/b.osdi\nVdd vdd 0 0.7";
    let kept_list = [("c0", recant_spice::lal2_chain_jobs::fingerprint(&c0))];
    assert_eq!(
        feol::feol_spec_with(feol_raw, &c0, &kept_list),
        feol::portable_deck(feol_raw)
    );
    assert_eq!(
        feol::feol_spec_with(feol_raw, &c1, &kept_list),
        format!("{}\n{c1}", feol::portable_deck(feol_raw))
    );
    for ok_tl in [&tl_a, &tl_same] {
        assert!(feol::measure_mos_cap(ok_tl, mspec, Some(&store)).is_ok());
        assert!(feol::measure_decap_pex(ok_tl, &dir, 0.70, 0.0, 25.0, Some(&store)).is_ok());
        assert!(
            feol::measure_pmos_switch(ok_tl, &pm, CONTACT_OHM_FIN, 0.70, 25.0, Some(&store))
                .is_ok()
        );
        assert!(feol::measure_vdd_branch(ok_tl, bspec, Some(&store)).is_ok());
    }
    for bad in [&tl_osdi, &tl_card] {
        assert!(feol::measure_mos_cap(bad, mspec, Some(&store)).is_err());
        assert!(feol::measure_decap_pex(bad, &dir, 0.70, 0.0, 25.0, Some(&store)).is_err());
        assert!(
            feol::measure_pmos_switch(bad, &pm, CONTACT_OHM_FIN, 0.70, 25.0, Some(&store)).is_err()
        );
        assert!(feol::measure_vdd_branch(bad, bspec, Some(&store)).is_err());
    }
}
