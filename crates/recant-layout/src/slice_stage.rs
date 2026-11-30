//! The stages of a slice (issues #1003, #1009, #1013): which chain signal
//! each placed cell drives, its bit row and level, its inputs, and the
//! slice net on each of its cell's ports.
//!
//! **Rotation.** A stage cell (the latch of [`Cell::Latch`] or a stage of
//! [`crate::and_stage`]) is the stage of level [`ACT`]: its forward gate
//! on `φ_1` enabled by `φ_0`, its reverse gate on `φ_3` enabled by `φ_4`,
//! its clamps `č_1` (`cl1`) and `č_3`. The stage of level `k` is the same
//! cell with every phase port `ph<j>`/`cl<j>` on the slice net
//! `ph<(j + k − 1) mod 8>`/`cl<…>` ([`Stage::net`]). Its data ports go to
//! the chain's signals: `a` and `b` to the forward inputs, `r` and `s` to
//! the reverse inputs (the Bennett copies one level up), `q` to the
//! stage's own wires, `f`/`qf` and `rv`/`qv` to its gates' outputs
//! ([`internals`]), and a gate's inner node (`<wire>_x`, `<wire>_y`) to
//! the same node of the stage's gate.
//!
//! **Rows.** A bit row is the stages reached from one driven level-0
//! signal through their first forward inputs, one per level up to the
//! chain's top level ([`stages`]).
//!
//! **Refusals.** Only latch-pair [`Op::Buf`] and [`Op::And`] stages are
//! placed, one function a slice: an [`Op::Xor`] or [`Op::Mux`] stage (slice
//! 4), a gated stage, a link, a stage whose inputs are not its function's
//! arity forward and reverse, or a chain whose stages do not make rows of
//! one stage per level is refused by name.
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
            "r" => input(self.rev.first()),
            "s" => input(self.rev.get(1)),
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
    if !matches!(op, Op::Buf | Op::And) {
        return Err(format!(
            "{}: {op:?} stage refused: the slice places Op::Buf and Op::And latch pairs only \
             (Op::Xor and Op::Mux: slice 4)",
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
    if let Some(x) = all.iter().find(|x| x.op != all[0].op) {
        return Err(format!(
            "{}: an Op::{:?} stage among Op::{:?} stages refused: a slice places one function",
            x.name, x.op, all[0].op
        ));
    }
    let top = all.iter().map(|x| x.level).max().unwrap_or(0);
    let first = |x: &Stage| polarity(&x.fwd[0]).0.to_string();
    let roots = (chain.signals.iter())
        .filter(|s| s.kind == Kind::Driven && s.level == 0)
        .filter(|s| all.iter().any(|x| first(x) == s.name));
    let mut out: Vec<Stage> = Vec::new();
    for (bit, root) in roots.enumerate() {
        let mut at = root.name.clone();
        for level in 1..=top {
            let next: Vec<&Stage> = all.iter().filter(|x| first(x) == at).collect();
            let [st] = next.as_slice() else {
                return Err(format!(
                    "{at}: read by {} stages, not one at level {level}",
                    next.len()
                ));
            };
            if st.level != level {
                return Err(format!("{}: level {}, not {level}", st.name, st.level));
            }
            out.push(Stage {
                bit,
                ..(*st).clone()
            });
            at = st.name.clone();
        }
    }
    if out.len() != all.len() || out.is_empty() {
        return Err(format!(
            "{} stages, not {top} per row of {} rows",
            all.len(),
            out.len() / top.max(1)
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::lal2_chain_text;

    /// The AND kernel of `recant-netlist` (#1013, its text form): 4 rows
    /// of one AND stage at level 1, each reading its own bit of `a` and
    /// `b` forward and their copies in reverse; its ports' nets; an XOR or
    /// a mux in its place is refused by name for slice 4.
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
        for (op, name) in [(Op::Xor, "Xor"), (Op::Mux, "Mux")] {
            let mut bad = c.clone();
            if let Kind::Stage { op: o, .. } = &mut bad.signals[9].kind {
                *o = op;
            }
            let e = stages(&bad).unwrap_err();
            assert!(
                e.contains("g9_") && e.contains(name) && e.contains("slice 4"),
                "{e}"
            );
        }
    }
}
