#![doc = "Matched static CMOS reference decks for Q2 Fredkin, XOR2 CNOT, and Cuccaro MAJ reversible primitives across GF180MCU and ASAP7."]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::gf180_r4lal::sha256_hex;

use super::orbit::{advance_word, fredkin_a, fredkin_b, unpack3};
use super::spec::{AluCell, Corner, ProcessNode, norm_bits};
use super::{MAX_DECK_BYTES, R4lalV2Error};

#[doc = "Validated specification for a matched static CMOS reference control."]
#[derive(Clone, Debug, PartialEq)]
pub struct CmosRefSpec {
    #[doc = "Human-readable preset label."]
    pub label: String,
    #[doc = "Target semiconductor process node."]
    pub node: ProcessNode,
    #[doc = "Matched primitive (`Q2Fredkin`, `Xor2Cnot`, or `CuccaroMaj`)."]
    pub cell: AluCell,
    #[doc = "PVT corner."]
    pub corner: Corner,
    #[doc = "Supply voltage in volts."]
    pub vdd_v: f64,
    #[doc = "Clock frequency in Hz."]
    pub freq_hz: f64,
    #[doc = "Per-net wiring capacitance in fF."]
    pub c_wire_ff: f64,
}

impl CmosRefSpec {
    #[doc = "Validate CMOS reference parameters."]
    pub fn validate(&self) -> Result<(), R4lalV2Error> {
        use R4lalV2Error::InvalidParameter;
        if self.label.is_empty()
            || self.label.len() > 64
            || !self
                .label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(InvalidParameter("label"));
        }
        let (v_lo, v_hi) = match self.node {
            ProcessNode::Gf180mcu => (1.0, 3.3),
            ProcessNode::Asap7 => (0.55, 0.90),
        };
        if !self.vdd_v.is_finite() || self.vdd_v < v_lo || self.vdd_v > v_hi {
            return Err(InvalidParameter("vdd_v"));
        }
        let (f_lo, f_hi) = match self.node {
            ProcessNode::Gf180mcu => (1.0e5, 5.0e6),
            ProcessNode::Asap7 => (5.0e7, 2.5e9),
        };
        if !self.freq_hz.is_finite() || self.freq_hz < f_lo || self.freq_hz > f_hi {
            return Err(InvalidParameter("freq_hz"));
        }
        if !self.c_wire_ff.is_finite() || self.c_wire_ff < 0.0 || self.c_wire_ff > 50.0 {
            return Err(InvalidParameter("c_wire_ff"));
        }
        Ok(())
    }

    #[doc = "Stable 16-hex-character SHA-256 fingerprint covering every validated parameter of this CMOS reference."]
    pub fn spec_fingerprint(&self) -> String {
        let p = format!(
            "cmos|{}|{}|{}|{}|{:x}|{:x}|{:x}",
            self.label,
            self.node.slug(),
            self.cell.slug(),
            self.corner.slug(),
            norm_bits(self.vdd_v),
            norm_bits(self.freq_hz),
            norm_bits(self.c_wire_ff),
        );
        sha256_hex(p.as_bytes())[..16].to_string()
    }

    #[doc = "Deterministic run identifier for this CMOS reference."]
    pub fn run_id(&self) -> String {
        format!(
            "cmos_v2_{}_{}_{}_{}_h{}",
            self.node.slug(),
            self.cell.slug(),
            self.corner.slug(),
            self.label,
            self.spec_fingerprint()
        )
    }

    #[doc = "Deterministic SPICE title line matched strictly by log verification."]
    pub fn deck_title(&self) -> String {
        format!("recant_cmos_v2 {}", self.run_id())
    }
}

#[doc = "Emit the complete matched static CMOS control SPICE deck."]
pub fn build_cmos_ref_deck(
    spec: &CmosRefSpec,
    model_header: &str,
    osdi_path: Option<&Path>,
) -> Result<(String, usize), R4lalV2Error> {
    spec.validate()?;
    let tper = 1.0 / spec.freq_hz;
    let tr = match spec.node {
        ProcessNode::Gf180mcu => 2.0e-9,
        ProcessNode::Asap7 => (0.02 * tper).min(20.0e-12),
    };
    let mut out = String::with_capacity(16 * 1024);
    let _ = writeln!(out, "* {}", spec.deck_title());
    out.push_str(model_header);
    let temp = spec.corner.temp_c(spec.node);
    let (gmin, abstol) = match spec.node {
        ProcessNode::Gf180mcu => ("1e-14", "1e-14"),
        ProcessNode::Asap7 => ("1e-18", "1e-15"),
    };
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
        "Vck ref 0 PULSE(0 {:.6} {:.9e} {tr:.9e} {tr:.9e} {:.9e} {tper:.9e})",
        spec.vdd_v,
        0.5 * tper,
        0.5 * tper - tr
    );
    let _ = writeln!(
        out,
        "Vld ld 0 PWL(0 0 {:.9e} {:.6} {:.9e} {:.6} {:.9e} 0)",
        0.04 * tper,
        spec.vdd_v,
        0.68 * tper,
        spec.vdd_v,
        0.69 * tper
    );
    let _ = writeln!(
        out,
        "Vldb ldb 0 PWL(0 0 {:.9e} 0 {:.9e} {:.6})",
        0.68 * tper,
        0.69 * tper,
        spec.vdd_v
    );

    let mut bld = CmosBuilder::new(spec.node);
    bld.inv("ckb", "ref");
    bld.inv("ck", "ckb");

    let (save_nets, meas_cycles, ops_div) = match spec.cell {
        AluCell::Q2Fredkin => {
            emit_cmos_q2(&mut bld);
            ("v(a0) v(a1) v(a2) v(b0) v(b1) v(b2)", 9usize, 18.0)
        }
        AluCell::Xor2Cnot => {
            emit_cmos_xor2(&mut bld);
            ("v(a0) v(a1) v(b0) v(b1)", 9usize, 18.0)
        }
        AluCell::CuccaroMaj => {
            emit_cmos_maj(&mut bld);
            ("v(q0) v(q1) v(q2)", 6usize, 6.0)
        }
    };

    out.push_str(&bld.body);
    for net in &bld.internal {
        let _ = writeln!(out, "C_{net} {net} 0 {:.6}f", spec.c_wire_ff);
    }
    let _ = writeln!(out, ".save v(vdd) i(vvdd) v(ref) i(vck) {save_nets}");

    let step = match spec.node {
        ProcessNode::Gf180mcu => 2.0e-9,
        ProcessNode::Asap7 => tper / 200.0,
    };
    let stop_cycles = meas_cycles + 5;
    let t_stop = stop_cycles as f64 * tper;
    let t_from = 2.25 * tper;
    let t_to = (2.25 + meas_cycles as f64) * tper;

    out.push_str(".control\n");
    if let Some(osdi) = osdi_path {
        let _ = writeln!(out, "pre_osdi {}", osdi.display());
    }
    out.push_str("set noaskquit\nset num_threads=1\nset numdgt=15\n");
    let _ = writeln!(out, "tran {step:.9e} {t_stop:.9e} 0 {step:.9e}");
    out.push_str("let p_vdd = -v(vdd)*i(vvdd)\n");
    out.push_str("let p_ck = -v(ref)*i(vck)\n");
    let _ = writeln!(out, "meas tran cm_tstop max time");
    let _ = writeln!(
        out,
        "meas tran cm_vdd_e integ p_vdd from={t_from:.9e} to={t_to:.9e}"
    );
    let _ = writeln!(
        out,
        "meas tran cm_ck_e integ p_ck from={t_from:.9e} to={t_to:.9e}"
    );
    let _ = writeln!(out, "let cm_ops = {ops_div:.1}");
    out.push_str("let cm_err = 0\n");

    emit_cmos_checks(&mut out, spec.cell, spec.vdd_v, tper, meas_cycles);
    out.push_str("print cm_err cm_ops\nquit\n.endc\n.end\n");
    if out.len() > MAX_DECK_BYTES {
        return Err(R4lalV2Error::DeckTooLarge);
    }
    Ok((out, bld.count))
}

struct CmosBuilder {
    node: ProcessNode,
    count: usize,
    internal: BTreeSet<String>,
    body: String,
}

impl CmosBuilder {
    fn new(node: ProcessNode) -> Self {
        Self {
            node,
            count: 0,
            internal: BTreeSet::new(),
            body: String::with_capacity(8 * 1024),
        }
    }

    fn fet(&mut self, d: &str, g: &str, s: &str, pmos: bool) {
        self.count += 1;
        self.internal.insert(d.to_string());
        match self.node {
            ProcessNode::Gf180mcu => {
                let (bulk, w, m) = if pmos {
                    ("vdd", 1.0, "pmos_3p3")
                } else {
                    ("0", 0.5, "nmos_3p3")
                };
                let area = w * 0.48;
                let perim = 2.0 * (w + 0.48);
                let _ = writeln!(
                    self.body,
                    "M{} {d} {g} {s} {bulk} {m} w={w:.6}u l=0.28u ad={area:.6}p as={area:.6}p pd={perim:.6}u ps={perim:.6}u",
                    self.count
                );
            }
            ProcessNode::Asap7 => {
                let (m, bulk) = if pmos {
                    ("pmos_lvt", "vdd")
                } else {
                    ("nmos_lvt", "0")
                };
                let _ = writeln!(
                    self.body,
                    "N{} {d} {g} {s} {bulk} {m} L=2e-8 nfin=2",
                    self.count
                );
            }
        }
    }

    fn tg(&mut self, d: &str, s: &str, en: &str, off: &str) {
        self.fet(d, en, s, false);
        self.fet(d, off, s, true);
    }

    fn inv(&mut self, d: &str, s: &str) {
        self.fet(d, s, "0", false);
        self.fet(d, s, "vdd", true);
    }

    fn latch(&mut self, q: &str, d: &str, en: &str, off: &str) {
        let qx = format!("{q}x");
        let qb = format!("{q}b");
        self.tg(&qx, d, en, off);
        self.inv(&qb, &qx);
        self.inv(q, &qb);
        self.tg(&qx, q, off, en);
    }
}

fn emit_cmos_q2(b: &mut CmosBuilder) {
    let x = unpack3(5);
    let y = fredkin_a(fredkin_b(fredkin_a(x)));
    for (bank, other, ctrl, targets, init) in [
        ("a", "b", 0usize, (1usize, 2usize), y),
        ("b", "a", 1usize, (0usize, 2usize), x),
    ] {
        let en = format!("{bank}{ctrl}");
        let enb = format!("{en}b");
        for (i, &bit) in init.iter().enumerate() {
            let q = format!("{other}{i}");
            let d = if i != ctrl {
                let dout = format!("{q}out");
                let same = format!("{bank}{i}");
                let alt = format!("{bank}{}", targets.0 + targets.1 - i);
                b.tg(&dout, &same, &enb, &en);
                b.tg(&dout, &alt, &en, &enb);
                dout
            } else {
                format!("{bank}{i}")
            };
            let qd = format!("{q}d");
            let qm = format!("{q}m");
            b.tg(&qd, if bit == 1 { "vdd" } else { "0" }, "ld", "ldb");
            b.tg(&qd, &d, "ldb", "ld");
            b.latch(&qm, &qd, "ckb", "ck");
            b.latch(&q, &qm, "ck", "ckb");
        }
    }
}

fn emit_cmos_xor2(b: &mut CmosBuilder) {
    let x = [1u8, 0u8];
    let y = [0u8, 1u8];
    for (bank, other, ctrl, tgt, init) in
        [("a", "b", 0usize, 1usize, y), ("b", "a", 1usize, 0usize, x)]
    {
        let en = format!("{bank}{ctrl}");
        let enb = format!("{en}b");
        for (i, &bit) in init.iter().enumerate() {
            let q = format!("{other}{i}");
            let d = if i == tgt {
                let dx = format!("{q}xor");
                let same = format!("{bank}{i}");
                let inv = format!("{bank}{i}b");
                b.tg(&dx, &same, &enb, &en);
                b.tg(&dx, &inv, &en, &enb);
                dx
            } else {
                format!("{bank}{i}")
            };
            let qd = format!("{q}d");
            let qm = format!("{q}m");
            b.tg(&qd, if bit == 1 { "vdd" } else { "0" }, "ld", "ldb");
            b.tg(&qd, &d, "ldb", "ld");
            b.latch(&qm, &qd, "ckb", "ck");
            b.latch(&q, &qm, "ck", "ckb");
        }
    }
}

fn emit_cmos_maj(b: &mut CmosBuilder) {
    let init = [1u8, 1u8, 0u8];
    b.tg("p_next", "q1", "q0b", "q0");
    b.tg("p_next", "q1b", "q0", "q0b");
    b.tg("q_next", "q2", "q0b", "q0");
    b.tg("q_next", "q2b", "q0", "q0b");
    b.fet("majp1", "q0", "vdd", true);
    b.fet("majn", "q1", "majp1", true);
    b.fet("majp2", "q0", "vdd", true);
    b.fet("majp2", "q1", "vdd", true);
    b.fet("majn", "q2", "majp2", true);
    b.fet("majn1", "q0", "0", false);
    b.fet("majn", "q1", "majn1", false);
    b.fet("majn2", "q0", "0", false);
    b.fet("majn2", "q1", "0", false);
    b.fet("majn", "q2", "majn2", false);
    b.inv("m_next", "majn");

    for (i, nxt) in ["p_next", "q_next", "m_next"].into_iter().enumerate() {
        let q = format!("q{i}");
        let qd = format!("{q}d");
        let qm = format!("{q}m");
        b.tg(&qd, if init[i] == 1 { "vdd" } else { "0" }, "ld", "ldb");
        b.tg(&qd, nxt, "ldb", "ld");
        b.latch(&qm, &qd, "ckb", "ck");
        b.latch(&q, &qm, "ck", "ckb");
    }
}

fn emit_cmos_checks(out: &mut String, cell: AluCell, vdd: f64, tper: f64, meas_cycles: usize) {
    match cell {
        AluCell::Q2Fredkin => {
            let mut wa = unpack3(5);
            let mut wb = fredkin_a(fredkin_b(fredkin_a(wa)));
            for cyc in 0..(2 + meas_cycles) {
                if cyc >= 2 {
                    let ts = (cyc as f64 + 0.85) * tper;
                    for i in 0..3 {
                        let ta = if wa[i] == 1 { vdd } else { 0.0 };
                        let tb = if wb[i] == 1 { vdd } else { 0.0 };
                        let _ = writeln!(
                            out,
                            "meas tran _sa{cyc}_{i} find v(a{i}) at={ts:.9e}\nlet _da = abs(_sa{cyc}_{i} - {ta:.6})\nlet cm_err = 0.5*(cm_err + _da + abs(cm_err - _da))"
                        );
                        let _ = writeln!(
                            out,
                            "meas tran _sb{cyc}_{i} find v(b{i}) at={ts:.9e}\nlet _db = abs(_sb{cyc}_{i} - {tb:.6})\nlet cm_err = 0.5*(cm_err + _db + abs(cm_err - _db))"
                        );
                    }
                }
                let na = fredkin_b(wb);
                let nb = fredkin_a(wa);
                wa = na;
                wb = nb;
            }
        }
        AluCell::Xor2Cnot => {
            let mut wa = [1u8, 0u8];
            let mut wb = [0u8, 1u8];
            for cyc in 0..(2 + meas_cycles) {
                if cyc >= 2 {
                    let ts = (cyc as f64 + 0.85) * tper;
                    for i in 0..2 {
                        let ta = if wa[i] == 1 { vdd } else { 0.0 };
                        let tb = if wb[i] == 1 { vdd } else { 0.0 };
                        let _ = writeln!(
                            out,
                            "meas tran _sa{cyc}_{i} find v(a{i}) at={ts:.9e}\nlet _da = abs(_sa{cyc}_{i} - {ta:.6})\nlet cm_err = 0.5*(cm_err + _da + abs(cm_err - _da))"
                        );
                        let _ = writeln!(
                            out,
                            "meas tran _sb{cyc}_{i} find v(b{i}) at={ts:.9e}\nlet _db = abs(_sb{cyc}_{i} - {tb:.6})\nlet cm_err = 0.5*(cm_err + _db + abs(cm_err - _db))"
                        );
                    }
                }
                let na = [wb[0] ^ wb[1], wb[1]];
                let nb = [wa[0], wa[1] ^ wa[0]];
                wa = na;
                wb = nb;
            }
        }
        AluCell::CuccaroMaj => {
            for cyc in 2..(2 + meas_cycles) {
                let ts = (cyc as f64 + 0.85) * tper;
                let w = unpack3(advance_word(AluCell::CuccaroMaj, 6, cyc));
                for (i, bit) in w.into_iter().enumerate() {
                    let tv = if bit == 1 { vdd } else { 0.0 };
                    let _ = writeln!(
                        out,
                        "meas tran _sq{cyc}_{i} find v(q{i}) at={ts:.9e}\nlet _dq = abs(_sq{cyc}_{i} - {tv:.6})\nlet cm_err = 0.5*(cm_err + _dq + abs(cm_err - _dq))"
                    );
                }
            }
        }
    }
}
