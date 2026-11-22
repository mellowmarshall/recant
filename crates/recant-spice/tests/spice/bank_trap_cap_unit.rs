//! Unit tests of the switched series-`C_L` trap actuator, `+12 %` reading
//! bias, segmented BSIM-CMG OSDI SPICE deck, and `0 V` vs `V_dd` FEOL+BEOL
//! stacked capacitor characterization (issues #478, #486).

use recant_spice::bank::{C_REF, Cx, Design, Load, ORDER, PICKS, QModel};
use recant_spice::bank_cosim::{Split, timing};
use recant_spice::bank_even::{EVENS, voltage, with_traps};
use recant_spice::bank_trap_cap::{
    AREA_PER_FIN_M2, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, CapCode, CapTrim, DEFAULT_BANK,
    PREBIAS_PPM, SwitchUnit, act_series_r, act_y, drifted_plant, estimate_area, odd_cap_delta,
    pick_code, rail_y_cap, residual_detune_ppm, switch_spec, trap_cap_loss,
};
use recant_spice::bank_trap_cap_run::{CapTrapped, parse_segment, segment_deck, stalled, states};
use recant_spice::bank_trap_feol::{
    BranchSpec, DECAP_AREA_M2, DECAP_CELL, DECAP_FIN_FILL, GATE_OHM_FIN, MosCapPoint, MosCapSpec,
    check_dc_op, compare_topology_areas, decap_pex_deck, hybrid_act_y, min_lsb_fins_for_r,
    mos_cap_deck, pmos_switch_deck, portable_deck, vdd_branch_deck,
};
use recant_spice::bank_trap_run::reduced;
use recant_spice::deck::Tools;
use recant_spice::devices::Device;
use recant_spice::lal2_prefix as px;

fn sample_sw() -> SwitchUnit {
    SwitchUnit {
        r_on_fin: 5600.0,
        c_on_fin: 3.5e-17,
        c_off_fin: 2.2e-17,
        g_off_fin: 1e-10,
        r_contact_fin: CONTACT_OHM_FIN,
    }
}

fn design() -> Design {
    with_traps(
        &Design::new(
            PICKS[0],
            (
                Load {
                    c: C_REF,
                    tau: 1e-11,
                },
                Load { c: 0.0, tau: 1e-11 },
            ),
            QModel::Equal,
        ),
        100e-15,
    )
}

#[test]
fn resistance_quantization_area_and_prebias() {
    let (d, sw) = (design(), sample_sw());
    for &k in &EVENS {
        for c in
            std::iter::once(CapCode::Bypass).chain((0..=DEFAULT_BANK.max_code()).map(CapCode::Code))
        {
            let r = act_series_r(CapAct::new(&DEFAULT_BANK, &sw, c), d.w(k));
            assert!(r > 0.0 && r <= 2.0, "k={k} {c:?}: r={r}");
        }
    }
    for (err, bias) in [
        (0.0, 0.0),
        (0.25, 0.0),
        (-0.25, 0.0),
        (0.0, BIAS_12_PCT),
        (0.25, BIAS_12_PCT),
        (-0.25, BIAS_12_PCT),
    ] {
        let trim = CapTrim::new(err, bias, 0.0);
        let act = CapAct::new(
            &DEFAULT_BANK,
            &sw,
            pick_code(&d, &DEFAULT_BANK, &sw, -286.0, trim),
        );
        let (pl, want) = (
            drifted_plant(&d, -286.0, 0.0),
            -286.0 - trim.commanded_ppm(-286.0),
        );
        for k in EVENS {
            assert!(
                (residual_detune_ppm(&d, &pl, act, k) - want).abs()
                    < if k == 2 { 3.5 } else { 5.5 }
            );
        }
    }
    let a = estimate_area(
        &DEFAULT_BANK,
        pick_code(&d, &DEFAULT_BANK, &sw, -286.0, CapTrim::new(0.25, 0.0, 0.0)),
    );
    assert!(
        (a.c_engaged_total - 3.35e-9).abs() < 0.1e-9
            && (a.c_installed_total - 12.03e-9).abs() < 0.01e-9
    );
    assert!(a.mom_engaged_mm2 > 0.25 && a.mom_installed_mm2 < 1.3);
    let c_pos = pick_code(&d, &DEFAULT_BANK, &sw, 286.0, CapTrim::new(0.0, 0.0, 0.0));
    assert_eq!(c_pos, CapCode::Bypass);
    assert!(
        (residual_detune_ppm(
            &d,
            &drifted_plant(&d, 286.0, 0.0),
            CapAct::new(&DEFAULT_BANK, &sw, c_pos),
            2,
        ) - 286.0)
            .abs()
            < 1.0
    );
    for (ppm, err, bias) in [
        (286.0, -0.25, 0.0),
        (286.0, 0.25, BIAS_12_PCT),
        (0.0, 0.0, 0.0),
        (-286.0, 0.25, BIAS_12_PCT),
    ] {
        let pre = CapTrim::new(err, bias, PREBIAS_PPM);
        let code = pick_code(&d, &DEFAULT_BANK, &sw, ppm, pre);
        assert_ne!(code, CapCode::Bypass);
        let got = residual_detune_ppm(
            &d,
            &drifted_plant(&d, ppm, PREBIAS_PPM),
            CapAct::new(&DEFAULT_BANK, &sw, code),
            2,
        );
        assert!((got - (ppm - pre.commanded_ppm(ppm))).abs() < 8.5, "{got}");
    }
}

#[test]
fn twelve_percent_bias_odd_loading_and_switch_loss() {
    let (d, sw) = (design(), sample_sw());
    let split = Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: C_REF,
            tau: 1e-11,
        },
    };
    let v2 = |err: f64, bias: f64| {
        let act = CapAct::new(
            &DEFAULT_BANK,
            &sw,
            pick_code(&d, &DEFAULT_BANK, &sw, -286.0, CapTrim::new(err, bias, 0.0)),
        );
        voltage(
            rail_y_cap(&drifted_plant(&d, -286.0, 0.0), &split, 1e-11, act, 2),
            1,
            Cx::new(1e-4, 0.0),
        )
        .abs()
    };
    assert!(
        v2(0.0, BIAS_12_PCT) < v2(0.0, 0.0)
            && v2(-0.25, BIAS_12_PCT).max(v2(0.25, BIAS_12_PCT))
                < v2(-0.25, 0.0).max(v2(0.25, 0.0))
    );
    let (pl, act) = (
        drifted_plant(&d, -286.0, 0.0),
        CapAct::new(&DEFAULT_BANK, &sw, CapCode::Code(45)),
    );
    let dc1 = odd_cap_delta(&d, &pl, act, 1);
    assert!(dc1 < -0.5e-15 && dc1 > -3.0e-15, "{dc1:e}");
    let (pm, ps) = trap_cap_loss(
        &d,
        &pl,
        act,
        [Cx::new(1.2e-3, 0.0), Cx::default(), Cx::default()],
    );
    assert!(pm > 0.0 && ps > 0.0 && ps < 0.2 * pm);
}

#[test]
fn deck_wires_asap7_bsimcmg_switches_for_bypass_and_coded_pull() {
    let (d, t, sw) = (design(), timing(&px::PICKS[0]), sample_sw());
    let sp = reduced(&Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: C_REF,
            tau: 1e-11,
        },
    });
    let src = [[Cx::new(1e-5, 0.0), Cx::default(), Cx::default()]];
    let tl = Tools {
        ngspice: "ngspice".into(),
        lib_dir: "".into(),
        osdi: "".into(),
        models: "".into(),
    };
    let nmos = Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let r = CapTrapped {
        tools: &tl,
        nmos: &nmos,
        sw: &sw,
        temp: 25.0,
        design: &d,
        timing: &t,
        ph: 2,
        split: &sp,
        source: &src,
        bank: &DEFAULT_BANK,
        trim: CapTrim::new(0.25, 0.0, 0.0),
    };
    let d0 = segment_deck(&r, 0.0, &[0], None);
    assert!(d0.contains("Nbp2_0 dbp2_0 vdd 0 0 nmos_sram L=2e-8 nfin=3600\n"));
    assert!(
        !d0.contains("Non2_0 ")
            && d0.contains("Noff2_0 doff2_0 0 0 0 nmos_sram L=2e-8 nfin=7650\n")
    );
    let odd_c0: f64 = d.res.iter().filter(|x| x.k % 2 == 1).map(|x| x.c0).sum();
    assert!(odd_c0 < d.c0() && d0.contains(&format!("CS2 bk2 0 {odd_c0:e}\n")));
    let dm = segment_deck(&r, -286.0, &[0], None);
    let CapCode::Code(c) = r.code(-286.0) else {
        panic!("expected Code")
    };
    assert!(c > 0 && c < DEFAULT_BANK.max_code());
    assert!(dm.contains("Nbp2_0 dbp2_0 0 0 0 nmos_sram L=2e-8 nfin=3600\n"));
    assert!(dm.contains(&format!(
        "Non2_0 don2_0 vdd 0 0 nmos_sram L=2e-8 nfin={}\n",
        c * DEFAULT_BANK.nfin_lsb
    )));
    let names = states(&r, r.code(-286.0));
    let v_nums: Vec<String> = (0..2 * (ORDER + 1))
        .map(|k| format!("{:e}", (k + 1) as f64 * 1e-3))
        .collect();
    let mot_want = [2.1e-15, 2.2e-15, 2.3e-15];
    let sw_want = [4.1e-16, 4.2e-16, 4.3e-16];
    let c_row: Vec<String> = v_nums
        .into_iter()
        .chain(mot_want.into_iter().map(|x| format!("{x:e}")))
        .chain(sw_want.into_iter().map(|x| format!("{x:e}")))
        .collect();
    let s_row: Vec<String> = (0..names.len())
        .map(|k| format!("{:e}", 0.1 + k as f64 * 0.01))
        .collect();
    let raw = format!("c {}\ns {}\n", c_row.join(" "), s_row.join(" "));
    let (got, end) = parse_segment(&raw, &names, 3).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].v[0], Cx::new(1e-3, 2e-3));
    assert_eq!(got[0].loss.as_slice(), mot_want.as_slice());
    assert_eq!(got[0].sw_loss.as_slice(), sw_want.as_slice());
    assert_eq!(end.len(), names.len());
    assert!(stalled("doAnalyses: TRAN:  Timestep too small"));
    assert!(stalled(recant_spice::ngspice::TIMED_OUT));
    assert!(!stalled("singular matrix"));
    assert!((end.last().unwrap().1 - (0.1 + (names.len() - 1) as f64 * 0.01)).abs() < 1e-12);
}

#[test]
fn feol_decks_hybrid_pmos_act_y_and_topology_areas() {
    let (d, sw_n) = (design(), sample_sw());
    let sw_p = SwitchUnit {
        r_on_fin: 8900.0,
        c_on_fin: 2.4e-17,
        c_off_fin: 1.0e-17,
        g_off_fin: 1.05e-10,
        r_contact_fin: CONTACT_OHM_FIN,
    };
    assert_eq!(
        hybrid_act_y(&DEFAULT_BANK, &sw_n, &sw_n, CapCode::Code(40), d.w(2)),
        act_y(CapAct::new(&DEFAULT_BANK, &sw_n, CapCode::Code(40)), d.w(2))
    );
    let (nf_p, r_p) = min_lsb_fins_for_r(&DEFAULT_BANK, &sw_n, &sw_p, &d, 2.0).unwrap();
    assert!(
        nf_p > DEFAULT_BANK.nfin_lsb && r_p <= 2.0,
        "nf={nf_p} r={r_p}"
    );
    let tl = Tools {
        ngspice: "ngspice".into(),
        lib_dir: "".into(),
        osdi: "b.osdi".into(),
        models: "m.lib".into(),
    };
    let nmos = Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let pmos = Device {
        model: "pmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let dn = mos_cap_deck(
        &tl,
        MosCapSpec {
            dev: &nmos,
            is_pmos: false,
            rc: CONTACT_OHM_FIN,
            rg: GATE_OHM_FIN,
            vdd: 0.70,
            v_dc: 0.70,
            temp: 25.0,
        },
    );
    let dp = mos_cap_deck(
        &tl,
        MosCapSpec {
            dev: &pmos,
            is_pmos: true,
            rc: CONTACT_OHM_FIN,
            rg: GATE_OHM_FIN,
            vdd: 0.70,
            v_dc: 0.70,
            temp: 25.0,
        },
    );
    assert!(dn.contains("Vg g_p 0 dc 0.7 ac 1\n") && dn.contains("Nmc sd g sd 0 nmos_sram"));
    assert!(dp.contains("Vg g_p 0 dc 0 ac 1\n") && dp.contains("Nmc sd g sd vdd pmos_sram"));
    let psw = pmos_switch_deck(&tl, &pmos, CONTACT_OHM_FIN, 0.70, 25.0);
    assert!(
        psw.contains("Non d_on 0 vdd vdd pmos_sram")
            && psw.contains("Noff d_off vdd vdd vdd pmos_sram")
    );
    let fake_pex = format!(".subckt {DECAP_CELL} VSS VDD\nC0 VDD VSS 5e-15\n.ends\n");
    let ddec = decap_pex_deck(&tl, &fake_pex, 0.70, 0.70, 25.0).unwrap();
    assert!(ddec.contains(&format!("Xdec 0 p_top {DECAP_CELL}\n")));
    let tl_alt = Tools {
        models: "/other/host/m.lib".into(),
        osdi: "/other/host/b.osdi".into(),
        ..tl.clone()
    };
    assert_eq!(
        portable_deck(&dn),
        portable_deck(&mos_cap_deck(
            &tl_alt,
            MosCapSpec {
                dev: &nmos,
                is_pmos: false,
                rc: CONTACT_OHM_FIN,
                rg: GATE_OHM_FIN,
                vdd: 0.70,
                v_dc: 0.70,
                temp: 25.0,
            },
        ))
    );
    assert_ne!(portable_deck(&dn), portable_deck(&dp));
    assert!(check_dc_op("Note: Transient op started\nv_tp = 0.0\n").is_err());
    assert!(check_dc_op("doAnalyses: op failed\n").is_err());
    assert!(check_dc_op("v_tp = 0.5349\n").is_ok());
    let mk_bs = |dc_bleed_tp| BranchSpec {
        nmos: &nmos,
        pmos: &pmos,
        bank: &DEFAULT_BANK,
        code: 40,
        pmos_nfin_lsb: nf_p,
        mos_share: 0.6,
        c_pmos_fin: 6.38e-17,
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd: 0.70,
        temp: 25.0,
        mos_array: true,
        dc_bleed_tp,
    };
    let (br_m, br_b) = (
        vdd_branch_deck(&tl, mk_bs(false)),
        vdd_branch_deck(&tl, mk_bs(true)),
    );
    assert!(
        br_m.contains("Iac 0 tp dc 0 ac 1\n")
            && !br_m.contains("Cac ")
            && !br_m.contains("Lbleed ")
            && br_b.contains("Lbleed bld 0 1.0\n")
            && br_m.contains("let y = 1/v(tp)\n")
            && br_m.contains("Nswon don 0 vdd vdd pmos_sram")
            && br_m.contains("Nswoff doff vdd vdd vdd pmos_sram")
    );
    let pt0 = MosCapPoint {
        c_f: [2.045e-17; 3],
        r_esr_ohm: [114.0; 3],
        i_leak_a: 0.0,
    };
    let ptv = MosCapPoint {
        c_f: [6.27e-17; 3],
        r_esr_ohm: [114.0; 3],
        i_leak_a: 2e-13,
    };
    let areas = compare_topology_areas(
        &DEFAULT_BANK,
        pt0.density_decap_fill(),
        ptv.density_decap_fill(),
        nf_p,
    );
    let want_d0 = 2.045e-17 * DECAP_FIN_FILL / AREA_PER_FIN_M2;
    let want_dv = 6.27e-17 * DECAP_FIN_FILL / AREA_PER_FIN_M2;
    assert!((pt0.density_decap_fill() - want_d0).abs() < 1e-12);
    assert!((ptv.density_decap_cell() - 6.27e-17 / DECAP_AREA_M2).abs() < 1e-12);
    let want_vdd_cb = (24.0 * 55e-12 / (10.9e-3 + want_dv) + 24.0 * 446.25e-12 / 10.9e-3) * 1e6;
    assert!((areas.vdd_cbase_mom_array_mm2 - want_vdd_cb).abs() < 1e-9);
    assert!(
        areas.pure_mom_mm2 > areas.vdd_cbase_mom_array_mm2
            && areas.vdd_cbase_mom_array_mm2 > areas.stacked_0v_mm2
            && areas.stacked_0v_mm2 > areas.full_vdd_stacked_mm2
            && areas.pmos_hybrid_switch_mm2 > areas.nmos_switch_mm2
    );
}

#[test]
fn a_refit_card_moves_the_switch_spec() {
    use recant_spice::bank_card_key::sample_card;
    let nmos = Device {
        model: "nmos_sram".into(),
        l: 2e-8,
        nfin: 1,
    };
    let at = |card: &str| switch_spec(&nmos, CONTACT_OHM_FIN, 0.70, 25.0, card);
    let (a, b) = (sample_card(1.80), sample_card(1.81));
    assert_ne!(at(&a), at(&b));
    // the card's fingerprint follows the device, supply and temperature
    let head = format!("nmos_sram 2e-8 {CONTACT_OHM_FIN:e} 7e-1 2.5e1 ");
    assert!(
        at(&a).starts_with(&head) && at(&a).contains(" card "),
        "{}",
        at(&a)
    );
}
