#![doc = "Deterministic R4LAL-Q / R4LAL-Q2 ring and matched two-Fredkin CMOS netlist builders."]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::pdk::DeviceSyntax;
use super::spec::R4lalTopology;

#[doc = "Decoded 3-bit word (b0, b1, b2) used by Fredkin stages."]
pub type Word3 = [u8; 3];

#[doc = "Unpack a 3-bit integer in 0..=7 into (b0, b1, b2)."]
pub fn unpack_word(word: u8) -> Word3 {
    [(word >> 2) & 1, (word >> 1) & 1, word & 1]
}

#[doc = "Stage 1 Fredkin permutation F_A: control b0 swaps b1 and b2."]
pub fn swap_a(w: Word3) -> Word3 {
    if w[0] == 1 { [w[0], w[2], w[1]] } else { w }
}

#[doc = "Stage 3 Fredkin permutation F_B: control b1 swaps b0 and b2."]
pub fn swap_b(w: Word3) -> Word3 {
    if w[1] == 1 { [w[2], w[1], w[0]] } else { w }
}

#[doc = "Exact expected 3-bit logical word at a given active cycle index and stage (0..4)."]
pub fn expected_word(
    init_word: u8,
    active_cycle: usize,
    stage: usize,
    topo: R4lalTopology,
) -> Word3 {
    let mut w = unpack_word(init_word);
    for _ in 0..active_cycle {
        w = swap_a(w);
        if topo == R4lalTopology::DualFredkin {
            w = swap_b(w);
        }
    }
    if stage >= 2 {
        w = swap_a(w);
    }
    w
}

#[doc = "Control bit index for joint-symbol stages, or None for simple-bit stages."]
pub fn stage_control_bit(stage: usize, topo: R4lalTopology) -> Option<usize> {
    match (stage, topo) {
        (1, _) => Some(0),
        (3, R4lalTopology::DualFredkin) => Some(1),
        _ => None,
    }
}

fn swap_target(stage: usize, bit_idx: usize) -> usize {
    match stage {
        1 => 3 - bit_idx,
        3 => 2 - bit_idx,
        _ => bit_idx,
    }
}

#[doc = "Metadata for one complementary high/low node pair inside an R4LAL ring."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodePair {
    #[doc = "Pipeline stage index 0..4."]
    pub stage: usize,
    #[doc = "Logical bit index 0..3."]
    pub bit_idx: usize,
    #[doc = "Joint-symbol control value (Some(0) or Some(1)) or None for simple symbols."]
    pub ctrl_val: Option<u8>,
    #[doc = "Symbol value 0 or 1."]
    pub sym_val: u8,
    #[doc = "High-active rail name (0..Vdd)."]
    pub high: String,
    #[doc = "Low-active rail name (Vdd..0)."]
    pub low: String,
}

impl NodePair {
    #[doc = "Return whether this symbol pair is active (1) for the given logical 3-bit word."]
    pub fn is_active(&self, word: Word3, topo: R4lalTopology) -> bool {
        let ctrl_ok = match (self.ctrl_val, stage_control_bit(self.stage, topo)) {
            (Some(cv), Some(cb)) => word[cb] == cv,
            (None, _) => true,
            (Some(_), None) => false,
        };
        ctrl_ok && word[self.bit_idx] == self.sym_val
    }
}

#[doc = "Generated R4LAL ring netlist fragment with exact node metadata and transistor counts."]
#[derive(Clone, Debug)]
pub struct RingNetlist {
    #[doc = "SPICE element lines for the ring and launch transmission gates."]
    pub lines: String,
    #[doc = "All complementary node pairs in deterministic stage/bit order."]
    pub pairs: Vec<NodePair>,
    #[doc = "All individual signal node names in deterministic order."]
    pub nodes: Vec<String>,
    #[doc = "Total MOSFET count emitted per ring."]
    pub fet_count: usize,
}

#[doc = "Emit the deterministic GF180MCU R4LAL-Q or R4LAL-Q2 ring netlist with zero .ic or .nodeset directives."]
pub fn emit_r4lal_ring(
    topo: R4lalTopology,
    syntax: DeviceSyntax,
    mult: usize,
    wire_cap_ff: f64,
    init_word: u8,
    data_rail: &str,
) -> RingNetlist {
    let mut out = String::with_capacity(64 * 1024);
    let mut fet_id: usize = 0;
    let pref = syntax.prefix();
    let msuf = match syntax {
        DeviceSyntax::SubcktMismatch => String::new(),
        DeviceSyntax::DirectModelScaled => format!(" m={mult}"),
    };

    let mut pairs = Vec::with_capacity(32);
    let mut nodes = Vec::with_capacity(64);
    type StageMap = BTreeMap<(usize, i8, u8), (String, String)>;
    let mut grid: [StageMap; 4] = Default::default();

    for (stage, stage_map) in grid.iter_mut().enumerate() {
        let cb = stage_control_bit(stage, topo);
        for bit_idx in 0..3 {
            let cs: &[i8] = if cb.is_some() && cb != Some(bit_idx) {
                &[0, 1]
            } else {
                &[-1]
            };
            for &c in cs {
                for z in 0..2u8 {
                    let base = format!("s{stage}b{bit_idx}c{}z{z}", c + 1);
                    let high = format!("{base}h");
                    let low = format!("{base}l");
                    let cap_ff = wire_cap_ff * mult as f64;
                    let _ = writeln!(out, "C_{high} {high} 0 {cap_ff:.6}f");
                    let _ = writeln!(out, "C_{low} {low} 0 {cap_ff:.6}f");
                    nodes.push(high.clone());
                    nodes.push(low.clone());
                    pairs.push(NodePair {
                        stage,
                        bit_idx,
                        ctrl_val: if c >= 0 { Some(c as u8) } else { None },
                        sym_val: z,
                        high: high.clone(),
                        low: low.clone(),
                    });
                    stage_map.insert((bit_idx, c, z), (high, low));
                }
            }
        }
    }

    let mut emit_fet = |d: &str, g: &str, s: &str, pmos: bool, w_um: f64| {
        fet_id += 1;
        let (model, bulk) = if pmos {
            ("pmos_3p3", "vdd")
        } else {
            ("nmos_3p3", "0")
        };
        let ad = w_um * 0.48;
        let pd = 2.0 * (w_um + 0.48);
        let _ = writeln!(
            out,
            "{pref}{fet_id} {d} {g} {s} {bulk} {model} w={w_um}u l=0.28u ad={ad:.6}p as={ad:.6}p pd={pd:.6}u ps={pd:.6}u{msuf}"
        );
    };

    let clk_pair = |stage: usize| (format!("p{}", stage % 4), format!("p{}", (stage + 2) % 4));

    for stage in 0..4 {
        let cbi = stage_control_bit(stage, topo);
        let keys: Vec<(usize, i8, u8)> = grid[stage].keys().copied().collect();
        for (bit_idx, c, z) in keys {
            let q = grid[stage][&(bit_idx, c, z)].clone();
            let src = if c >= 0 {
                let cb = cbi.unwrap_or(0);
                grid[stage][&(cb, -1, c as u8)].clone()
            } else {
                clk_pair(stage)
            };
            for neighbor in [(stage + 3) % 4, (stage + 1) % 4] {
                let cbj = stage_control_bit(neighbor, topo);
                let ccs: &[i8] = if cbj.is_some() && cbj != Some(bit_idx) {
                    &[0, 1]
                } else {
                    &[-1]
                };
                for &cc in ccs {
                    let u = if (stage == 1 && neighbor == 2 && c == 1)
                        || (stage == 2 && neighbor == 1 && cc == 1)
                    {
                        swap_target(1, bit_idx)
                    } else if topo == R4lalTopology::DualFredkin
                        && ((stage == 3 && neighbor == 0 && c == 1)
                            || (stage == 0 && neighbor == 3 && cc == 1))
                    {
                        swap_target(3, bit_idx)
                    } else {
                        bit_idx
                    };
                    let en = grid[neighbor][&(u, cc, z)].clone();
                    let dis = grid[neighbor][&(u, cc, 1 - z)].clone();
                    emit_fet(&q.0, &en.0, &src.0, false, 0.5);
                    emit_fet(&q.0, &en.1, &src.0, true, 1.0);
                    emit_fet(&q.1, &en.0, &src.1, false, 0.5);
                    emit_fet(&q.1, &en.1, &src.1, true, 1.0);
                    emit_fet(&q.0, &dis.0, "0", false, 0.28);
                    emit_fet(&q.1, &dis.1, "vdd", true, 0.56);
                }
            }
        }
    }

    let x0 = unpack_word(init_word);
    let x_pre = if topo == R4lalTopology::DualFredkin {
        swap_b(x0)
    } else {
        x0
    };

    for pair in &pairs {
        if pair.stage != 0 && pair.stage != 3 {
            continue;
        }
        let target_word = if pair.stage == 0 { x0 } else { x_pre };
        let good = pair.is_active(target_word, topo);
        let h_src = if good { data_rail } else { "0" };
        let l_src = if good { "0" } else { data_rail };
        emit_fet(&pair.high, "ld", h_src, false, 0.5);
        emit_fet(&pair.high, "ldb", h_src, true, 1.0);
        emit_fet(&pair.low, "ld", l_src, false, 0.5);
        emit_fet(&pair.low, "ldb", l_src, true, 1.0);
    }

    RingNetlist {
        lines: out,
        pairs,
        nodes,
        fet_count: fet_id,
    }
}

struct CmosBuilder {
    out: String,
    fet_id: usize,
    wire_cap_ff: f64,
    cap_nodes: BTreeSet<String>,
}

impl CmosBuilder {
    fn new(wire_cap_ff: f64) -> Self {
        Self {
            out: String::with_capacity(16 * 1024),
            fet_id: 0,
            wire_cap_ff,
            cap_nodes: BTreeSet::new(),
        }
    }

    fn fet(&mut self, d: &str, g: &str, s: &str, pmos: bool) {
        self.fet_id += 1;
        self.cap_nodes.insert(d.to_string());
        let (model, bulk, w) = if pmos {
            ("pmos_3p3", "vdd", 1.0)
        } else {
            ("nmos_3p3", "0", 0.5)
        };
        let ad = w * 0.48;
        let pd = 2.0 * (w + 0.48);
        let _ = writeln!(
            self.out,
            "X{} {d} {g} {s} {bulk} {model} w={w}u l=0.28u ad={ad:.6}p as={ad:.6}p pd={pd:.6}u ps={pd:.6}u",
            self.fet_id
        );
    }

    fn inv(&mut self, d: &str, s: &str) {
        self.fet(d, s, "0", false);
        self.fet(d, s, "vdd", true);
    }

    fn tg(&mut self, d: &str, s: &str, en: &str, off: &str) {
        self.fet(d, en, s, false);
        self.fet(d, off, s, true);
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

#[doc = "Emit the matched 140-FET two-Fredkin pipelined GF180MCU static CMOS reference circuit."]
pub fn emit_cmos_control(
    wire_cap_ff: f64,
    init_word: u8,
) -> (String, usize, [String; 3], [String; 3]) {
    let mut b = CmosBuilder::new(wire_cap_ff);
    b.inv("ckb", "ref");
    b.inv("ck", "ckb");
    let x = unpack_word(init_word);
    let y = swap_a(swap_b(swap_a(x)));
    for (bank, other, ctrl, target_sum, init) in
        [("a", "b", 0usize, 3usize, y), ("b", "a", 1, 2, x)]
    {
        let en = format!("{bank}{ctrl}");
        let enb = format!("{en}b");
        for (i, &bit_val) in init.iter().enumerate() {
            let q = format!("{other}{i}");
            let mut d = format!("{bank}{i}");
            if i != ctrl {
                let sw = format!("{bank}{}", target_sum - i);
                let out_d = format!("{q}out");
                b.tg(&out_d, &d, &enb, &en);
                b.tg(&out_d, &sw, &en, &enb);
                d = out_d;
            }
            let qd = format!("{q}d");
            let rail = if bit_val == 1 { "vdd" } else { "0" };
            b.tg(&qd, rail, "ld", "ldb");
            b.tg(&qd, &d, "ldb", "ld");
            let qm = format!("{q}m");
            b.latch(&qm, &qd, "ckb", "ck");
            b.latch(&q, &qm, "ck", "ckb");
        }
    }
    for nd in b.cap_nodes.clone() {
        let _ = writeln!(b.out, "C{nd} {nd} 0 {:.6}f", b.wire_cap_ff);
    }
    let qa = ["a0".into(), "a1".into(), "a2".into()];
    let qb = ["b0".into(), "b1".into(), "b2".into()];
    (b.out, b.fet_id, qa, qb)
}
