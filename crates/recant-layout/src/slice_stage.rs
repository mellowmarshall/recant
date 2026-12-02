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
//! **Rows.** A bit row starts at a stage of level 1 and runs up one
//! stage a level to the chain's top level: the stage of level `k` is the
//! one stage that reads the row's stage of level `k − 1` on any of its
//! forward inputs, and reads no other stage of level `k − 1` (the Toffoli
//! of #1083: its XOR reads the AND below and `c`, in either order)
//! ([`stages`]).
//!
//! **Refusals.** Only latch-pair [`Op::Buf`], [`Op::And`], [`Op::Xor`]
//! and [`Op::Mux`] stages are placed, mixed across levels (#1083) but one
//! function a level (a column of cells of one width): an [`Op::Select`]
//! stage, a gated stage, a link, a stage whose inputs are not its
//! function's arity forward and reverse, a level of two functions, or a
//! chain whose stages do not make rows of one stage per level (a stage
//! read by none or two of the level above, or reading two of the level
//! below) is refused by name.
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

/// The stages of `chain`, row by row and by level within a row, or why
/// it cannot be placed (module notes).
pub fn stages(chain: &Chain) -> Result<Vec<Stage>, String> {
    let mut all: Vec<Stage> = Vec::new();
    for s in &chain.signals {
        all.extend(stage(s)?);
    }
    let top = all.iter().map(|x| x.level).max().unwrap_or(0);
    let reads = |x: &Stage, n: &str| x.fwd.iter().any(|f| polarity(f).0 == n);
    let mut out: Vec<Stage> = Vec::new();
    for (bit, seed) in all.iter().filter(|x| x.level == 1).enumerate() {
        out.push(Stage {
            bit,
            ..seed.clone()
        });
        let mut at = seed.name.clone();
        for level in 2..=top {
            let next: Vec<&Stage> = all.iter().filter(|x| reads(x, &at)).collect();
            let [st] = next.as_slice() else {
                return Err(format!(
                    "{at}: read by {} stages, not one at level {level}",
                    next.len()
                ));
            };
            if st.level != level {
                return Err(format!("{}: level {}, not {level}", st.name, st.level));
            }
            let below: Vec<&Stage> = (all.iter())
                .filter(|x| x.level == level - 1 && reads(st, &x.name))
                .collect();
            if below.len() != 1 {
                return Err(format!(
                    "{}: reads {} stages of level {}, not one",
                    st.name,
                    below.len(),
                    level - 1
                ));
            }
            out.push(Stage {
                bit,
                ..(*st).clone()
            });
            at = st.name.clone();
        }
    }
    let placed = |x: &Stage| out.iter().filter(|o| o.name == x.name).count();
    if out.len() != all.len() || out.is_empty() || all.iter().any(|x| placed(x) != 1) {
        return Err(format!(
            "{} stages, not {top} per row of {} rows",
            all.len(),
            out.len() / top.max(1)
        ));
    }
    for x in &out {
        if let Some(o) = out.iter().find(|o| o.level == x.level && o.op != x.op) {
            return Err(format!(
                "{}: an Op::{:?} stage at level {} among Op::{:?} stages refused: a level's \
                 column places one function",
                o.name, o.op, x.level, x.op
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::lal2_chain_text;

    /// The AND kernel of `recant-netlist` (#1013, its text form): 4 rows
    /// of one AND stage at level 1, each reading its own bit of `a` and
    /// `b` forward and their copies in reverse; its ports' nets; an XOR
    /// among its ANDs (a level of two functions) is refused, and an
    /// [`Op::Select`] stage by name.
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
        let mut xor = c.clone();
        if let Kind::Stage { op, .. } = &mut xor.signals[9].kind {
            *op = Op::Xor;
        }
        let e = stages(&xor).unwrap_err();
        assert!(
            e.contains("g9_") && e.contains("level 1") && e.contains("one function"),
            "{e}"
        );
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
    /// phases a level on; an XOR that reads another row's AND, or two
    /// ANDs, is refused by name.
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
        let xor = |name: &str, fwd: [&str; 2]| {
            let mut x = c.clone();
            for s in x.signals.iter_mut().filter(|s| s.name == name) {
                if let Kind::Stage { fwd: f, .. } = &mut s.kind {
                    *f = fwd.map(String::from).to_vec();
                }
            }
            stages(&x).unwrap_err()
        };
        let e = xor("g17_", ["c_1_", "g12_"]);
        assert!(e.contains("g12_: read by 2 stages"), "{e}");
        let e = xor("g16_", ["g13_", "g12_"]);
        assert!(e.contains("g16_: reads 2 stages of level 1"), "{e}");
    }
}
