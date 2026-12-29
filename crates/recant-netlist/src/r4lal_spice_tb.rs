#![doc = "Self-contained batch ngspice transient testbench generator for forward and time-reversed R4LAL-2W verification."]

use std::fmt::Write;

use crate::adiabatic_emit::sanitize_spice_ident;
use crate::r4lal::R4lalNetlist;
use crate::r4lal_spice::{emit_mos, emit_r4lal_spice};

fn emit_launch_tg(out: &mut String, tag: &str, nh: &str, nl: &str, clk: &str, bit: bool) {
    let (src_h, src_l) = if bit { (clk, "0") } else { ("0", clk) };
    emit_mos(out, &format!("ld_nh_{tag}"), nh, "ld", src_h, false, 1.0);
    emit_mos(out, &format!("ld_ph_{tag}"), nh, "ldb", src_h, true, 2.0);
    emit_mos(out, &format!("ld_nl_{tag}"), nl, "ld", src_l, false, 1.0);
    emit_mos(out, &format!("ld_pl_{tag}"), nl, "ldb", src_l, true, 2.0);
}

fn emit_recovery_sink(
    out: &mut String,
    tag: &str,
    nh: &str,
    nl: &str,
    p_prev: usize,
    p_cur: usize,
) {
    let _ = writeln!(
        out,
        "X_sink_{tag} {nh} {nl} sink_{tag}_h sink_{tag}_l p{p_prev} p{p_cur} vdd vss r4lal2w_buf"
    );
    let _ = writeln!(
        out,
        "C_sink_{tag}_h sink_{tag}_h 0 5f\nC_sink_{tag}_l sink_{tag}_l 0 5f"
    );
}

#[doc = "Emit a self-contained batch ngspice transient testbench wrapping `emit_r4lal_spice` for forward or time-reversed verification."]
pub fn emit_r4lal_spice_testbench(
    net: &R4lalNetlist,
    subckt: &str,
    pdk_header: &str,
    vdd_v: f64,
    freq_hz: f64,
    reverse: bool,
    seed_bits: &[bool],
) -> Result<String, String> {
    let sub = sanitize_spice_ident(subckt);
    let dut = SpiceDut {
        name: &sub,
        text: &emit_r4lal_spice(net, &sub),
        klu: true,
        temp_c: 27.0,
        reltol: 1e-4,
    };
    emit_r4lal_testbench_for_dut(net, &dut, pdk_header, vdd_v, freq_hz, reverse, seed_bits)
}

#[doc = "Netlist under test for the R4LAL-2W testbench."]
#[derive(Clone, Copy, Debug)]
pub struct SpiceDut<'a> {
    #[doc = "Subcircuit name."]
    pub name: &'a str,
    #[doc = "SPICE text defining the subcircuit and `r4lal2w_buf`."]
    pub text: &'a str,
    #[doc = "Use the KLU solver; extracted clock-tree meshes need the pivoting default solver instead."]
    pub klu: bool,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Relative solver tolerance; the current tolerance is `1e-9` amperes times this."]
    pub reltol: f64,
}

#[doc = "Emit the same testbench around a caller-supplied netlist, such as a post-route extracted one with identical ports."]
pub fn emit_r4lal_testbench_for_dut(
    net: &R4lalNetlist,
    dut: &SpiceDut<'_>,
    pdk_header: &str,
    vdd_v: f64,
    freq_hz: f64,
    reverse: bool,
    seed_bits: &[bool],
) -> Result<String, String> {
    if !vdd_v.is_finite() || vdd_v <= 0.0 || !freq_hz.is_finite() || freq_hz <= 0.0 {
        return Err("invalid testbench vdd_v or freq_hz".into());
    }
    let expected_len = if reverse {
        net.outputs.len()
    } else {
        net.inputs.len()
    };
    if seed_bits.len() != expected_len {
        return Err(format!(
            "seed_bits len {} != port count {expected_len}",
            seed_bits.len()
        ));
    }
    let sub = sanitize_spice_ident(dut.name);
    let period = 1.0 / freq_hz;
    let q = 0.25 * period;
    let t0 = 0.05 * period;
    let depth = net.terminal_stage();
    let launch_phase = if reverse { depth % 4 } else { 0 };
    let t_sample = t0 + (depth as f64 + 1.5) * q;
    let steady_cycles = (depth / 4 + 1) as f64;
    let e_from = t0 + steady_cycles * period;
    let e_to = e_from + period;
    let t_stop = (e_to + 0.25 * period).max(t_sample + 0.5 * period);
    let step = period / 200.0;

    let mut out = String::with_capacity(16 * 1024);
    let _ = writeln!(
        out,
        "* Live ngspice R4LAL-2W testbench: {sub} (reverse={reverse}, depth={depth}, scratch={})",
        net.scratch_inputs.len()
    );
    out.push_str(pdk_header);
    let _ = writeln!(out, ".temp {}", dut.temp_c);
    let solver = if dut.klu { "klu " } else { "" };
    let _ = writeln!(
        out,
        ".option {solver}method=gear maxord=2 gmin=1e-14 reltol={0:e} abstol={1:e}\n",
        dut.reltol,
        dut.reltol * 1e-9
    );
    out.push_str(dut.text);
    out.push('\n');

    let _ = writeln!(
        out,
        "Vvdd vdd 0 PWL(0 0 {:.6e} {:.6})",
        0.01 * period,
        vdd_v
    );
    out.push_str("Vvss vss 0 DC 0\n");
    let _ = writeln!(
        out,
        "Vld ld 0 PULSE(0 {:.6} {:.6e} {:.6e} {:.6e} {:.6e} {:.6e})",
        vdd_v,
        t0,
        0.002 * period,
        0.002 * period,
        2.0 * q - 0.002 * period,
        period
    );
    out.push_str("Bldb ldb 0 V = v(vdd) - v(ld)\n");

    for k in 0..4usize {
        let slot = if reverse {
            (launch_phase + 4 - k) % 4
        } else {
            k
        };
        let td = t0 + (slot as f64) * q;
        let _ = writeln!(
            out,
            "Vp{k}s p{k}s 0 PULSE(0 {:.6} {:.6e} {:.6e} {:.6e} {:.6e} {:.6e})",
            vdd_v, td, q, q, q, period
        );
        let _ = writeln!(out, "Vp{k} p{k}s p{k} DC 0");
    }

    let _ = write!(out, "Xdut p0 p1 p2 p3 vdd vss");
    for i in 0..net.inputs.len() {
        let _ = write!(out, " in_{i}_h in_{i}_l");
    }
    for k in 0..net.scratch_inputs.len() {
        let _ = write!(out, " scr_in_{k}_h scr_in_{k}_l");
    }
    for j in 0..net.outputs.len() {
        let _ = write!(out, " out_{j}_h out_{j}_l");
    }
    for k in 0..net.scratch_outputs.len() {
        let _ = write!(out, " scr_out_{k}_h scr_out_{k}_l");
    }
    let _ = writeln!(out, " {sub}");

    for i in 0..net.inputs.len() {
        let _ = writeln!(out, "C_in_{i}_h in_{i}_h 0 5f\nC_in_{i}_l in_{i}_l 0 5f");
    }
    for k in 0..net.scratch_inputs.len() {
        let _ = writeln!(
            out,
            "C_scr_in_{k}_h scr_in_{k}_h 0 5f\nC_scr_in_{k}_l scr_in_{k}_l 0 5f"
        );
    }
    for j in 0..net.outputs.len() {
        let _ = writeln!(
            out,
            "C_out_{j}_h out_{j}_h 0 5f\nC_out_{j}_l out_{j}_l 0 5f"
        );
    }
    for k in 0..net.scratch_outputs.len() {
        let _ = writeln!(
            out,
            "C_scr_out_{k}_h scr_out_{k}_h 0 5f\nC_scr_out_{k}_l scr_out_{k}_l 0 5f"
        );
    }

    let clk_seed = format!("p{launch_phase}");
    if reverse {
        for (j, &bit) in seed_bits.iter().enumerate() {
            emit_launch_tg(
                &mut out,
                &format!("p{j}"),
                &format!("out_{j}_h"),
                &format!("out_{j}_l"),
                &clk_seed,
                bit,
            );
        }
        for k in 0..net.scratch_outputs.len() {
            emit_launch_tg(
                &mut out,
                &format!("s{k}"),
                &format!("scr_out_{k}_h"),
                &format!("scr_out_{k}_l"),
                &clk_seed,
                false,
            );
        }
        for i in 0..net.inputs.len() {
            emit_recovery_sink(
                &mut out,
                &format!("p{i}"),
                &format!("in_{i}_h"),
                &format!("in_{i}_l"),
                0,
                3,
            );
        }
        for k in 0..net.scratch_inputs.len() {
            emit_recovery_sink(
                &mut out,
                &format!("s{k}"),
                &format!("scr_in_{k}_h"),
                &format!("scr_in_{k}_l"),
                0,
                3,
            );
        }
    } else {
        for (i, &bit) in seed_bits.iter().enumerate() {
            emit_launch_tg(
                &mut out,
                &format!("p{i}"),
                &format!("in_{i}_h"),
                &format!("in_{i}_l"),
                &clk_seed,
                bit,
            );
        }
        for k in 0..net.scratch_inputs.len() {
            emit_launch_tg(
                &mut out,
                &format!("s{k}"),
                &format!("scr_in_{k}_h"),
                &format!("scr_in_{k}_l"),
                &clk_seed,
                false,
            );
        }
        let p_prev = depth % 4;
        let p_sink = (depth + 1) % 4;
        for j in 0..net.outputs.len() {
            emit_recovery_sink(
                &mut out,
                &format!("p{j}"),
                &format!("out_{j}_h"),
                &format!("out_{j}_l"),
                p_prev,
                p_sink,
            );
        }
        for k in 0..net.scratch_outputs.len() {
            emit_recovery_sink(
                &mut out,
                &format!("s{k}"),
                &format!("scr_out_{k}_h"),
                &format!("scr_out_{k}_l"),
                p_prev,
                p_sink,
            );
        }
    }

    let (probe_prefix, probe_count, scr_prefix, scr_count) = if reverse {
        ("in", net.inputs.len(), "scr_in", net.scratch_inputs.len())
    } else {
        (
            "out",
            net.outputs.len(),
            "scr_out",
            net.scratch_outputs.len(),
        )
    };
    out.push_str(".save v(vdd) i(vvdd)");
    for k in 0..4 {
        let _ = write!(out, " v(p{k}) i(vp{k})");
    }
    for (prefix, count) in [(probe_prefix, probe_count), (scr_prefix, scr_count)] {
        for idx in 0..count {
            let _ = write!(out, " v({prefix}_{idx}_h) v({prefix}_{idx}_l)");
        }
    }
    out.push_str("\n.control\nset noaskquit\nset num_threads=1\n");
    let _ = writeln!(out, "tran {step:.6e} {t_stop:.6e} 0 {step:.6e}");
    for idx in 0..probe_count {
        let _ = writeln!(
            out,
            "meas tran v_{probe_prefix}_{idx}_h find v({probe_prefix}_{idx}_h) at={t_sample:.6e}"
        );
        let _ = writeln!(
            out,
            "meas tran v_{probe_prefix}_{idx}_l find v({probe_prefix}_{idx}_l) at={t_sample:.6e}"
        );
    }
    for k in 0..scr_count {
        let _ = writeln!(
            out,
            "meas tran v_{scr_prefix}_{k}_h find v({scr_prefix}_{k}_h) at={t_sample:.6e}"
        );
        let _ = writeln!(
            out,
            "meas tran v_{scr_prefix}_{k}_l find v({scr_prefix}_{k}_l) at={t_sample:.6e}"
        );
    }
    for k in 0..4usize {
        let _ = writeln!(
            out,
            "let pwr_p{k} = v(p{k})*i(vp{k})\n\
let ppos_p{k} = 0.5*(pwr_p{k}+abs(pwr_p{k}))\n\
meas tran e_net_p{k} integ pwr_p{k} from={e_from:.6e} to={e_to:.6e}\n\
meas tran e_del_p{k} integ ppos_p{k} from={e_from:.6e} to={e_to:.6e}"
        );
    }
    let _ = writeln!(
        out,
        "let pwr_vdd = -v(vdd)*i(vvdd)\nmeas tran e_vdd integ pwr_vdd from={e_from:.6e} to={e_to:.6e}"
    );
    out.push_str("quit\n.endc\n.end\n");
    Ok(out)
}
