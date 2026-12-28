#![doc = "Dual-node (GF180MCU BSIM4 and ASAP7 7 nm BSIM-CMG OSDI) netlist emitters for R4LAL-v2 reversible ALU cells and pilot ring."]

use std::fmt::Write as _;

use super::maj_cell::emit_maj_core;
use super::orbit::{
    MajSymKind, expected_q2_stage, expected_xor2_stage, is_q2_or_xor2_active, prev_word,
};
use super::spec::{AluCell, ProcessNode};

#[doc = "Descriptor of one dual-rail symbol pair inside a stage for live waveform verification."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolNode {
    #[doc = "Pipeline stage index `0..4`."]
    pub stage: usize,
    #[doc = "Active-high net name."]
    pub hi: String,
    #[doc = "Active-low net name."]
    pub lo: String,
    #[doc = "Encoded symbol locator used to compute expected rail value at any cycle."]
    pub key: SymbolKey,
}

#[doc = "Semantic symbol key identifying when a dual-rail pair should be active."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKey {
    #[doc = "Q2 Fredkin or XOR2 dual-CNOT symbol `(bit, ctrl, val)`."]
    Indexed {
        #[doc = "Data bit index."]
        bit: usize,
        #[doc = "Control condition (`-1` unconditional, `0` or `1` conditioned)."]
        ctrl: i8,
        #[doc = "Logic value `0` or `1`."]
        val: u8,
    },
    #[doc = "2-TG-depth joint-symbol Cuccaro MAJ symbol `(kind, k0, k1)`."]
    Maj {
        #[doc = "Symbol category inside the stage."]
        kind: MajSymKind,
        #[doc = "Primary value bit."]
        k0: u8,
        #[doc = "Secondary value bit for joint pairs."]
        k1: u8,
    },
}

#[doc = "Generated reversible core sub-netlist ready for clock attachment."]
#[derive(Clone, Debug)]
pub struct CoreNetlist {
    #[doc = "SPICE device and capacitance statements."]
    pub body: String,
    #[doc = "Number of MOS instances emitted in the core deck (parallel copies scale via GF180 `m` or ASAP7 `nfin`)."]
    pub mos_instances: usize,
    #[doc = "All dual-rail symbol pairs across stages `0..4`."]
    pub symbols: Vec<SymbolNode>,
}

pub(super) struct MosEmitter {
    node: ProcessNode,
    pub(super) count: usize,
    pub(super) out: String,
}

impl MosEmitter {
    pub(super) fn new(node: ProcessNode) -> Self {
        Self {
            node,
            count: 0,
            out: String::with_capacity(64 * 1024),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn gf180_mos(
        &mut self,
        d: &str,
        g: &str,
        s: &str,
        pmos: bool,
        w_um: f64,
        m: usize,
        bulk: &str,
    ) {
        self.count += 1;
        let fingers = ((w_um - 1.0e-5) / 30.0).floor().max(0.0) as usize + 1;
        let wf = w_um / fingers as f64;
        let mf = m * fingers;
        let area = wf * 0.48;
        let perim = 2.0 * (wf + 0.48);
        let model = if pmos { "pmos_3p3" } else { "nmos_3p3" };
        let _ = writeln!(
            self.out,
            "M{} {d} {g} {s} {bulk} {model} w={wf:.9}u l=0.28u ad={area:.9}p as={area:.9}p pd={perim:.9}u ps={perim:.9}u m={mf}",
            self.count
        );
    }

    pub(super) fn asap7_mos(
        &mut self,
        d: &str,
        g: &str,
        s: &str,
        pmos: bool,
        nfin: usize,
        bulk: &str,
    ) {
        self.count += 1;
        let model = if pmos { "pmos_lvt" } else { "nmos_lvt" };
        let _ = writeln!(
            self.out,
            "N{} {d} {g} {s} {bulk} {model} L=2e-8 nfin={}",
            self.count,
            nfin.max(1)
        );
    }

    pub(super) fn unit_tg_mos(
        &mut self,
        d: &str,
        g: &str,
        s: &str,
        pmos: bool,
        copies: usize,
        bulk: &str,
    ) {
        match self.node {
            ProcessNode::Gf180mcu => {
                let w = if pmos { 1.0 } else { 0.5 };
                self.gf180_mos(d, g, s, pmos, w, copies, bulk);
            }
            ProcessNode::Asap7 => self.asap7_mos(d, g, s, pmos, 2 * copies, bulk),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn unit_keeper_mos(
        &mut self,
        d: &str,
        g: &str,
        s: &str,
        pmos: bool,
        copies: usize,
        scale: u32,
        bulk: &str,
    ) {
        match self.node {
            ProcessNode::Gf180mcu => {
                let base = if pmos { 0.56 } else { 0.28 };
                self.gf180_mos(d, g, s, pmos, base * f64::from(scale), copies, bulk);
            }
            ProcessNode::Asap7 => {
                self.asap7_mos(d, g, s, pmos, copies * scale as usize, bulk);
            }
        }
    }

    pub(super) fn wire_cap(&mut self, net: &str, c_ff: f64) {
        let _ = writeln!(self.out, "C_{net} {net} 0 {c_ff:.6}f");
    }
}

#[doc = "Emit the reversible core netlist for `cell` on `node` with 4-stage tracking launch ports."]
pub fn emit_core(
    node: ProcessNode,
    cell: AluCell,
    copies: usize,
    init_word: u8,
    c_wire_ff: f64,
    clk_prefix: &str,
    four_stage_track: bool,
) -> CoreNetlist {
    match cell {
        AluCell::Q2Fredkin => emit_indexed_core(
            node,
            AluCell::Q2Fredkin,
            3,
            copies,
            init_word,
            c_wire_ff,
            clk_prefix,
            four_stage_track,
        ),
        AluCell::Xor2Cnot => emit_indexed_core(
            node,
            AluCell::Xor2Cnot,
            2,
            copies,
            init_word,
            c_wire_ff,
            clk_prefix,
            four_stage_track,
        ),
        AluCell::CuccaroMaj => emit_maj_core(
            node,
            copies,
            init_word,
            c_wire_ff,
            clk_prefix,
            four_stage_track,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_indexed_core(
    node: ProcessNode,
    cell: AluCell,
    nbits: usize,
    copies: usize,
    init_word: u8,
    c_wire_ff: f64,
    clk_prefix: &str,
    four_stage_track: bool,
) -> CoreNetlist {
    let mut em = MosEmitter::new(node);
    let mut symbols = Vec::new();
    let pfx = if cell == AluCell::Q2Fredkin { "s" } else { "x" };
    let cap = c_wire_ff * copies as f64;
    let ctrl_list = |st: usize, b: usize| -> &'static [i8] {
        let cbi = if st == 1 {
            Some(0usize)
        } else if st == 3 {
            Some(1usize)
        } else {
            None
        };
        if cbi.is_some_and(|c| c != b) {
            &[0, 1]
        } else {
            &[-1]
        }
    };
    let name_pair = |st: usize, b: usize, c: i8, z: u8| -> (String, String) {
        let base = format!("{pfx}{st}b{b}c{}z{z}", c + 1);
        (format!("{base}h"), format!("{base}l"))
    };

    for st in 0..4 {
        for b in 0..nbits {
            for &c in ctrl_list(st, b) {
                for z in 0..=1u8 {
                    let (hi, lo) = name_pair(st, b, c, z);
                    em.wire_cap(&hi, cap);
                    em.wire_cap(&lo, cap);
                    symbols.push(SymbolNode {
                        stage: st,
                        hi,
                        lo,
                        key: SymbolKey::Indexed {
                            bit: b,
                            ctrl: c,
                            val: z,
                        },
                    });
                }
            }
        }
    }

    for st in 0..4 {
        let cbi = if st == 1 {
            Some(0usize)
        } else if st == 3 {
            Some(1usize)
        } else {
            None
        };
        for b in 0..nbits {
            for &c in ctrl_list(st, b) {
                for z in 0..=1u8 {
                    let (qh, ql) = name_pair(st, b, c, z);
                    let (sh, sl) = if c >= 0 {
                        name_pair(st, cbi.unwrap_or(0), -1, c as u8)
                    } else {
                        (
                            format!("{clk_prefix}{st}"),
                            format!("{clk_prefix}{}", (st + 2) % 4),
                        )
                    };
                    for nb in [(st + 3) % 4, (st + 1) % 4] {
                        for &cc in ctrl_list(nb, b) {
                            let (u, zn) = if cell == AluCell::Q2Fredkin {
                                let u = if (st == 1 && nb == 2 && c == 1)
                                    || (st == 2 && nb == 1 && cc == 1)
                                {
                                    3 - b
                                } else if (st == 3 && nb == 0 && c == 1)
                                    || (st == 0 && nb == 3 && cc == 1)
                                {
                                    2 - b
                                } else {
                                    b
                                };
                                (u, z)
                            } else {
                                let flip = (st == 1 && nb == 2 && c == 1)
                                    || (st == 2 && nb == 1 && cc == 1)
                                    || (st == 3 && nb == 0 && c == 1)
                                    || (st == 0 && nb == 3 && cc == 1);
                                (b, if flip { 1 - z } else { z })
                            };
                            let (eh, el) = name_pair(nb, u, cc, zn);
                            let (dh, dl) = name_pair(nb, u, cc, 1 - zn);
                            em.unit_tg_mos(&qh, &eh, &sh, false, copies, "0");
                            em.unit_tg_mos(&qh, &el, &sh, true, copies, "vdd");
                            em.unit_tg_mos(&ql, &eh, &sl, false, copies, "0");
                            em.unit_tg_mos(&ql, &el, &sl, true, copies, "vdd");
                            em.unit_keeper_mos(&qh, &dh, "0", false, copies, 1, "0");
                            em.unit_keeper_mos(&ql, &dl, "vdd", true, copies, 1, "vdd");
                        }
                    }
                }
            }
        }
    }

    let prev = prev_word(cell, init_word);
    for sym in &symbols {
        let st = sym.stage;
        if !four_stage_track && st != 0 && st != 3 {
            continue;
        }
        let w_seed = if st == 0 { init_word } else { prev };
        let good = match sym.key {
            SymbolKey::Indexed { bit, ctrl, val } => {
                if cell == AluCell::Q2Fredkin {
                    let bits = expected_q2_stage(w_seed, 0, st);
                    is_q2_or_xor2_active(st, bit, ctrl, val, &bits)
                } else {
                    let bits = expected_xor2_stage(w_seed, 0, st);
                    is_q2_or_xor2_active(st, bit, ctrl, val, &bits)
                }
            }
            SymbolKey::Maj { .. } => false,
        };
        let (sh, sl) = if four_stage_track {
            if good {
                (
                    format!("{clk_prefix}{st}"),
                    format!("{clk_prefix}{}", (st + 2) % 4),
                )
            } else {
                ("0".into(), "vdd".into())
            }
        } else if good {
            ("vdd".into(), "0".into())
        } else {
            ("0".into(), "vdd".into())
        };
        em.unit_tg_mos(&sym.hi, "ld", &sh, false, copies, "0");
        em.unit_tg_mos(&sym.hi, "ldb", &sh, true, copies, "vdd");
        em.unit_tg_mos(&sym.lo, "ld", &sl, false, copies, "0");
        em.unit_tg_mos(&sym.lo, "ldb", &sl, true, copies, "vdd");
    }

    CoreNetlist {
        body: em.out,
        mos_instances: em.count,
        symbols,
    }
}

#[doc = "Emit the 1-bit toggling pilot ring that sustains the autonomous 4-inductor star tank."]
pub fn emit_pilot_ring(
    node: ProcessNode,
    pilot_copies: usize,
    pmos_keeper_scale: u32,
    c_wire_ff: f64,
    start_index: usize,
) -> (String, usize) {
    if pilot_copies == 0 {
        return (String::new(), start_index);
    }
    let mut em = MosEmitter::new(node);
    em.count = start_index;
    let cap = c_wire_ff * pilot_copies as f64;
    for j in 0..4usize {
        for z in 0..=1usize {
            for (idx, rail) in ['h', 'l'].into_iter().enumerate() {
                let pmos_rail = idx == 1;
                let nd = format!("u{j}b{z}{rail}");
                let src = format!("d{}", (j + 2 * idx) % 4);
                em.wire_cap(&nd, cap);
                for u in [(j + 3) % 4, (j + 1) % 4] {
                    let flip = usize::from(j.abs_diff(u) == 3);
                    let a = z ^ flip;
                    let eh = format!("u{u}b{a}h");
                    let el = format!("u{u}b{a}l");
                    let dis = format!("u{u}b{}{rail}", 1 - a);
                    em.unit_tg_mos(&nd, &eh, &src, false, pilot_copies, "0");
                    em.unit_tg_mos(&nd, &el, &src, true, pilot_copies, "osc");
                    let k_scale = if pmos_rail { pmos_keeper_scale } else { 1 };
                    let k_src = if pmos_rail { "osc" } else { "0" };
                    em.unit_keeper_mos(&nd, &dis, k_src, pmos_rail, pilot_copies, k_scale, k_src);
                }
                let dat = if z == usize::from(j == 0) {
                    src
                } else if pmos_rail {
                    "osc".into()
                } else {
                    "0".into()
                };
                em.unit_tg_mos(&nd, "ld", &dat, false, pilot_copies, "0");
                em.unit_tg_mos(&nd, "ldb", &dat, true, pilot_copies, "osc");
            }
        }
    }
    (em.out, em.count)
}
