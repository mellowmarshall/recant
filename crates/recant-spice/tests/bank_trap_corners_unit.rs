//! Unit tests of the #491 corner code: the directional trim, the
//! corner-safe switch sizing, the `0 V` stack's corner shift, the corner
//! switch deck and the store keys of the corner and `1 MHz` runs (no
//! ngspice, no Z3).

use std::path::{Path, PathBuf};

use recant_spice::bank::{C_REF, Cx, Design, Load, PICKS, QModel};
use recant_spice::bank_cosim::{Split, timing};
use recant_spice::bank_cosim_jobs::cond_deck;
use recant_spice::bank_cosim_wire as wire;
use recant_spice::bank_even::{EVENS, with_traps};
use recant_spice::bank_trap_cap::{
    BEOL_MOM_F_PER_M2, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, CapBank, CapCode, CapTrim,
    DEFAULT_BANK, PREBIAS_PPM, SwitchUnit, act_series_r, pick_code,
};
use recant_spice::bank_trap_cap_run::{
    CapTrapped, corner_card, key, key_with_models, segment_deck, segment_key,
};
use recant_spice::bank_trap_corners::{
    CORNER_SAFE_BANK, corner_switch_deck, directional_trim, max_act_series_r,
    measure_corner_switch, portable_spec, size_corner_bank, stack_corner_shift,
};
use recant_spice::bank_trap_run::reduced;
use recant_spice::deck::Tools;
use recant_spice::devices::Device;
use recant_spice::lal2_prefix as px;
use recant_spice::vdd_flavor::Cond;

/// The measured `SS 125 °C, 0.70 V` 1-fin `nmos_sram` switch (#491's
/// `.op`/`.ac` run, rounded as printed).
fn ss_hot() -> SwitchUnit {
    SwitchUnit {
        r_on_fin: 9555.0,
        c_on_fin: 19.72e-18,
        c_off_fin: 9.57e-18,
        g_off_fin: 0.5681e-9,
        r_contact_fin: CONTACT_OHM_FIN,
    }
}

/// The measured `TT 25 °C, 0.70 V` switch.
fn tt() -> SwitchUnit {
    SwitchUnit {
        r_on_fin: 6801.8,
        c_on_fin: 23.19e-18,
        c_off_fin: 10.22e-18,
        g_off_fin: 0.0094e-9,
        r_contact_fin: CONTACT_OHM_FIN,
    }
}

fn design() -> Design {
    let load = Load {
        c: C_REF,
        tau: 1e-11,
    };
    let none = Load { c: 0.0, tau: 1e-11 };
    with_traps(&Design::new(PICKS[0], (load, none), QModel::Equal), 100e-15)
}

fn nmos() -> Device {
    Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    }
}

/// A scratch directory of this test binary, empty at the start.
fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("corners-unit")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn tools_with(models: PathBuf) -> Tools {
    Tools {
        ngspice: "/nonexistent/ngspice".into(),
        lib_dir: "".into(),
        osdi: "".into(),
        models,
    }
}

#[test]
fn directional_trim_biases_negative_drift_only() {
    let (b, p) = (BIAS_12_PCT, PREBIAS_PPM);
    assert_eq!(
        directional_trim(-286.0, 0.25, b, p),
        CapTrim::new(0.25, b, p)
    );
    assert_eq!(
        directional_trim(286.0, 0.25, b, p),
        CapTrim::new(0.25, 0.0, p)
    );
    assert_eq!(directional_trim(0.0, 0.0, b, p), CapTrim::new(0.0, 0.0, p));
    // +286 ppm read +25 %: the +12 % bias drives the code to the array's
    // top (#486's clamped Code(255)); the directional trim stays inside it
    let (d, sw) = (design(), tt());
    let old = pick_code(&d, &DEFAULT_BANK, &sw, 286.0, CapTrim::new(0.25, b, p));
    let dir = pick_code(
        &d,
        &DEFAULT_BANK,
        &sw,
        286.0,
        directional_trim(286.0, 0.25, b, p),
    );
    let max = DEFAULT_BANK.max_code();
    assert_eq!(old, CapCode::Code(max));
    let CapCode::Code(c) = dir else {
        panic!("{dir:?}")
    };
    assert!(c > 0 && c < max, "{c}");
}

#[test]
fn the_corner_safe_bank_is_sized_to_the_two_ohm_limit() {
    let (d, hot) = (design(), ss_hot());
    // DEFAULT_BANK passes 2 Ω on the SS 125 °C switch, holds it at TT
    assert!(max_act_series_r(&DEFAULT_BANK, &hot, &d).2 > 2.0);
    assert!(max_act_series_r(&DEFAULT_BANK, &tt(), &d).2 <= 2.0);
    let got = size_corner_bank(&DEFAULT_BANK, &[(&tt(), &d), (&hot, &d)], 2.0).unwrap();
    assert_eq!(got.nfin_bypass % 3, 0);
    assert!(max_act_series_r(&got, &hot, &d).2 <= 2.0);
    // one 3-fin finger less on the bypass, or one fin less per LSB, passes 2 Ω
    for bad in [
        CapBank {
            nfin_bypass: got.nfin_bypass - 3,
            ..got
        },
        CapBank {
            nfin_lsb: got.nfin_lsb - 1,
            ..got
        },
    ] {
        assert!(max_act_series_r(&bad, &hot, &d).2 > 2.0, "{bad:?}");
    }
    // the committed sizing is the sizing on this switch within one finger
    assert_eq!(got.nfin_lsb, CORNER_SAFE_BANK.nfin_lsb);
    assert!(got.nfin_bypass.abs_diff(CORNER_SAFE_BANK.nfin_bypass) <= 3);
    assert_eq!(size_corner_bank(&DEFAULT_BANK, &[], 2.0), None);
    assert_eq!(size_corner_bank(&DEFAULT_BANK, &[(&hot, &d)], 0.0), None);
}

#[test]
fn max_act_series_r_is_the_largest_over_codes_and_harmonics() {
    let (d, hot) = (design(), ss_hot());
    let (code, k, r) = max_act_series_r(&CORNER_SAFE_BANK, &hot, &d);
    assert_eq!(
        r,
        act_series_r(CapAct::new(&CORNER_SAFE_BANK, &hot, code), d.w(k))
    );
    for &k in &EVENS {
        for c in [CapCode::Bypass, CapCode::Code(0), CapCode::Code(255)] {
            assert!(act_series_r(CapAct::new(&CORNER_SAFE_BANK, &hot, c), d.w(k)) <= r);
        }
    }
}

#[test]
fn a_hotter_or_slower_stack_shifts_the_tank_down() {
    let (d, sw) = (design(), tt());
    let pl = recant_spice::bank_trap_cap::drifted_plant(&d, 0.0, PREBIAS_PPM);
    let code = pick_code(
        &d,
        &CORNER_SAFE_BANK,
        &sw,
        0.0,
        CapTrim::new(0.0, 0.0, PREBIAS_PPM),
    );
    let r = 3.824e-3;
    let same = stack_corner_shift(&d, &pl, &CORNER_SAFE_BANK, &sw, code, r, r);
    assert_eq!(same.stack_delta_ppm, 0.0);
    assert_eq!(same.pulled_f2_shift_ppm, 0.0);
    let ff = stack_corner_shift(&d, &pl, &CORNER_SAFE_BANK, &sw, code, r, r * 1.0638);
    assert!((ff.feol_delta_pct - 6.38).abs() < 1e-9);
    let want = 1e6 * r * 0.0638 / (BEOL_MOM_F_PER_M2 + r);
    assert!((ff.stack_delta_ppm - want).abs() < 1e-6);
    assert!((ff.tank_f_shift_ppm + 0.5 * want).abs() < 1e-6);
    // more capacitance lowers the 2ω resonance, through the switched code
    // far less than an unswitched tank capacitor
    assert!(ff.pulled_f2_shift_ppm < 0.0);
    assert!(ff.pulled_f2_shift_ppm.abs() < 0.01 * ff.tank_f_shift_ppm.abs());
}

#[test]
fn the_corner_switch_deck_biases_three_fins() {
    let t = tools_with("/m/card.lib".into());
    let deck = corner_switch_deck(&t, &nmos(), CONTACT_OHM_FIN, 0.70, 125.0);
    assert!(deck.contains(".temp 125\n"));
    assert!(deck.contains("Vdd vdd 0 0.7\n"));
    assert!(deck.contains("Vleak o_lk 0 dc 0.7\n"));
    assert!(deck.contains("Von o_on 0 dc 0 ac 1\n") && deck.contains("Voff o_off 0 dc 0 ac 1\n"));
    assert_eq!(deck.matches("nfin=1\n").count(), 3);
    assert!(deck.contains("ac lin 1 1000000 1000000\n"));
    let cool = corner_switch_deck(&t, &nmos(), CONTACT_OHM_FIN, 0.70, 25.0);
    assert_ne!(deck, cool);
}

#[test]
fn the_corner_switch_store_holds_card_and_temperature() {
    let dir = scratch("switch");
    let (ss, ff) = (dir.join("ss.lib"), dir.join("ff.lib"));
    std::fs::write(&ss, ".model nmos_sram nmos level=72 phig=4.30\n").unwrap();
    std::fs::write(&ff, ".model nmos_sram nmos level=72 phig=4.25\n").unwrap();
    let (t_ss, t_ff) = (tools_with(ss), tools_with(ff));
    let deck = corner_switch_deck(&t_ss, &nmos(), CONTACT_OHM_FIN, 0.70, 125.0);
    let spec = portable_spec(&t_ss, &deck).unwrap();
    assert!(!spec.contains(".include ") && spec.contains("phig=4.30"));
    let path = dir.join(format!(
        "{}.txt",
        wire::key("corner-sw", "nmos_sram", &spec)
    ));
    std::fs::write(&path, "9555 1.972e-17 9.57e-18 5.681e-10 3.32e-11\n").unwrap();
    let run = |t: &Tools, temp| {
        measure_corner_switch(t, &nmos(), CONTACT_OHM_FIN, 0.70, temp, Some(&dir))
    };
    let got = run(&t_ss, 125.0).unwrap();
    assert_eq!(got.sw.r_on_fin, 9555.0);
    assert_eq!(got.i_off_vdd_fin, 3.32e-11);
    // another card or temperature is another run (no ngspice here: Err)
    assert!(run(&t_ff, 125.0).is_err());
    assert!(run(&t_ss, 25.0).is_err());
    // a stored entry out of range is not read back
    std::fs::write(&path, "0 1.972e-17 9.57e-18 5.681e-10 3.32e-11\n").unwrap();
    assert!(run(&t_ss, 125.0).is_err());
}

#[test]
fn segment_keys_hold_card_temperature_and_text() {
    let base = key_with_models("deck\n", "card A\n", -286.0, 125.0);
    assert_eq!(base, key_with_models("deck\n", "card A\n", -286.0, 125.0));
    assert_ne!(base, key_with_models("deck\n", "card B\n", -286.0, 125.0));
    assert_ne!(base, key_with_models("deck\n", "card A\n", -286.0, -40.0));
    assert_ne!(base, key_with_models("deck 2\n", "card A\n", -286.0, 125.0));
    assert_ne!(
        key("deck\n", -286.0, 125.0),
        key_with_models("deck\n", "", -286.0, 125.0)
    );
    assert_ne!(key("deck\n", -286.0, 125.0), key("deck\n", -286.0, 25.0));
}

#[test]
fn block_keys_hold_the_corner_card_off_typical() {
    let dir = scratch("cond");
    let (ss, ff) = (dir.join("ss.lib"), dir.join("ff.lib"));
    std::fs::write(&ss, "card SS\n").unwrap();
    std::fs::write(&ff, "card FF\n").unwrap();
    let missing = dir.join("none.lib");
    // TT 25 °C keeps the deck's own text: #486's stored runs replay
    assert_eq!(cond_deck(&missing, Cond::TYPICAL, "deck").unwrap(), "deck");
    let at = |corner, temp, m: &Path| cond_deck(m, Cond { corner, temp }, "deck").unwrap();
    let hot = at("SS", 125.0, &ss);
    assert!(hot.contains("* temp 125\n") && hot.ends_with("card SS\n"));
    assert_ne!(hot, at("SS", -40.0, &ss));
    assert_ne!(hot, at("FF", 125.0, &ff));
    assert!(
        cond_deck(
            &missing,
            Cond {
                corner: "SS",
                temp: 125.0
            },
            "deck"
        )
        .is_err()
    );
}

#[test]
fn the_segment_deck_carries_the_bank_sizing() {
    let (d, t, sw) = (design(), timing(&px::PICKS[0]), tt());
    let sp = reduced(&Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: C_REF,
            tau: 1e-11,
        },
    });
    let src = [[Cx::new(1e-5, 0.0), Cx::default(), Cx::default()]];
    let (tl, n) = (tools_with("".into()), nmos());
    let deck = |bank| {
        let r = CapTrapped {
            tools: &tl,
            nmos: &n,
            sw: &sw,
            temp: 25.0,
            design: &d,
            timing: &t,
            ph: 2,
            split: &sp,
            source: &src,
            bank,
            trim: CapTrim::new(0.0, 0.0, 0.0),
        };
        segment_deck(&r, 0.0, &[0], None)
    };
    let safe = deck(&CORNER_SAFE_BANK);
    assert!(safe.contains("Nbp2_0 dbp2_0 vdd 0 0 nmos_sram L=2e-8 nfin=4779\n"));
    assert!(safe.contains(&format!("nfin={}\n", 255 * CORNER_SAFE_BANK.nfin_lsb)));
    let def = deck(&DEFAULT_BANK);
    assert_ne!(key(&safe, 0.0, 25.0), key(&def, 0.0, 25.0));
}

#[test]
fn an_ss_and_a_tt_run_at_one_temperature_and_code_never_share_a_key() {
    let dir = scratch("card");
    let (tt, ss) = (dir.join("tt.lib"), dir.join("ss.lib"));
    std::fs::write(&tt, "card TT\n").unwrap();
    std::fs::write(&ss, "card SS\n").unwrap();
    let at = |corner, temp| Cond { corner, temp };
    // TT 25 °C keeps the pre-#491 key (no card read: the file may be gone)
    assert_eq!(
        corner_card(&dir.join("none.lib"), Cond::TYPICAL).unwrap(),
        None
    );
    let deck = "same deck text, same code\n";
    let key_at = |models: &Path, cond: Cond| {
        let card = corner_card(models, cond).unwrap();
        segment_key(deck, card.as_deref(), -286.0, cond.temp)
    };
    assert_ne!(key_at(&ss, at("SS", 25.0)), key_at(&tt, Cond::TYPICAL));
    assert_ne!(key_at(&ss, at("SS", 125.0)), key_at(&tt, at("TT", 125.0)));
    assert_eq!(key_at(&tt, Cond::TYPICAL), key(deck, -286.0, 25.0));
    assert!(corner_card(&dir.join("none.lib"), at("SS", 25.0)).is_err());
}
