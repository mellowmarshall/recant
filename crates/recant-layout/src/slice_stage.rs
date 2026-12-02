//! The stages of a slice (issues #1003, #1009, #1013, #1055): which chain signal
//! each placed cell drives, its bit row and level, its inputs, and the
//! slice net on each of its cell's ports.
//!
//! **Rotation.** A stage cell (a stage of [`crate::stage_cell`], the
//! latch's that of [`Cell::Latch`]) is the stage of level [`ACT`]: its
//! forward gate on `φ_1` enabled by `φ_0`, its reverse gate on `φ_3`
//! enabled by `φ_4`, its clamps `č_1` (`cl1`) and `č_3`. The stage of level `k` is the same
//! cell with every phase port `ph<j>`/`cl<j>` on the slice net
//! `ph<(j + k − 1) mod 8>`/`cl<…>` ([`Stage::net`]). Its data ports go to
//! the chain's signals: `a`, `b` and `c` to the forward inputs, `r`, `s`
//! and `t` to the reverse inputs (the Bennett copies one level up), `q` to the
//! stage's own wires, `f`/`qf` and `rv`/`qv` to its gates' outputs
//! ([`internals`]), and a gate's inner node (`<wire>_x`, `<wire>_y`) to
//! the same node of the stage's gate.
//!
//! **Rows.** A stage's bit row is its place among its level's stages in
//! the chain (the netlist's bit order), so a level of `n` stages fills
//! rows `0 … n − 1` and the slice is as many rows as its widest level. A
//! chain whose levels list their bits in the order of the stages they
//! read (the buffer slices, the Toffoli of #1083) keeps each row's stages
//! reading their own row's ([`regular`]); a stage may read a stage of
//! another row (the rotated Toffoli of #1086: bit `i`'s XOR reads bit `i
//! − 1`'s AND), the wire on an M5 channel ([`crate::m5_channel`]). An
//! irregular chain (#1089: the ripple-carry adder) mixes functions in a
//! level, levels of different sizes (a row may skip a level) and fanout:
//! a stage read by several stages, of several levels.
//!
//! **Refusals.** Only latch-pair [`Op::Buf`], [`Op::And`], [`Op::Xor`]
//! and [`Op::Mux`] stages are placed: an [`Op::Select`] stage, a gated
//! stage, a link, a stage whose inputs are not its function's arity
//! forward and reverse, a stage below level 1, or a chain of no stage is
//! refused by name.
//!
//! [`Cell::Latch`]: recant_spice::s2lal::Cell::Latch

use recant_spice::clocks::{self, TICKS};
use recant_spice::lal2;
use recant_spice::lal2_chain::{Chain, Kind, Op, internals, polarity, wire};
use recant_spice::s2lal::ACT;

/// One placed stage: the chain signal it drives, its function, its bit
/// row and level, and its forward and reverse inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The signal (wire base).
    pub name: String,
    /// The function.
    pub op: Op,
    /// The bit row, from 0 at the bottom.
    pub bit: usize,
    /// The level, from 1.
    pub level: usize,
    /// The forward inputs (each possibly `~x`).
    pub fwd: Vec<String>,
    /// The reverse inputs (each possibly `~x`).
    pub rev: Vec<String>,
}

impl Stage {
    /// The slice net on the stage cell's port `port`.
    pub fn net(&self, port: &str) -> String {
        if let Some((p, inner)) = port.rsplit_once('_') {
            return format!("{}_{inner}", self.net(p));
        }
        let rot = |j: &str| (j.parse::<usize>().unwrap_or(0) + self.level + TICKS - ACT) % TICKS;
        if let Some(j) = port.strip_prefix("ph") {
            return clocks::hat(rot(j));
        }
        if let Some(j) = port.strip_prefix("cl") {
            return lal2::clamp(rot(j));
        }
        let Some(base) = port.strip_suffix('h') else {
            return port.to_string();
        };
        let (pre, l) = base.split_at(base.len() - 1);
        let l: u8 = l.parse().unwrap_or(0);
        let input = |x: Option<&String>| {
            x.map_or(port.to_string(), |x| {
                let (s, inv) = polarity(x);
                wire(s, l ^ u8::from(inv))
            })
        };
        let [f, v] = internals(&self.name);
        match pre {
            "a" => input(self.fwd.first()),
            "b" => input(self.fwd.get(1)),
            "c" => input(self.fwd.get(2)),
            "r" => input(self.rev.first()),
            "s" => input(self.rev.get(1)),
            "t" => input(self.rev.get(2)),
            "q" => wire(&self.name, l),
            "f" | "qf" => wire(&f, l),
            "rv" | "qv" => wire(&v, l),
            _ => port.to_string(),
        }
    }

    /// The unit tap node of the rail `rail` (`<rail>_<unit>`, as
    /// [`Chain::build`] names it).
    pub fn tap(&self, rail: &str) -> String {
        format!("{rail}_{}", self.name)
    }
}

/// The stage of signal `s` (unplaced: bit row 0), or why it is refused.
fn stage(s: &recant_spice::lal2_chain::Signal) -> Result<Option<Stage>, String> {
    let (op, fwd, rev, gated) = match &s.kind {
        Kind::Driven => return Ok(None),
        Kind::Link { .. } => return Err(format!("{}: a link, not a latch pair", s.name)),
        Kind::Stage {
            op,
            fwd,
            rev,
            gated,
        } => (*op, fwd, rev, gated),
    };
    if !matches!(op, Op::Buf | Op::And | Op::Xor | Op::Mux) {
        return Err(format!(
            "{}: {op:?} stage refused: the slice places Op::Buf, Op::And, Op::Xor and \
             Op::Mux latch pairs only",
            s.name
        ));
    }
    if gated.is_some() {
        return Err(format!("{}: gated clocks refused", s.name));
    }
    if fwd.len() != op.arity() || rev.len() != op.arity() {
        return Err(format!(
            "{}: {} forward and {} reverse inputs, not {} each",
            s.name,
            fwd.len(),
            rev.len(),
            op.arity()
        ));
    }
    let level = usize::try_from(s.level)
        .ok()
        .filter(|k| *k >= 1)
        .ok_or(format!("{}: level {} below 1", s.name, s.level))?;
    Ok(Some(Stage {
        name: s.name.clone(),
        op,
        bit: 0,
        level,
        fwd: fwd.clone(),
        rev: rev.clone(),
    }))
}

/// The stages of `chain`, row by row and by level within a row, each
/// stage's bit row its place among its level's stages in the chain, or
/// why it cannot be placed (module notes).
pub fn stages(chain: &Chain) -> Result<Vec<Stage>, String> {
    let mut all: Vec<Stage> = Vec::new();
    for s in &chain.signals {
        all.extend(stage(s)?);
    }
    if all.is_empty() {
        return Err("no stage to place".into());
    }
    let top = all.iter().map(|x| x.level).max().unwrap_or(0);
    let mut out: Vec<Stage> = (1..=top)
        .flat_map(|k| all.iter().filter(move |x| x.level == k).enumerate())
        .map(|(bit, x)| Stage { bit, ..x.clone() })
        .collect();
    out.sort_by_key(|x| (x.bit, x.level));
    Ok(out)
}

/// Whether `stages` make rows (#1009–#1086): every level as many stages,
/// one function a level, each stage below the top read by exactly one
/// stage, of the level above, that reads no other stage of its level.
/// The irregular rest (#1089) is placed on [`crate::dag_lanes`].
pub fn regular(stages: &[Stage]) -> bool {
    let top = stages.iter().map(|x| x.level).max().unwrap_or(0);
    let at = |k: usize| stages.iter().filter(move |x| x.level == k);
    let reads = |x: &Stage, n: &str| x.fwd.iter().any(|f| polarity(f).0 == n);
    let one = |k: usize| at(k).all(|x| x.op == at(k).next().map_or(x.op, |y| y.op));
    let rows = at(1).count();
    (1..=top).all(|k| at(k).count() == rows && one(k))
        && (2..=top).all(|k| {
            at(k - 1).all(|x| {
                let next: Vec<&Stage> = stages.iter().filter(|y| reads(y, &x.name)).collect();
                matches!(next.as_slice(), [y] if y.level == k
                    && at(k - 1).filter(|z| reads(y, &z.name)).count() == 1)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::lal2_chain_text;

    /// The AND kernel of `recant-netlist` (#1013, its text form): 4 rows
    /// of one AND stage at level 1, each reading its own bit of `a` and
    /// `b` forward and their copies in reverse, regular; its ports' nets;
    /// an XOR among its ANDs (a level of two functions, #1089) keeps its
    /// row but makes the slice irregular, and an [`Op::Select`] stage is
    /// refused by name.
    #[test]
    fn the_and_kernel_makes_four_rows_of_one_stage() {
        let text = include_str!("../../recant-netlist/kernels/and4.chain");
        let c = lal2_chain_text::parse(text).expect("chain");
        assert_eq!(c.check(), Ok(()));
        let st = stages(&c).expect("stages");
        let names: Vec<(&str, usize, usize)> = (st.iter())
            .map(|s| (s.name.as_str(), s.bit, s.level))
            .collect();
        assert_eq!(
            names,
            [("g8_", 0, 1), ("g9_", 1, 1), ("g10_", 2, 1), ("g11_", 3, 1)]
        );
        let ports = [
            "a1h", "b0h", "r0h", "s1h", "q1h", "qf1h_x", "qv0h_y", "ph0", "cl3",
        ];
        assert_eq!(
            ports.map(|p| st[2].net(p)),
            [
                "a_2_1h",
                "b_2_0h",
                "a_2l2_0h",
                "b_2l2_1h",
                "g10_1h",
                "g10_f1h_x",
                "g10_v0h_y",
                "ph0",
                "cl3"
            ]
        );
        assert!(regular(&st));
        let mut xor = c.clone();
        if let Kind::Stage { op, .. } = &mut xor.signals[9].kind {
            *op = Op::Xor;
        }
        let mixed = stages(&xor).expect("mixed level");
        let ops: Vec<(usize, Op)> = mixed.iter().map(|s| (s.bit, s.op)).collect();
        assert_eq!(
            ops,
            [(0, Op::And), (1, Op::Xor), (2, Op::And), (3, Op::And)]
        );
        assert!(!regular(&mixed));
        let mut sel = c.clone();
        if let Kind::Stage { op, .. } = &mut sel.signals[9].kind {
            *op = Op::Select(1);
        }
        let e = stages(&sel).unwrap_err();
        assert!(e.contains("g9_") && e.contains("Select"), "{e}");
    }

    /// The mux kernel of `recant-netlist` (#1055, its text form): 4 rows
    /// of one mux stage at level 1, each a row of its select bit `s`, its
    /// third input on `c` forward and `t` in reverse; the XOR kernel's
    /// rows likewise; a mux with two inputs is refused.
    #[test]
    fn the_xor_and_mux_kernels_make_four_rows_of_one_stage() {
        let text = include_str!("../../recant-netlist/kernels/mux4.chain");
        let c = lal2_chain_text::parse(text).expect("chain");
        assert_eq!(c.check(), Ok(()));
        let st = stages(&c).expect("stages");
        let rows: Vec<(usize, usize, Op)> = st.iter().map(|s| (s.bit, s.level, s.op)).collect();
        assert_eq!(rows, (0..4).map(|b| (b, 1, Op::Mux)).collect::<Vec<_>>());
        let ports = ["a1h", "b0h", "c1h", "r0h", "s1h", "t0h", "qf1h_p", "qv0h_m"];
        assert_eq!(
            ports.map(|p| st[1].net(p)),
            [
                "s_1_1h",
                "a_1_0h",
                "b_1_1h",
                "s_1l2_0h",
                "a_1l2_1h",
                "b_1l2_0h",
                "g21_f1h_p",
                "g21_v0h_m"
            ]
        );
        let text = include_str!("../../recant-netlist/kernels/xor4.chain");
        let x = lal2_chain_text::parse(text).expect("chain");
        let st = stages(&x).expect("stages");
        assert_eq!(st.len(), 4);
        assert!(st.iter().all(|s| s.op == Op::Xor && s.level == 1));
        let mut two = c;
        if let Kind::Stage { fwd, rev, .. } = &mut two.signals[13].kind {
            fwd.pop();
            rev.pop();
        }
        let e = stages(&two).unwrap_err();
        assert!(e.contains("g21_: 2 forward and 2 reverse"), "{e}");
    }

    /// The Toffoli kernel of `recant-netlist` (#1083, its text form): 4
    /// rows of an AND at level 1 and an XOR at level 2, the XOR reading
    /// `c` on `a` and the row's AND on `b` (its first forward input not
    /// the stage below), their copies one level up in reverse, on the
    /// phases a level on, regular; an AND read by two XORs, or an XOR
    /// reading two ANDs (fanout, #1089), keeps every stage in its row and
    /// makes the slice irregular.
    #[test]
    fn the_toffoli_kernel_makes_four_rows_of_two_functions() {
        let text = include_str!("../../recant-netlist/kernels/toffoli4.chain");
        let c = lal2_chain_text::parse(text).expect("chain");
        assert_eq!(c.check(), Ok(()));
        let st = stages(&c).expect("stages");
        let rows: Vec<(&str, usize, usize, Op)> = (st.iter())
            .map(|s| (s.name.as_str(), s.bit, s.level, s.op))
            .collect();
        assert_eq!(
            rows,
            [
                ("g12_", 0, 1, Op::And),
                ("g16_", 0, 2, Op::Xor),
                ("g13_", 1, 1, Op::And),
                ("g17_", 1, 2, Op::Xor),
                ("g14_", 2, 1, Op::And),
                ("g18_", 2, 2, Op::Xor),
                ("g15_", 3, 1, Op::And),
                ("g19_", 3, 2, Op::Xor)
            ]
        );
        let ports = ["a1h", "b0h", "r1h", "s0h", "q1h", "ph0", "cl3"];
        assert_eq!(
            ports.map(|p| st[1].net(p)),
            [
                "c_0_1h", "g12_0h", "c_0l3_1h", "g12l3_0h", "g16_1h", "ph1", "cl4"
            ]
        );
        assert!(regular(&st));
        let xor = |name: &str, fwd: [&str; 2]| {
            let mut x = c.clone();
            for s in x.signals.iter_mut().filter(|s| s.name == name) {
                if let Kind::Stage { fwd: f, .. } = &mut s.kind {
                    *f = fwd.map(String::from).to_vec();
                }
            }
            stages(&x).expect("fanout")
        };
        for x in [xor("g17_", ["c_1_", "g12_"]), xor("g16_", ["g13_", "g12_"])] {
            let rows: Vec<(usize, usize)> = x.iter().map(|s| (s.bit, s.level)).collect();
            assert_eq!(
                rows,
                st.iter().map(|s| (s.bit, s.level)).collect::<Vec<_>>()
            );
            assert!(!regular(&x));
        }
    }

    /// The kernels of #1086 (their text forms): the rotated Toffoli's XOR
    /// of bit `i`, reading bit `i − 1`'s AND, is in bit row `i` (its
    /// place among its level's stages), not its AND's, regular; the
    /// broadcast mux's four rows read `s`'s bit 0 on `a` forward and its
    /// copy on `r`; a chain missing one XOR leaves the top row's place at
    /// level 2 empty (an irregular slice, #1089).
    #[test]
    fn rows_follow_each_levels_bit_order() {
        let text = include_str!("../../recant-netlist/kernels/rot_toffoli4.chain");
        let c = lal2_chain_text::parse(text).expect("chain");
        let st = stages(&c).expect("stages");
        let rows: Vec<(&str, usize, usize)> = (st.iter())
            .map(|s| (s.name.as_str(), s.bit, s.level))
            .collect();
        assert_eq!(
            rows,
            [
                ("g12_", 0, 1),
                ("g16_", 0, 2),
                ("g13_", 1, 1),
                ("g17_", 1, 2),
                ("g14_", 2, 1),
                ("g18_", 2, 2),
                ("g15_", 3, 1),
                ("g19_", 3, 2)
            ]
        );
        assert_eq!(
            ["a1h", "b0h", "s1h"].map(|p| st[1].net(p)),
            ["c_0_1h", "g15_0h", "g15l3_1h"]
        );
        assert!(regular(&st));
        let mut short = c.clone();
        short.signals.retain(|s| s.name != "g19_");
        let sparse = stages(&short).expect("sparse");
        let top: Vec<usize> = sparse
            .iter()
            .filter(|s| s.bit == 3)
            .map(|s| s.level)
            .collect();
        assert_eq!((sparse.len(), top), (7, vec![1]));
        assert!(!regular(&sparse));
        let text = include_str!("../../recant-netlist/kernels/bcast_mux4.chain");
        let c = lal2_chain_text::parse(text).expect("chain");
        let st = stages(&c).expect("stages");
        assert_eq!(st.iter().map(|s| s.bit).collect::<Vec<_>>(), [0, 1, 2, 3]);
        for s in &st {
            assert_eq!([s.net("a1h"), s.net("r0h")], ["s_0_1h", "s_0l2_0h"]);
        }
    }

    /// The 2-bit adder of `recant-netlist` (#1089, its text form): its
    /// forward sum and Bennett reverse in 14 stages of buffers, ANDs and
    /// XORs, 5 at level 1 down to 2 at level 4, each level filling the
    /// lowest rows; `a_0l1_` read by two stages of level 2 (a buffer and
    /// an AND); irregular, and an empty chain refused.
    #[test]
    fn the_adder_places_irregular_levels() {
        let text = include_str!("../../recant-netlist/kernels/adder2.chain");
        let c = lal2_chain_text::parse(text).expect("chain");
        let st = stages(&c).expect("stages");
        let per: Vec<usize> = (1..=4)
            .map(|k| st.iter().filter(|s| s.level == k).count())
            .collect();
        assert_eq!(per, [5, 4, 3, 2]);
        for k in 1..=4 {
            let mut bits: Vec<usize> = st.iter().filter(|s| s.level == k).map(|s| s.bit).collect();
            bits.sort();
            assert_eq!(bits, (0..per[k - 1]).collect::<Vec<_>>());
        }
        let readers = (st.iter())
            .filter(|s| s.fwd.iter().any(|f| polarity(f).0 == "a_0l1_"))
            .map(|s| (s.op, s.level));
        assert_eq!(readers.collect::<Vec<_>>(), [(Op::Buf, 2), (Op::And, 2)]);
        assert!(!regular(&st));
        let mut none = c;
        none.signals.retain(|s| s.kind == Kind::Driven);
        assert!(stages(&none).unwrap_err().contains("no stage"));
    }
}
