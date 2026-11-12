//! SPICE `.op` + `.ac` characterization of ASAP7 `0 V` vs `V_dd = 0.70 V`
//! FEOL MOS (`nmos_sram`, `pmos_sram`) and Calibre-PEX `DECAPx10_ASAP7_75t_SRAM`
//! gate capacitors, `V_dd`-referenced `pmos_sram` switches, and 24-trap
//! stacked FEOL+BEOL area (issue #486).

use recant_spice::asap7;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_even as be;
use recant_spice::bank_trap_cap::{self as tc, CONTACT_OHM_FIN, DEFAULT_BANK};
use recant_spice::bank_trap_feol::{
    self as tf, BranchSpec, DECAP_AREA_M2, GATE_OHM_FIN, MosCapSpec, TRAP_FREQS_HZ,
};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const CM: f64 = 100e-15;

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn feol_mos_and_beol_mom_stacked_cap_characterization() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let d = be::with_traps(&plain.design, CM);
    let (bt, pair, vdd, temp) = (
        plain.bench.tools(),
        &plain.bench.setup.pair,
        plain.design.pick.vdd,
        plain.bench.setup.temp,
    );
    let dir = Some(STORE.as_ref());
    let sw_n = tc::measure_switch(bt, &pair.nmos, CONTACT_OHM_FIN, vdd, temp, dir).unwrap();
    let sw_p = tf::measure_pmos_switch(bt, &pair.pmos, CONTACT_OHM_FIN, vdd, temp, dir).unwrap();
    let (p_nf, p_rmax) = tf::min_lsb_fins_for_r(&DEFAULT_BANK, &sw_n, &sw_p, &d, 2.0).unwrap();
    assert!(sw_p.r_on_fin > sw_n.r_on_fin && p_nf == 36 && p_rmax <= 2.0);

    let mk = |dev, is_pmos, v_dc| MosCapSpec {
        dev,
        is_pmos,
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd,
        v_dc,
        temp,
    };
    let nm0 = tf::measure_mos_cap(bt, mk(&pair.nmos, false, 0.0), dir).unwrap();
    let nmv = tf::measure_mos_cap(bt, mk(&pair.nmos, false, vdd), dir).unwrap();
    let pm0 = tf::measure_mos_cap(bt, mk(&pair.pmos, true, 0.0), dir).unwrap();
    let pmv = tf::measure_mos_cap(bt, mk(&pair.pmos, true, vdd), dir).unwrap();
    let dc0 = tf::measure_decap_pex(bt, &tools, vdd, 0.0, temp, dir).unwrap();
    let dcv = tf::measure_decap_pex(bt, &tools, vdd, vdd, temp, dir).unwrap();
    assert!(nmv.c_f[0] > 2.8 * nm0.c_f[0] && pmv.c_f[0] > 2.8 * pm0.c_f[0]);
    assert!(dcv.c_f[0] > 15.0 * dc0.c_f[0] && dc0.r_esr_ohm[0] > 1e5 && dcv.r_esr_ohm[0] < 500.0);

    let mos_sh = dcv.density_decap_cell() / (tc::BEOL_MOM_F_PER_M2 + dcv.density_decap_cell());
    let mk_br = |mos_array, dc_bleed_tp| BranchSpec {
        nmos: &pair.nmos,
        pmos: &pair.pmos,
        bank: &DEFAULT_BANK,
        code: 40,
        pmos_nfin_lsb: p_nf,
        mos_share: mos_sh,
        c_pmos_fin: pmv.c_f[0],
        rc: CONTACT_OHM_FIN,
        rg: GATE_OHM_FIN,
        vdd,
        temp,
        mos_array,
        dc_bleed_tp,
    };

    let br_cb = tf::measure_vdd_branch(bt, mk_br(false, false), dir).unwrap();
    let br_flt = tf::measure_vdd_branch(bt, mk_br(true, false), dir).unwrap();
    let br_bld = tf::measure_vdd_branch(bt, mk_br(true, true), dir).unwrap();
    assert!(
        br_cb.v_tp_dc > 0.50
            && br_cb.c_act_20mhz < 105e-12
            && br_cb.r_act_20mhz > 2.4
            && br_cb.i_vdd_dc > 8e-9,
        "br_cb={br_cb:?}"
    );
    assert!(
        br_flt.v_tp_dc > 0.60
            && br_flt.v_off_dc > 0.65
            && br_flt.c_act_20mhz < 78e-12
            && br_flt.i_vdd_dc > 1.2e-8
            && br_flt.i_vdd_dc < 2.0e-8,
        "br_flt={br_flt:?}"
    );
    assert!(
        br_bld.v_tp_dc.abs() < 1e-6
            && (br_bld.v_off_dc - 0.115).abs() < 0.02
            && br_bld.c_act_20mhz > 123e-12
            && br_bld.r_act_20mhz <= 2.0
            && br_bld.i_vdd_dc > 2.0e-7,
        "br_bld={br_bld:?}"
    );

    let feol_0v = 0.5 * (nm0.density_decap_fill() + pm0.density_decap_fill());
    let feol_vdd = 0.5 * (nmv.density_decap_fill() + pmv.density_decap_fill());
    let a_fin = tf::compare_topology_areas(&DEFAULT_BANK, feol_0v, feol_vdd, p_nf);
    let a_pex = tf::compare_topology_areas(
        &DEFAULT_BANK,
        dc0.density_decap_cell(),
        dcv.density_decap_cell(),
        p_nf,
    );
    assert!(a_fin.stacked_0v_mm2 > 0.75 && a_pex.full_vdd_stacked_mm2 > 0.40);

    eprintln!(
        "    switches (0.70 V, 25 °C): NMOS R_on={:.1} Ω·fin G_off={:.4} nS (lsb=30, {:.4} mm²) | PMOS R_on={:.1} Ω·fin G_off={:.4} nS (lsb={p_nf}, Re<={p_rmax:.3} Ω, {:.4} mm²)",
        sw_n.r_on_fin,
        sw_n.g_off_fin * 1e9,
        a_fin.nmos_switch_mm2,
        sw_p.r_on_fin,
        sw_p.g_off_fin * 1e9,
        a_fin.pmos_hybrid_switch_mm2,
    );
    for (lbl, p) in [
        ("nmos_sram 0.00V", nm0),
        ("nmos_sram 0.70V", nmv),
        ("pmos_sram 0.00V", pm0),
        ("pmos_sram 0.70V", pmv),
    ] {
        eprintln!(
            "    1-fin {lbl} (@ {:?} Hz): C_gg={:.2}/{:.2}/{:.2} aF ({:.2} fF/µm² @90.9% [I]), R_esr={:.1}/{:.1}/{:.1} Ω·fin, I_leak={:.3e} A/fin",
            TRAP_FREQS_HZ,
            p.c_f[0] * 1e18,
            p.c_f[1] * 1e18,
            p.c_f[2] * 1e18,
            p.density_decap_fill() * 1e3,
            p.r_esr_ohm[0],
            p.r_esr_ohm[1],
            p.r_esr_ohm[2],
            p.i_leak_a,
        );
    }
    for (lbl, p) in [("DECAPx10 0.00V", dc0), ("DECAPx10 0.70V", dcv)] {
        eprintln!(
            "    PEX {lbl} ({:.5} µm²): C={:.3}/{:.3}/{:.3} fF ({:.2} fF/µm²), R_esr={:.2}/{:.2}/{:.2} Ω, I_leak={:.3e} A",
            DECAP_AREA_M2 * 1e12,
            p.c_f[0] * 1e15,
            p.c_f[1] * 1e15,
            p.c_f[2] * 1e15,
            p.density_decap_cell() * 1e3,
            p.r_esr_ohm[0],
            p.r_esr_ohm[1],
            p.r_esr_ohm[2],
            p.i_leak_a,
        );
    }
    for (lbl, b) in [
        ("VDD-C_base+MOM (floating tp)", br_cb),
        ("Full-VDD PMOS (floating tp)", br_flt),
        ("Full-VDD PMOS (DC-bleed tp=0)", br_bld),
    ] {
        eprintln!(
            "    Code(40) {lbl}: V(tp)={:+.4} V V(on)={:+.4} V V(off)={:+.4} V C={:.2} pF R={:.3} Ω I_vdd={:.4e} A ({:.1} fJ/cyc @24tr)",
            b.v_tp_dc,
            b.v_on_dc,
            b.v_off_dc,
            b.c_act_20mhz * 1e12,
            b.r_act_20mhz,
            b.i_vdd_dc,
            b.i_vdd_dc * vdd * 24.0 / 10e6 * 1e15,
        );
    }
    eprintln!(
        "    24-trap areas (12.03 nF) [I]: pure MOM={:.3} mm²; 0V-MOS+MOM={:.3} mm² (fin) / {:.3} mm² (DECAPx10); VDD-C_base+MOM={:.3}/{:.3} mm²; full-VDD={:.3}/{:.3} mm²",
        a_fin.pure_mom_mm2,
        a_fin.stacked_0v_mm2,
        a_pex.stacked_0v_mm2,
        a_fin.vdd_cbase_mom_array_mm2,
        a_pex.vdd_cbase_mom_array_mm2,
        a_fin.full_vdd_stacked_mm2,
        a_pex.full_vdd_stacked_mm2,
    );
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    assert!(bad.is_empty(), "{bad:?}");
}
