//! A [`Netlist`] scheduled into the latch-pair stages of
//! [`recant_spice::lal2_chain`]: every gate a stage, every signal on its
//! level, and the copies its readers need.
//!
//! **Levels.** A gate's level is one more than its latest input's (ASAP),
//! so each stage is one tick after its inputs. An input enters (an ideal
//! driver) one level before its first reader.
//!
//! **Copies.** A stage of level `r` reads each input `x` at level `r − 1`
//! (forward gate) and its Bennett copy at level `r + 1` (reverse gate). So
//! `x`, of level `L`, has an instance at every level its readers need.
//! Let `M` be its latest reader's level. If every reader is at `L + 1`,
//! the reverse gates read one copy at `L + 2`; otherwise `x` runs on as a
//! chain of buffer stages at `L + 1 … M`, each reading the one below
//! (forward) and the one above (reverse). The last instance, at `M + 1`,
//! has no reader of its own: it is an ideal **end copy**, as the ideal
//! copies of #20's slice. The outputs of both halves each carry one more
//! stage load, the forward buffer of a reader.
//!
//! **Waves.** Every wave carries a vector, wave −1 too: a 2LAL gate whose
//! input rests (both wires at 0) while its clock ramps passes the clock
//! through both pass PMOS devices, so an empty wave is not a valid state.
//! A signal of level `k` carries wave −2 at `t = 0` when `k > 10`, which a
//! chain cannot state, so the deepest level is at most [`MAX_DEPTH`].

use std::collections::HashSet;

use recant_spice::lal2_chain::Chain;

use crate::gates::{Bit, Gate, Half};
use crate::netlist::Netlist;
use crate::schedule_chain::build_chain;

/// The deepest level a chain can start with (see the module notes).
pub const MAX_DEPTH: isize = 10;

/// The levels and copies of a netlist's live nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    /// Whether each node is live (an output depends on it).
    pub live: Vec<bool>,
    /// Each node's level.
    pub level: Vec<isize>,
    /// Each node's latest reader's level (`None`: no reader).
    pub last: Vec<Option<isize>>,
}

impl Schedule {
    /// The instances of node `n` other than itself: `(level, end copy)`.
    pub fn instances(&self, n: usize) -> Vec<(isize, bool)> {
        let (l, Some(m)) = (self.level[n], self.last[n]) else {
            return Vec::new();
        };
        let mut v: Vec<(isize, bool)> = if m >= l + 2 {
            (l + 1..=m).map(|j| (j, false)).collect()
        } else {
            Vec::new()
        };
        v.push((m + 1, true));
        v
    }

    /// The deepest level of any signal.
    pub fn depth(&self) -> isize {
        let n = self.level.len();
        (0..n)
            .filter(|&i| self.live[i])
            .map(|i| self.last[i].map_or(self.level[i], |m| m + 1))
            .max()
            .unwrap_or(0)
    }
}

pub(crate) fn format_name(net: &Netlist, s: &Schedule, n: usize, j: isize, inv: bool) -> String {
    let pre = if inv { "~" } else { "" };
    let own = j == s.level[n];
    match net.graph.nodes[n].gate {
        Gate::Input { var, bit } if own => format!("{pre}{}_{bit}_", net.vars[var]),
        Gate::Input { var, bit } => format!("{pre}{}_{bit}l{j}_", net.vars[var]),
        Gate::Op { .. } if own => format!("{pre}g{n}_"),
        Gate::Op { .. } => format!("{pre}g{n}l{j}_"),
    }
}

/// The signal name of node `n`'s instance at level `j` (its own level:
/// the node).
pub fn name(net: &Netlist, s: &Schedule, n: usize, j: isize) -> String {
    format_name(net, s, n, j, false)
}

/// The levels and copies of `net`.
pub fn schedule(net: &Netlist) -> Schedule {
    let nodes = &net.graph.nodes;
    let live = net.graph.live(&net.outputs());
    let mut level = vec![0isize; nodes.len()];
    let mut first: Vec<Option<isize>> = vec![None; nodes.len()];
    let mut last: Vec<Option<isize>> = vec![None; nodes.len()];
    for n in (0..nodes.len()).filter(|&n| live[n]) {
        if let Gate::Op { ins, .. } = &nodes[n].gate {
            let lv = 1 + ins
                .iter()
                .filter_map(|b| match b {
                    Bit::Node { id, .. } => Some(level[*id]),
                    Bit::Const(_) => None,
                })
                .max()
                .unwrap_or(0);
            level[n] = lv;
            for b in ins {
                if let Bit::Node { id, .. } = *b {
                    first[id] = Some(first[id].map_or(lv, |f| f.min(lv)));
                    last[id] = Some(last[id].map_or(lv, |m| m.max(lv)));
                }
            }
        }
    }
    for n in (0..nodes.len()).filter(|&n| live[n]) {
        if let Gate::Input { .. } = nodes[n].gate {
            level[n] = first[n].map_or(0, |f| f - 1);
        }
    }
    Schedule { live, level, last }
}

/// The units of `net` in each half: `(signal, half)` for every stage.
pub fn halves(net: &Netlist, s: &Schedule) -> Vec<(String, Half)> {
    let mut v = Vec::with_capacity(crate::structural::stage_count(net, s));
    for n in (0..net.graph.nodes.len()).filter(|&n| s.live[n]) {
        let half = net.graph.nodes[n].half;
        let l = s.level[n];
        if let Gate::Op { .. } = net.graph.nodes[n].gate {
            v.push((name(net, s, n, l), half));
        }
        if let Some(m) = s.last[n]
            && m >= l + 2
        {
            for j in l + 1..=m {
                v.push((name(net, s, n, j), half));
            }
        }
    }
    v
}

/// The signals of the gate outputs among `bits` (each node once).
pub fn output_names(net: &Netlist, s: &Schedule, bits: &[Bit]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut v: Vec<String> = Vec::new();
    for b in bits {
        if let Bit::Node { id, .. } = *b
            && matches!(net.graph.nodes[id].gate, Gate::Op { .. })
            && seen.insert(id)
        {
            v.push(name(net, s, id, s.level[id]));
        }
    }
    v
}

/// The chain of `net` over the waves `waves` (one store each, wave −1
/// first), every output loaded.
pub fn chain(net: &Netlist, s: &Schedule, waves: &[Vec<u32>]) -> Chain {
    build_chain(net, s, Some(waves))
}

/// The wave-free structural chain of `net` at arbitrary depth (no SPICE wave
/// evaluation and no [`MAX_DEPTH`] cap).
pub fn structural_chain(net: &Netlist, s: &Schedule) -> Chain {
    build_chain(net, s, None)
}

/// Like [`structural_chain`], refusing fail-closed before allocation if the
/// scheduled netlist exceeds [`crate::structural::MAX_STAGES`].
pub fn try_structural_chain(net: &Netlist, s: &Schedule) -> Result<Chain, String> {
    let stages = crate::structural::stage_count(net, s);
    if stages > crate::structural::MAX_STAGES {
        return Err(format!(
            "scheduled netlist has {stages} stages, exceeding limit {}",
            crate::structural::MAX_STAGES
        ));
    }
    Ok(build_chain(net, s, None))
}
