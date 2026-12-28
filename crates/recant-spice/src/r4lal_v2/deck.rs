#![doc = "Complete SPICE deck generation and single-inductor star tank synthesis for R4LAL-v2."]

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::path::Path;

use super::cells::{CoreNetlist, SymbolNode, emit_core, emit_pilot_ring};
use super::launch::emit_launch_and_assist;
use super::spec::{ClockArchitecture, ProcessNode, V2Spec};
use super::{MAX_DECK_BYTES, R4lalV2Error};

#[doc = "Synthesized passive elements for one phase of the single-inductor star tank."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarPhaseTank {
    #[doc = "Fundamental phase inductance in henries."]
    pub l_h: f64,
    #[doc = "Series copper resistance in ohms (`omega * L / (2 * Q)`)."]
    pub rs_ohm: f64,
    #[doc = "Parallel core-loss resistance in ohms (`2 * Q * omega * L`)."]
    pub rp_ohm: f64,
    #[doc = "Optional self-resonance winding capacitance in farads."]
    pub cp_f: Option<f64>,
    #[doc = "Discrete pad capacitance in farads (`4 pF` on GF180MCU, `0` on ASAP7)."]
    pub c_pad_f: f64,
}

#[doc = "Generated R4LAL-v2 deck together with metadata required by the raw waveform analyzer."]
#[derive(Clone, Debug)]
pub struct BuiltV2Deck {
    #[doc = "Complete batch ngspice netlist text."]
    pub text: String,
    #[doc = "Number of MOS instances in the emitted deck across core, pilot, launch, and optional assist (parallel copies scale via GF180 `m` or ASAP7 `nfin`)."]
    pub mos_instances: usize,
    #[doc = "Synthesized 4-phase tanks (Some for AutonomousStar, None for IdealPureSine)."]
    pub tanks: Option<[StarPhaseTank; 4]>,
    #[doc = "Star divider bypass capacitance per branch in farads."]
    pub c_star_f: f64,
    #[doc = "Star divider DC bias resistance per branch in ohms."]
    pub r_star_ohm: f64,
    #[doc = "All core dual-rail symbols saved into the binary raw waveform."]
    pub symbols: Vec<SymbolNode>,
}

#[doc = "Synthesize the four single-inductor star phase tanks for an `AutonomousStar` spec."]
pub fn synthesize_star_tanks(spec: &V2Spec) -> Result<[StarPhaseTank; 4], R4lalV2Error> {
    spec.validate()?;
    let ClockArchitecture::AutonomousStar {
        tank_q,
        srf_hz,
        pilot_copies,
        pilot_pmos_scale,
        inductor_mismatch,
        ..
    } = spec.clock
    else {
        return Err(R4lalV2Error::InvalidParameter("clock"));
    };

    let (ce_core, co_core) = spec.cell.nominal_phase_cap_ff(spec.node);
    let c_pilot_ff = match spec.node {
        ProcessNode::Gf180mcu => 52.0 + 3.0 * f64::from(pilot_pmos_scale.saturating_sub(1)),
        ProcessNode::Asap7 => 2.3,
    };
    let (c_pad_f, c_extra_f) = match spec.node {
        ProcessNode::Gf180mcu => (4.0e-12, 4.0e-12),
        ProcessNode::Asap7 => (0.0, 0.15e-12),
    };
    let om = 2.0 * PI * spec.freq_hz;
    let srf_factor = match srf_hz {
        Some(srf) => 1.0 - (spec.freq_hz / srf).powi(2),
        None => 1.0,
    };
    if !srf_factor.is_finite() || srf_factor <= 0.05 {
        return Err(R4lalV2Error::InvalidParameter("srf_hz"));
    }

    let mut out = [StarPhaseTank {
        l_h: 0.0,
        rs_ohm: 0.0,
        rp_ohm: 0.0,
        cp_f: None,
        c_pad_f,
    }; 4];
    for (k, slot) in out.iter_mut().enumerate() {
        let core_ff = if k % 2 == 0 { ce_core } else { co_core };
        let c_total =
            (core_ff * spec.copies as f64 + c_pilot_ff * pilot_copies as f64) * 1.0e-15 + c_extra_f;
        let l_nom = srf_factor / (om * om * c_total);
        let l_h = l_nom * (1.0 + inductor_mismatch[k]);
        let rs_ohm = om * l_h / (2.0 * tank_q);
        let rp_ohm = 2.0 * tank_q * om * l_h;
        let cp_f = srf_hz.map(|srf| 1.0 / (l_h * (2.0 * PI * srf).powi(2)));
        if !l_h.is_finite() || l_h <= 0.0 || !rs_ohm.is_finite() || !rp_ohm.is_finite() {
            return Err(R4lalV2Error::InvalidParameter("tank_synthesis"));
        }
        *slot = StarPhaseTank {
            l_h,
            rs_ohm,
            rp_ohm,
            cp_f,
            c_pad_f,
        };
    }
    Ok(out)
}

#[doc = "Build a complete R4LAL-v2 batch ngspice deck writing binary waveforms to `raw_out`."]
pub fn build_v2_deck(
    spec: &V2Spec,
    model_header: &str,
    osdi_path: Option<&Path>,
    raw_out: &Path,
) -> Result<BuiltV2Deck, R4lalV2Error> {
    spec.validate()?;
    match spec.clock {
        ClockArchitecture::IdealPureSine => {
            build_ideal_sine_deck(spec, model_header, osdi_path, raw_out)
        }
        ClockArchitecture::AutonomousStar { .. } => {
            build_autonomous_star_deck(spec, model_header, osdi_path, raw_out)
        }
    }
}

fn build_ideal_sine_deck(
    spec: &V2Spec,
    model_header: &str,
    osdi_path: Option<&Path>,
    raw_out: &Path,
) -> Result<BuiltV2Deck, R4lalV2Error> {
    let tper = 1.0 / spec.freq_hz;
    let om = 2.0 * PI * spec.freq_hz;
    let stop = spec.total_cycles as f64 * tper;
    let step = tper / spec.steps_per_cycle as f64;
    let temp = spec.corner.temp_c(spec.node);
    let (gmin, abstol) = match spec.node {
        ProcessNode::Gf180mcu => ("1e-14", "1e-13"),
        ProcessNode::Asap7 => ("1e-18", "1e-15"),
    };

    let core: CoreNetlist = emit_core(
        spec.node,
        spec.cell,
        spec.copies,
        spec.init_word,
        spec.c_wire_ff,
        "p",
        false,
    );

    let mut out = String::with_capacity(core.body.len() + 8 * 1024);
    let _ = writeln!(out, "* {}", spec.deck_title());
    out.push_str(model_header);
    let _ = writeln!(out, ".temp {temp}");
    let _ = writeln!(
        out,
        ".option klu method=gear maxord=2 gmin={gmin} reltol=1e-4 abstol={abstol}"
    );
    let _ = writeln!(
        out,
        "Vvdd vdd 0 PWL(0 0 {:.9e} {:.6})",
        0.04 * tper,
        spec.vdd_v
    );
    let _ = writeln!(
        out,
        "Vld ld 0 PWL(0 0 {:.9e} {:.6} {:.9e} {:.6} {:.9e} 0)",
        0.04 * tper,
        spec.vdd_v,
        0.72 * tper,
        spec.vdd_v,
        0.73 * tper
    );
    let _ = writeln!(
        out,
        "Vldb ldb 0 PWL(0 0 {:.9e} 0 {:.9e} {:.6})",
        0.72 * tper,
        0.73 * tper,
        spec.vdd_v
    );

    let half_v = 0.5 * spec.vdd_v;
    for k in 0..4usize {
        let ph = -(k as f64) * PI * 0.5;
        let _ = writeln!(
            out,
            "Bp{k} p{k}s 0 V = {half_v:.9} + {half_v:.9}*sin({om:.12e}*time + {ph:.12})"
        );
        let _ = writeln!(out, "Vp{k} p{k}s p{k} DC 0");
    }
    out.push_str(&core.body);

    let mut saved = vec![
        "v(vdd)".to_string(),
        "i(vvdd)".to_string(),
        "v(p0)".to_string(),
        "v(p1)".to_string(),
        "v(p2)".to_string(),
        "v(p3)".to_string(),
        "i(vp0)".to_string(),
        "i(vp1)".to_string(),
        "i(vp2)".to_string(),
        "i(vp3)".to_string(),
    ];
    for sym in &core.symbols {
        saved.push(format!("v({})", sym.hi));
        saved.push(format!("v({})", sym.lo));
    }
    let _ = writeln!(out, ".save {}", saved.join(" "));
    out.push_str(".control\n");
    if let Some(osdi) = osdi_path {
        let _ = writeln!(out, "pre_osdi {}", osdi.display());
    }
    out.push_str("set noaskquit\nset num_threads=1\nset numdgt=15\n");
    let _ = writeln!(out, "tran {step:.12e} {stop:.12e} 0 {step:.12e}");
    out.push_str("set filetype=binary\n");
    let _ = writeln!(out, "write {}", raw_out.display());
    out.push_str("quit\n.endc\n.end\n");

    if out.len() > MAX_DECK_BYTES {
        return Err(R4lalV2Error::DeckTooLarge);
    }
    Ok(BuiltV2Deck {
        text: out,
        mos_instances: core.mos_instances,
        tanks: None,
        c_star_f: 0.0,
        r_star_ohm: 0.0,
        symbols: core.symbols,
    })
}

fn build_autonomous_star_deck(
    spec: &V2Spec,
    model_header: &str,
    osdi_path: Option<&Path>,
    raw_out: &Path,
) -> Result<BuiltV2Deck, R4lalV2Error> {
    let ClockArchitecture::AutonomousStar {
        pilot_copies,
        pilot_pmos_scale,
        assist_units,
        boot_frac,
        toff_frac,
        ..
    } = spec.clock
    else {
        return Err(R4lalV2Error::InvalidParameter("clock"));
    };
    let tanks = synthesize_star_tanks(spec)?;
    let tper = 1.0 / spec.freq_hz;
    let stop = spec.total_cycles as f64 * tper;
    let step = tper / spec.steps_per_cycle as f64;
    let temp = spec.corner.temp_c(spec.node);

    let (c_star_f, r_star_ohm, rtol, abstol) = match spec.node {
        ProcessNode::Gf180mcu => (4.7e-9, 1.0e6, "8e-5", "1e-13"),
        ProcessNode::Asap7 => (1.0e-9, 1.0e5, "1e-4", "1e-14"),
    };

    let core = emit_core(
        spec.node,
        spec.cell,
        spec.copies,
        spec.init_word,
        spec.c_wire_ff,
        "s",
        true,
    );
    let (pilot_body, next_idx) = emit_pilot_ring(
        spec.node,
        pilot_copies,
        pilot_pmos_scale,
        spec.c_wire_ff,
        core.mos_instances,
    );
    let (launch_body, mos_instances) =
        emit_launch_and_assist(spec, boot_frac, toff_frac, assist_units, next_idx);

    let mut out =
        String::with_capacity(core.body.len() + pilot_body.len() + launch_body.len() + 8 * 1024);
    let _ = writeln!(out, "* {}", spec.deck_title());
    out.push_str(model_header);
    let _ = writeln!(out, ".temp {temp}");
    let _ = writeln!(
        out,
        ".option klu method=trap maxord=2 gmin=1e-14 reltol={rtol} abstol={abstol}"
    );
    let _ = writeln!(
        out,
        "Vbat bat 0 PWL(0 0 {:.12e} {:.6})",
        0.02 * tper,
        spec.vdd_v
    );
    out.push_str(
        "Vam bat vdd 0\nVos bat osc 0\nVst bat div 0\nVport star sboot 0\nVbu bat launch 0\n",
    );
    let _ = writeln!(out, "Cst div star {c_star_f:.6e}");
    let _ = writeln!(out, "Csb star 0 {c_star_f:.6e}");
    let _ = writeln!(out, "Rst div star {r_star_ohm:.6e}");
    let _ = writeln!(out, "Rsb star 0 {r_star_ohm:.6e}");

    out.push_str(&core.body);
    out.push_str(&pilot_body);
    out.push_str(&launch_body);

    let mut saved = vec![
        "v(bat)".to_string(),
        "v(star)".to_string(),
        "v(ld)".to_string(),
        "v(ldb)".to_string(),
        "v(init)".to_string(),
        "i(vbat)".to_string(),
        "i(vam)".to_string(),
        "i(vos)".to_string(),
        "i(vst)".to_string(),
        "i(vport)".to_string(),
        "i(vbu)".to_string(),
    ];

    for (k, tk) in tanks.iter().enumerate() {
        let _ = writeln!(out, "Vact{k} p{k} d{k} 0");
        let _ = writeln!(out, "Vclk{k} p{k} s{k} 0");
        if tk.c_pad_f > 0.0 {
            let _ = writeln!(out, "Cpad{k} p{k} 0 {:.6e}", tk.c_pad_f);
        }
        let _ = writeln!(out, "L{k} p{k} z{k} {:.12e}", tk.l_h);
        let _ = writeln!(out, "R{k} z{k} star {:.12e}", tk.rs_ohm);
        let _ = writeln!(out, "Rp{k} p{k} star {:.12e}", tk.rp_ohm);
        if let Some(cp) = tk.cp_f {
            let _ = writeln!(out, "Cp{k} p{k} star {:.12e}", cp);
        }
        saved.push(format!("v(p{k})"));
        saved.push(format!("i(l{k})"));
        saved.push(format!("i(vclk{k})"));
        saved.push(format!("i(vact{k})"));
    }

    for sym in &core.symbols {
        saved.push(format!("v({})", sym.hi));
        saved.push(format!("v({})", sym.lo));
    }

    let _ = writeln!(out, ".save {}", saved.join(" "));
    out.push_str(".control\n");
    if let Some(osdi) = osdi_path {
        let _ = writeln!(out, "pre_osdi {}", osdi.display());
    }
    out.push_str("set noaskquit\nset num_threads=1\nset numdgt=15\n");
    let _ = writeln!(out, "tran {step:.12e} {stop:.12e} 0 {step:.12e}");
    out.push_str("set filetype=binary\n");
    let _ = writeln!(out, "write {}", raw_out.display());
    out.push_str("quit\n.endc\n.end\n");

    if out.len() > MAX_DECK_BYTES {
        return Err(R4lalV2Error::DeckTooLarge);
    }
    Ok(BuiltV2Deck {
        text: out,
        mos_instances,
        tanks: Some(tanks),
        c_star_f,
        r_star_ohm,
        symbols: core.symbols,
    })
}
