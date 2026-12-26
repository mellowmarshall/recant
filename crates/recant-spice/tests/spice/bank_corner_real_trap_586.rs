//! Issue #1489 (Refs #586): Real BSIM-CMG switched-`C_L` trap actuators inside
//! the coupled 8-phase corner loop, multi-seed (`Seeded(1..=3)`) extreme
//! bounding-corner ideal-trap coupled `η` / `#142 G`, and `CORNER_SAFE_BANK`
//! physical parasitics (contact TCR, ASAP7 M2–M7/M8–M9 wiring R, BEOL MOM
//! `±10 %` / `±15 %` spread).

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{finish_audit, store_root_env};
use recant_spice::{
    bank::{C_REF, Cx, Design, Load},
    bank_card_key as bck,
    bank_corner_g::{self as bcg, BOUNDING_CORNERS},
    bank_corner_parasitics::{
        self as bcp, ArrayWiring, CONTACT_TCR_HI, CONTACT_TCR_LO, CONTACT_TCR_NOM, PARASITIC_CASES,
        WiringTier, actuator_rez_deck, mom_trim_coverage,
    },
    bank_corner_real_trap::CapMode,
    bank_cosim::{self as bc, Drive, Pattern, Split},
    bank_cosim_coupled::{
        Banked, cap_trapped_peak, cosim_meta, coupled_deck, coupled_deck_with_cap,
    },
    bank_cosim_deck::CapActDeck,
    bank_cosim_jobs::block_body,
    bank_cosim_run::{COSIM_WAVES, design},
    bank_even::with_traps,
    bank_one_mhz as om,
    bank_trace::Stage,
    bank_trap_cap as tc,
    bank_trap_corners::{self as tco, CORNER_SAFE_BANK},
    clocks::TICKS,
    coupled_steady::sines_periodic,
    devices::{Device, Pair},
    lal2_prefix as px,
};
#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_corner_real_trap_run::{run_multiseed, run_parasitics, run_real_trap_coupled},
    ngspice,
    ngspice_budget::{Ledger, check as check_budget},
};
use std::collections::BTreeSet;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::path::PathBuf;

#[cfg(feature = "opt-in")]
const STORE_VAR: &str = "RECANT_CORNER_REAL_TRAP_STORE";

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env(STORE_VAR)
}

fn sram_pair() -> Pair {
    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    }
}

fn mock_rails(des: &Design, stage: &Stage) -> Vec<Banked> {
    let n = des.bank.harmonics().count();
    (0..TICKS)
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
            even: Some([Cx::new(1.5e-3, -5e-4), Cx::new(4e-4, 1e-4), Cx::default()]),
        })
        .collect()
}

#[cfg(feature = "opt-in")]
fn log_peaks(ledger: &Ledger) {
    let (peaks, _) = check_budget(ledger);
    for p in &peaks {
        eprintln!(
            "  PEAK {}: measured={:.1} MiB est={:.1} MiB ratio={:.3}",
            p.key,
            p.measured as f64 / (1u64 << 20) as f64,
            p.estimate as f64 / (1u64 << 20) as f64,
            p.measured as f64 / p.estimate as f64
        );
    }
}

#[test]
fn bank_corner_real_trap_586_unit_invariants() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("corner-real-trap-unit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let pair = sram_pair();
    let stage = Stage::of_data().unwrap();
    let cchain = px::chain(&Pattern::Random.waves(COSIM_WAVES));
    let tools_for = |c: &str| {
        let card =
            format!("* stand-in 7nm_{c}_160803.pm\n.model nmos_sram nmos level=72 corner={c}\n");
        bck::sample_tools(&dir, c, &card, b"stand-in osdi")
    };
    let sw_tt = bcg::corner_switch_of(bcg::PINNED_SWITCH_MEAS[0][4]).sw;
    let sw_ff = bcg::corner_switch_of(bcg::PINNED_SWITCH_MEAS[1][8]).sw;

    for pick in 0..2 {
        let base = bc::timing(&px::PICKS[pick]);
        let plain_des = design(pick, &stage);
        let trap_des = with_traps(&plain_des, om::CM);
        let cblk = block_body((&cchain, &pair, None), (&base, None), None);
        let r_plain = mock_rails(&plain_des, &stage);
        let r_trap = mock_rails(&trap_des, &stage);
        assert_eq!(
            coupled_deck(&cblk, &plain_des, &base, &r_plain).unwrap(),
            coupled_deck_with_cap(&cblk, &plain_des, &base, &r_plain, None).unwrap()
        );
        assert_eq!(
            coupled_deck(&cblk, &trap_des, &base, &r_trap).unwrap(),
            coupled_deck_with_cap(&cblk, &trap_des, &base, &r_trap, None).unwrap()
        );
        let mut keys = BTreeSet::new();
        let sw = if pick == 0 { &sw_tt } else { &sw_ff };
        for mode in [
            CapMode::Bypass,
            CapMode::Code26,
            CapMode::Code0,
            CapMode::Cbase5xCode0,
        ] {
            let bank = mode.bank();
            let pre = mode.prebias_ppm(&trap_des, sw);
            if mode == CapMode::Code0 {
                assert!(pre > 880.0 && pre < 930.0, "Code0 pull {pre}");
            } else if mode == CapMode::Cbase5xCode0 {
                assert!(pre > 175.0 && pre < 190.0, "5x Code0 pull {pre}");
            }
            let pl = tc::drifted_plant(&trap_des, 0.0, pre);
            let ca = CapActDeck {
                nmos: &pair.nmos,
                bank: &bank,
                sw,
                code: mode.code(),
            };
            let dk = coupled_deck_with_cap(&cblk, &pl, &base, &r_trap, Some(ca)).unwrap();
            assert_eq!(sines_periodic(&dk, &base, COSIM_WAVES), (true, TICKS * 5));
            assert!(dk.contains("Vswg swg 0 ") && dk.contains("CT00_5 bk0 tb0_5 "));
            assert!(dk.contains("Vtp7_7 tb7_7 tp7_7 0\n"));
            for &cond in &BOUNDING_CORNERS {
                let tl = tools_for(cond.corner);
                let (key, _) = cosim_meta(
                    (&tl, cond, None),
                    (&dk, "", ""),
                    (mode.tag(), TICKS, COSIM_WAVES + 1, 3),
                )
                .unwrap();
                assert!(keys.insert(key));
            }
        }
    }

    let aw89 = ArrayWiring::derive(&CORNER_SAFE_BANK, WiringTier::M89Overlay);
    let aw67 = ArrayWiring::derive(&CORNER_SAFE_BANK, WiringTier::M67Spine);
    assert!((aw89.mom_density_f_per_m2 - tc::BEOL_MOM_F_PER_M2).abs() < 5e-5);
    assert!((aw89.trap_side_um - 214.46).abs() < 0.1);
    assert!(aw67.r_bus_array_25c > 2.5 * aw89.r_bus_array_25c);
    assert!(aw67.r_via_fin_25c > 1.9 * aw89.r_via_fin_25c);
    assert!(
        bcp::contact_ohm_fin(-40.0, CONTACT_TCR_NOM) < tc::CONTACT_OHM_FIN
            && bcp::contact_ohm_fin(125.0, CONTACT_TCR_LO) > tc::CONTACT_OHM_FIN
            && bcp::contact_ohm_fin(125.0, CONTACT_TCR_HI)
                > bcp::contact_ohm_fin(125.0, CONTACT_TCR_NOM)
    );
    let d0 = with_traps(&design(0, &stage), om::CM);
    let cov_m15 = mom_trim_coverage(&d0, &CORNER_SAFE_BANK, &sw_tt, 0.85);
    let cov_nom = mom_trim_coverage(&d0, &CORNER_SAFE_BANK, &sw_tt, 1.00);
    let cov_p15 = mom_trim_coverage(&d0, &CORNER_SAFE_BANK, &sw_tt, 1.15);
    assert!(
        cov_m15.max_pull_ppm > cov_nom.max_pull_ppm && cov_nom.max_pull_ppm > cov_p15.max_pull_ppm
    );
    assert!(cov_p15.neg_cover_ppm > -300.0 && cov_nom.neg_cover_ppm < -400.0);
    assert!(cov_m15.open_loop_c26_shift_ppm > 75.0 && cov_p15.open_loop_c26_shift_ppm < -55.0);
    let mut act_specs = BTreeSet::new();
    for &c in &PARASITIC_CASES {
        let tl = tools_for(c.cond.corner);
        let dk = actuator_rez_deck(
            &tl,
            &pair.nmos,
            &CORNER_SAFE_BANK,
            c.code,
            c.cfg,
            (px::PICKS[c.pick].hz, px::PICKS[c.pick].vdd, c.cond.temp),
        );
        let sp = tco::portable_spec(&tl, &dk).unwrap();
        assert!(sp.contains(&format!("corner={}", c.cond.corner)) && sp.contains("* osdi "));
        assert!(act_specs.insert(sp));
    }
    assert!(cap_trapped_peak(8, 7, 3) > 650 * (1 << 20));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: offline store replay"]
fn bank_corner_real_trap_586_store_replay() {
    let Some(root) = std::env::var_os(STORE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return;
    };
    let (ledger, audit0) = (Ledger::default(), ngspice::audit().0);
    run_parasitics(&root, true);
    run_real_trap_coupled(&root, &ledger, true);
    run_multiseed(&root, &ledger, true);
    let calls = ngspice::audit().0 - audit0;
    assert_eq!(
        calls, 0,
        "0-ngspice store replay invoked ngspice {calls} times"
    );
    finish_audit("bank_corner_real_trap_586_store_replay", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1489 CORNER_SAFE_BANK parasitics)"]
fn corner_parasitics_rez_and_trim() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_parasitics(&root, true);
    finish_audit("corner_parasitics_rez_and_trim", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1489 real switched-CL coupled corners)"]
fn corner_real_switch_trap_coupled() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_real_trap_coupled(&root, &ledger, true);
    log_peaks(&ledger);
    finish_audit("corner_real_switch_trap_coupled", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1489 multi-seed extreme corners)"]
fn corner_multiseed_coupled_g() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_multiseed(&root, &ledger, true);
    log_peaks(&ledger);
    finish_audit("corner_multiseed_coupled_g", &ledger, audit0);
}
