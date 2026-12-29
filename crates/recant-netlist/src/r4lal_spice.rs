#![doc = "Transistor-level GF180MCU R4LAL-2W 4-phase bidirectional SPICE `.subckt` library and netlist emitter."]

use std::fmt::Write;

use crate::adiabatic_emit::sanitize_spice_ident;
use crate::r4lal::R4lalNetlist;

pub use crate::r4lal_spice_tb::{
    SpiceDut, emit_r4lal_spice_testbench, emit_r4lal_testbench_for_dut,
};

pub(crate) fn emit_mos(
    out: &mut String,
    name: &str,
    d: &str,
    g: &str,
    s: &str,
    pmos: bool,
    w_um: f64,
) {
    let (model, bulk) = if pmos {
        ("pmos_3p3", "vdd")
    } else {
        ("nmos_3p3", "vss")
    };
    let area = w_um * 0.48;
    let perim = 2.0 * (w_um + 0.48);
    let _ = writeln!(
        out,
        "M{name} {d} {g} {s} {bulk} {model} w={w_um:.3}u l=0.28u ad={area:.6}p as={area:.6}p pd={perim:.6}u ps={perim:.6}u"
    );
}

#[doc = "Emit the complete GF180MCU `nmos_3p3`/`pmos_3p3` R4LAL-2W bidirectional `.subckt` library."]
pub fn emit_r4lal_subckt_library() -> String {
    let mut out = String::with_capacity(12 * 1024);
    out.push_str(
        "* GF180MCU 3.3V R4LAL-2W 2-wire dual-rail bidirectional adiabatic cell library\n",
    );
    out.push_str("* Encoding: valid 0 => (w_l=phi, w_h=vss), valid 1 => (w_h=phi, w_l=vss), idle => (0, 0)\n\n");

    out.push_str(".subckt r4lal2w_core q0 q1 phi vdd vss\n");
    emit_mos(&mut out, "p0", "q0", "q1", "phi", true, 1.0);
    emit_mos(&mut out, "p1", "q1", "q0", "phi", true, 1.0);
    emit_mos(&mut out, "n0", "q0", "q1", "vss", false, 0.28);
    emit_mos(&mut out, "n1", "q1", "q0", "vss", false, 0.28);
    out.push_str(".ends r4lal2w_core\n\n");

    out.push_str(".subckt r4lal2w_drive1 q0 q1 a0 a1 phi vss\n");
    emit_mos(&mut out, "p0", "q0", "a0", "phi", false, 0.5);
    emit_mos(&mut out, "c0", "q0", "a1", "vss", false, 0.28);
    emit_mos(&mut out, "p1", "q1", "a1", "phi", false, 0.5);
    emit_mos(&mut out, "c1", "q1", "a0", "vss", false, 0.28);
    out.push_str(".ends r4lal2w_drive1\n\n");

    out.push_str(".subckt r4lal2w_drive_xor q0 q1 c0 c1 t0 t1 phi vss\n");
    emit_mos(&mut out, "pc0", "mc0", "c0", "phi", false, 0.8);
    emit_mos(&mut out, "pc1", "mc1", "c1", "phi", false, 0.8);
    emit_mos(&mut out, "p00", "q0", "t0", "mc0", false, 0.8);
    emit_mos(&mut out, "p11", "q0", "t1", "mc1", false, 0.8);
    emit_mos(&mut out, "p01", "q1", "t1", "mc0", false, 0.8);
    emit_mos(&mut out, "p10", "q1", "t0", "mc1", false, 0.8);
    emit_mos(&mut out, "kc0", "kc0", "c0", "vss", false, 0.4);
    emit_mos(&mut out, "kc1", "kc1", "c1", "vss", false, 0.4);
    emit_mos(&mut out, "k01", "q0", "t1", "kc0", false, 0.4);
    emit_mos(&mut out, "k10", "q0", "t0", "kc1", false, 0.4);
    emit_mos(&mut out, "k00", "q1", "t0", "kc0", false, 0.4);
    emit_mos(&mut out, "k11", "q1", "t1", "kc1", false, 0.4);
    out.push_str(".ends r4lal2w_drive_xor\n\n");

    out.push_str(".subckt r4lal2w_drive_mux q0 q1 c0 c1 a0 a1 b0 b1 phi vss\n");
    emit_mos(&mut out, "pc0", "mc0", "c0", "phi", false, 0.8);
    emit_mos(&mut out, "pc1", "mc1", "c1", "phi", false, 0.8);
    emit_mos(&mut out, "p0a", "q0", "a0", "mc0", false, 0.8);
    emit_mos(&mut out, "p0b", "q0", "b0", "mc1", false, 0.8);
    emit_mos(&mut out, "p1a", "q1", "a1", "mc0", false, 0.8);
    emit_mos(&mut out, "p1b", "q1", "b1", "mc1", false, 0.8);
    emit_mos(&mut out, "kc0", "kc0", "c0", "vss", false, 0.4);
    emit_mos(&mut out, "kc1", "kc1", "c1", "vss", false, 0.4);
    emit_mos(&mut out, "k0a", "q0", "a1", "kc0", false, 0.4);
    emit_mos(&mut out, "k0b", "q0", "b1", "kc1", false, 0.4);
    emit_mos(&mut out, "k1a", "q1", "a0", "kc0", false, 0.4);
    emit_mos(&mut out, "k1b", "q1", "b0", "kc1", false, 0.4);
    out.push_str(".ends r4lal2w_drive_mux\n\n");

    out.push_str(".subckt r4lal2w_drive_ccnot q0 q1 c1_0 c1_1 c2_0 c2_1 t0 t1 phi vss\n");
    emit_mos(&mut out, "pa0", "m_id", "c1_0", "phi", false, 1.0);
    emit_mos(&mut out, "pa1", "m_c1", "c1_1", "phi", false, 1.0);
    emit_mos(&mut out, "pb0", "m_id", "c2_0", "m_c1", false, 1.0);
    emit_mos(&mut out, "pb1", "m_inv", "c2_1", "m_c1", false, 1.0);
    emit_mos(&mut out, "pq0a", "q0", "t0", "m_id", false, 1.0);
    emit_mos(&mut out, "pq0b", "q0", "t1", "m_inv", false, 1.0);
    emit_mos(&mut out, "pq1a", "q1", "t1", "m_id", false, 1.0);
    emit_mos(&mut out, "pq1b", "q1", "t0", "m_inv", false, 1.0);
    emit_mos(&mut out, "ka0", "k_id", "c1_0", "vss", false, 0.5);
    emit_mos(&mut out, "ka1", "k_c1", "c1_1", "vss", false, 0.5);
    emit_mos(&mut out, "kb0", "k_id", "c2_0", "k_c1", false, 0.5);
    emit_mos(&mut out, "kb1", "k_inv", "c2_1", "k_c1", false, 0.5);
    emit_mos(&mut out, "kq0a", "q0", "t1", "k_id", false, 0.5);
    emit_mos(&mut out, "kq0b", "q0", "t0", "k_inv", false, 0.5);
    emit_mos(&mut out, "kq1a", "q1", "t0", "k_id", false, 0.5);
    emit_mos(&mut out, "kq1b", "q1", "t1", "k_inv", false, 0.5);
    out.push_str(".ends r4lal2w_drive_ccnot\n\n");

    out.push_str(".subckt r4lal2w_drive_maj q0 q1 a0 a1 b0 b1 c0 c1 phi vss\n");
    emit_mos(&mut out, "pb0", "mb0", "b0", "phi", false, 1.0);
    emit_mos(&mut out, "pb1", "mb1", "b1", "phi", false, 1.0);
    emit_mos(&mut out, "p00", "q0", "c0", "mb0", false, 1.0);
    emit_mos(&mut out, "p11", "q1", "c1", "mb1", false, 1.0);
    emit_mos(&mut out, "p01", "mdif", "c1", "mb0", false, 1.0);
    emit_mos(&mut out, "p10", "mdif", "c0", "mb1", false, 1.0);
    emit_mos(&mut out, "pa0", "q0", "a0", "mdif", false, 1.0);
    emit_mos(&mut out, "pa1", "q1", "a1", "mdif", false, 1.0);
    emit_mos(&mut out, "kb0", "kb0", "b0", "vss", false, 0.5);
    emit_mos(&mut out, "kb1", "kb1", "b1", "vss", false, 0.5);
    emit_mos(&mut out, "k00", "q1", "c0", "kb0", false, 0.5);
    emit_mos(&mut out, "k11", "q0", "c1", "kb1", false, 0.5);
    emit_mos(&mut out, "k01", "kdif", "c1", "kb0", false, 0.5);
    emit_mos(&mut out, "k10", "kdif", "c0", "kb1", false, 0.5);
    emit_mos(&mut out, "ka0", "q1", "a0", "kdif", false, 0.5);
    emit_mos(&mut out, "ka1", "q0", "a1", "kdif", false, 0.5);
    out.push_str(".ends r4lal2w_drive_maj\n\n");

    out.push_str(
        ".subckt r4lal2w_buf a_h a_l q_h q_l phi_prev phi_cur vdd vss\n\
Xcore q_l q_h phi_cur vdd vss r4lal2w_core\n\
Xfwd q_l q_h a_l a_h phi_cur vss r4lal2w_drive1\n\
Xrev a_l a_h q_l q_h phi_prev vss r4lal2w_drive1\n\
.ends r4lal2w_buf\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_inv a_h a_l q_h q_l phi_prev phi_cur vdd vss\n\
Xcore q_l q_h phi_cur vdd vss r4lal2w_core\n\
Xfwd q_l q_h a_h a_l phi_cur vss r4lal2w_drive1\n\
Xrev a_l a_h q_h q_l phi_prev vss r4lal2w_drive1\n\
.ends r4lal2w_inv\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_swap a_h a_l b_h b_l ao_h ao_l bo_h bo_l phi_prev phi_cur vdd vss\n\
Xca ao_l ao_h phi_cur vdd vss r4lal2w_core\n\
Xcb bo_l bo_h phi_cur vdd vss r4lal2w_core\n\
Xfa ao_l ao_h b_l b_h phi_cur vss r4lal2w_drive1\n\
Xfb bo_l bo_h a_l a_h phi_cur vss r4lal2w_drive1\n\
Xra a_l a_h bo_l bo_h phi_prev vss r4lal2w_drive1\n\
Xrb b_l b_h ao_l ao_h phi_prev vss r4lal2w_drive1\n\
.ends r4lal2w_swap\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_cnot c_h c_l t_h t_l co_h co_l to_h to_l phi_prev phi_cur vdd vss\n\
Xcc co_l co_h phi_cur vdd vss r4lal2w_core\n\
Xct to_l to_h phi_cur vdd vss r4lal2w_core\n\
Xfc co_l co_h c_l c_h phi_cur vss r4lal2w_drive1\n\
Xft to_l to_h c_l c_h t_l t_h phi_cur vss r4lal2w_drive_xor\n\
Xrc c_l c_h co_l co_h phi_prev vss r4lal2w_drive1\n\
Xrt t_l t_h co_l co_h to_l to_h phi_prev vss r4lal2w_drive_xor\n\
.ends r4lal2w_cnot\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_toffoli c1_h c1_l c2_h c2_l t_h t_l c1o_h c1o_l c2o_h c2o_l to_h to_l phi_prev phi_cur vdd vss\n\
Xcc1 c1o_l c1o_h phi_cur vdd vss r4lal2w_core\n\
Xcc2 c2o_l c2o_h phi_cur vdd vss r4lal2w_core\n\
Xct to_l to_h phi_cur vdd vss r4lal2w_core\n\
Xfc1 c1o_l c1o_h c1_l c1_h phi_cur vss r4lal2w_drive1\n\
Xfc2 c2o_l c2o_h c2_l c2_h phi_cur vss r4lal2w_drive1\n\
Xft to_l to_h c1_l c1_h c2_l c2_h t_l t_h phi_cur vss r4lal2w_drive_ccnot\n\
Xrc1 c1_l c1_h c1o_l c1o_h phi_prev vss r4lal2w_drive1\n\
Xrc2 c2_l c2_h c2o_l c2o_h phi_prev vss r4lal2w_drive1\n\
Xrt t_l t_h c1o_l c1o_h c2o_l c2o_h to_l to_h phi_prev vss r4lal2w_drive_ccnot\n\
.ends r4lal2w_toffoli\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_fredkin c_h c_l a_h a_l b_h b_l co_h co_l ao_h ao_l bo_h bo_l phi_prev phi_cur vdd vss\n\
Xcc co_l co_h phi_cur vdd vss r4lal2w_core\n\
Xca ao_l ao_h phi_cur vdd vss r4lal2w_core\n\
Xcb bo_l bo_h phi_cur vdd vss r4lal2w_core\n\
Xfc co_l co_h c_l c_h phi_cur vss r4lal2w_drive1\n\
Xfa ao_l ao_h c_l c_h a_l a_h b_l b_h phi_cur vss r4lal2w_drive_mux\n\
Xfb bo_l bo_h c_l c_h b_l b_h a_l a_h phi_cur vss r4lal2w_drive_mux\n\
Xrc c_l c_h co_l co_h phi_prev vss r4lal2w_drive1\n\
Xra a_l a_h co_l co_h ao_l ao_h bo_l bo_h phi_prev vss r4lal2w_drive_mux\n\
Xrb b_l b_h co_l co_h bo_l bo_h ao_l ao_h phi_prev vss r4lal2w_drive_mux\n\
.ends r4lal2w_fredkin\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_cuccaro_maj a_h a_l b_h b_l c_h c_l maj_h maj_l ab_h ab_l ac_h ac_l phi_prev phi_cur vdd vss\n\
Xcm maj_l maj_h phi_cur vdd vss r4lal2w_core\n\
Xcab ab_l ab_h phi_cur vdd vss r4lal2w_core\n\
Xcac ac_l ac_h phi_cur vdd vss r4lal2w_core\n\
Xfm maj_l maj_h a_l a_h b_l b_h c_l c_h phi_cur vss r4lal2w_drive_maj\n\
Xfab ab_l ab_h a_l a_h b_l b_h phi_cur vss r4lal2w_drive_xor\n\
Xfac ac_l ac_h a_l a_h c_l c_h phi_cur vss r4lal2w_drive_xor\n\
Xra a_l a_h ab_l ab_h ac_l ac_h maj_l maj_h phi_prev vss r4lal2w_drive_ccnot\n\
Xrb b_l b_h ab_l ab_h ac_h ac_l maj_l maj_h phi_prev vss r4lal2w_drive_ccnot\n\
Xrc c_l c_h ac_l ac_h ab_h ab_l maj_l maj_h phi_prev vss r4lal2w_drive_ccnot\n\
.ends r4lal2w_cuccaro_maj\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_cuccaro_uma m_h m_l ab_h ab_l ac_h ac_l a_h a_l s_h s_l c_h c_l phi_prev phi_cur vdd vss\n\
Xca a_l a_h phi_cur vdd vss r4lal2w_core\n\
Xcs s_l s_h phi_cur vdd vss r4lal2w_core\n\
Xcc c_l c_h phi_cur vdd vss r4lal2w_core\n\
Xfa a_l a_h ab_l ab_h ac_l ac_h m_l m_h phi_cur vss r4lal2w_drive_ccnot\n\
Xfs s_h s_l ab_h ab_l ac_h ac_l m_l m_h phi_cur vss r4lal2w_drive_ccnot\n\
Xfc c_l c_h ab_h ab_l ac_l ac_h m_l m_h phi_cur vss r4lal2w_drive_ccnot\n\
Xrm m_l m_h a_l a_h s_h s_l c_l c_h phi_prev vss r4lal2w_drive_maj\n\
Xrab ab_l ab_h s_l s_h c_l c_h phi_prev vss r4lal2w_drive_xor\n\
Xrac ac_l ac_h a_l a_h c_l c_h phi_prev vss r4lal2w_drive_xor\n\
.ends r4lal2w_cuccaro_uma\n\n",
    );

    out.push_str(
        ".subckt r4lal2w_mux s_h s_l a_h a_l b_h b_l so_h so_l q_h q_l d_h d_l phi_prev phi_cur vdd vss\n\
Xcs so_l so_h phi_cur vdd vss r4lal2w_core\n\
Xcq q_l q_h phi_cur vdd vss r4lal2w_core\n\
Xcd d_l d_h phi_cur vdd vss r4lal2w_core\n\
Xfs so_l so_h s_l s_h phi_cur vss r4lal2w_drive1\n\
Xfq q_l q_h s_l s_h a_l a_h b_l b_h phi_cur vss r4lal2w_drive_mux\n\
Xfd d_l d_h a_l a_h b_l b_h phi_cur vss r4lal2w_drive_xor\n\
Xrs s_l s_h so_l so_h phi_prev vss r4lal2w_drive1\n\
Xra a_l a_h so_l so_h d_l d_h q_l q_h phi_prev vss r4lal2w_drive_ccnot\n\
Xrb b_l b_h so_h so_l d_l d_h q_l q_h phi_prev vss r4lal2w_drive_ccnot\n\
.ends r4lal2w_mux\n\n",
    );

    out
}

#[doc = "SPICE base name of every wire: `in_i`, `scr_in_k`, `out_j`, `scr_out_k`, or `w_id`."]
pub fn wire_port_bases(net: &R4lalNetlist) -> Vec<String> {
    let mut names: Vec<String> = (0..net.wires.len()).map(|id| format!("w_{id}")).collect();
    for (wires, tag) in [
        (&net.scratch_outputs, "scr_out"),
        (&net.outputs, "out"),
        (&net.scratch_inputs, "scr_in"),
        (&net.inputs, "in"),
    ] {
        for (k, &w) in wires.iter().enumerate() {
            names[w] = format!("{tag}_{k}");
        }
    }
    names
}

#[doc = "Emit a complete, symmetric GF180MCU transistor-level 4-phase R4LAL-2W SPICE netlist exposing scratch ports for bidirectional operation."]
pub fn emit_r4lal_spice(net: &R4lalNetlist, subckt: &str) -> String {
    let mut out = emit_r4lal_subckt_library();
    out.push_str(&emit_r4lal_top_subckt(net, subckt));
    out
}

#[doc = "Emit only the top-level `.subckt` of `net`, to be combined with any library defining the R4LAL-2W cell subcircuits."]
pub fn emit_r4lal_top_subckt(net: &R4lalNetlist, subckt: &str) -> String {
    let sub = sanitize_spice_ident(subckt);
    let mut in_map = vec![None; net.wires.len()];
    for (i, &w) in net.inputs.iter().enumerate() {
        in_map[w] = Some(i);
    }
    let mut scr_in_map = vec![None; net.wires.len()];
    for (k, &w) in net.scratch_inputs.iter().enumerate() {
        scr_in_map[w] = Some(k);
    }
    let bases = wire_port_bases(net);
    let rails = |id: usize| (format!("{}_h", bases[id]), format!("{}_l", bases[id]));

    let mut out = String::new();
    let _ = writeln!(
        out,
        "* R4LAL-2W 4-phase dual-rail adiabatic subcircuit: {sub} | stages={} | cells={} | fets={} | scratch={} | zero_garbage={}",
        net.metrics.stage_count,
        net.metrics.cell_count,
        net.metrics.transistor_count,
        net.scratch_inputs.len(),
        net.zero_garbage
    );
    let _ = write!(out, ".subckt {sub} p0 p1 p2 p3 vdd vss");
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
    out.push('\n');

    for (idx, &w) in net.inputs.iter().chain(&net.scratch_inputs).enumerate() {
        let (rh, rl) = rails(w);
        let _ = writeln!(out, "X_s0_core_{idx} {rl} {rh} p0 vdd vss r4lal2w_core");
    }

    for cell in &net.cells {
        let p_prev = (cell.stage - 1) % 4;
        let p_cur = cell.phase.index();
        let _ = write!(out, "X_s{}_l{}_c{}", cell.stage, cell.bit_lane, cell.id);
        for &w in &cell.inputs {
            let (rh, rl) = rails(w);
            let _ = write!(out, " {rh} {rl}");
        }
        for &w in &cell.outputs {
            let (rh, rl) = rails(w);
            let _ = write!(out, " {rh} {rl}");
        }
        let _ = writeln!(out, " p{p_prev} p{p_cur} vdd vss {}", cell.kind.cell_name());
    }

    for (j, &w) in net.outputs.iter().enumerate() {
        if let Some(i) = in_map[w] {
            let _ = writeln!(out, "V_thru_{j}_h in_{i}_h out_{j}_h 0");
            let _ = writeln!(out, "V_thru_{j}_l in_{i}_l out_{j}_l 0");
        }
    }
    for (k, &w) in net.scratch_outputs.iter().enumerate() {
        if let Some(si) = scr_in_map[w] {
            let _ = writeln!(out, "V_thru_scr_{k}_h scr_in_{si}_h scr_out_{k}_h 0");
            let _ = writeln!(out, "V_thru_scr_{k}_l scr_in_{si}_l scr_out_{k}_l 0");
        }
    }

    let _ = writeln!(out, ".ends {sub}");
    out
}
