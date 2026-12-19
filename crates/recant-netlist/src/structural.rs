//! Wave-free structural validation and exact structural counts for scheduled
//! 2LAL netlists at arbitrary depth.
//!
//! Unlike [`recant_spice::lal2_chain::Chain::check`], [`check_chain`] validates
//! the 2LAL timing rule (`fwd` at `level - 1`, `rev` at `level + 1`), signal
//! uniqueness, output port binding, and load phase without requiring SPICE wave
//! traces or [`crate::schedule::MAX_DEPTH`]. [`Stats`] reports exact structural
//! stage, copy, port, and depth counts only (no fabricated area or energy).

use std::collections::{HashMap, HashSet};

use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain::{Chain, Kind, Op, Signal, polarity};

use crate::gates::{Gate, Half};
use crate::netlist::Netlist;
use crate::schedule::Schedule;
use crate::verilog::is_verilog_ident;

/// Maximum 2LAL latch-pair stages allowed when materializing a structural chain
/// or Verilog module (fail-closed guard against oversized unrolled schedules).
pub const MAX_STAGES: usize = 250_000;

/// Exact stage count (compute gates plus Bennett pipeline-copy buffers) of a
/// scheduled netlist, computed without allocating signal strings.
pub fn stage_count(net: &Netlist, sched: &Schedule) -> usize {
    let mut total = 0usize;
    for (n, node) in net.graph.nodes.iter().enumerate() {
        if !sched.live[n] {
            continue;
        }
        if matches!(node.gate, Gate::Op { .. }) {
            total = total.saturating_add(1);
        }
        if let Some(m) = sched.last[n] {
            let l = sched.level[n];
            if m >= l + 2 {
                total = total.saturating_add((m - l) as usize);
            }
        }
    }
    total
}

/// Exact structural counts of a scheduled 2LAL netlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Word width in bits (`1..=32`).
    pub width: usize,
    /// Primary input bit signals (`Kind::Driven` from `Gate::Input`).
    pub inputs: usize,
    /// Stage output signals exported as module output ports.
    pub outputs: usize,
    /// Ideal Bennett end-copy driver ports.
    pub end_copies: usize,
    /// Deepest signal level in the schedule (including end copies).
    pub depth: isize,
    /// Buffer stages (Bennett pipeline-copy stages).
    pub buf_stages: usize,
    /// 2-input AND stages.
    pub and_stages: usize,
    /// 2-input XOR stages.
    pub xor_stages: usize,
    /// 3-input MUX stages.
    pub mux_stages: usize,
    /// Stages belonging to the forward half (compute and its copy buffers).
    pub forward_stages: usize,
    /// Stages belonging to the reverse half (uncompute and its copy buffers).
    pub reverse_stages: usize,
}

impl Stats {
    /// Total number of 2LAL latch-pair stages (`buf + and + xor + mux`).
    pub fn total_stages(&self) -> usize {
        self.buf_stages + self.and_stages + self.xor_stages + self.mux_stages
    }

    /// Concise single-line structural summary for module `top`.
    pub fn render_summary(&self, top: &str) -> String {
        format!(
            "module {top}: width={} depth={} stages={} (buf={} and={} xor={} mux={}; fwd={} rev={}) inputs={} end_copies={} outputs={}",
            self.width,
            self.depth,
            self.total_stages(),
            self.buf_stages,
            self.and_stages,
            self.xor_stages,
            self.mux_stages,
            self.forward_stages,
            self.reverse_stages,
            self.inputs,
            self.end_copies,
            self.outputs,
        )
    }
}

/// Validate the structural invariants of `ch` and its output ports `outputs`
/// without requiring SPICE wave values.
pub fn check_chain(ch: &Chain, outputs: &[String]) -> Result<(), String> {
    if ch.balanced && ch.symtree {
        return Err("chain cannot enable both balanced and symtree".into());
    }
    let mut by_name: HashMap<&str, &Signal> = HashMap::with_capacity(ch.signals.len());
    for s in &ch.signals {
        if s.name == "phi" || !is_verilog_ident(&s.name) {
            return Err(format!("invalid signal identifier {:?}", s.name));
        }
        if by_name.insert(s.name.as_str(), s).is_some() {
            return Err(format!("duplicate signal {:?}", s.name));
        }
    }
    for s in &ch.signals {
        match &s.kind {
            Kind::Driven => {}
            Kind::Stage {
                op,
                fwd,
                rev,
                gated,
            } => {
                if matches!(op, Op::Select(_)) {
                    return Err(format!(
                        "{}: Op::Select is not supported in structural Verilog",
                        s.name
                    ));
                }
                if gated.is_some() && *op != Op::Buf {
                    return Err(format!("{}: gated clocks on a {op:?} stage", s.name));
                }
                let arity = op.arity();
                if fwd.len() != arity || rev.len() != arity {
                    return Err(format!(
                        "{}: {op:?} expects {arity} inputs, got fwd={} rev={}",
                        s.name,
                        fwd.len(),
                        rev.len()
                    ));
                }
                for inp in fwd {
                    let base = polarity(inp).0;
                    let src = by_name
                        .get(base)
                        .ok_or_else(|| format!("{}: missing forward input {inp}", s.name))?;
                    if src.level != s.level - 1 {
                        return Err(format!(
                            "{}: forward input {inp} at level {}, expected {}",
                            s.name,
                            src.level,
                            s.level - 1
                        ));
                    }
                }
                for inp in rev {
                    let base = polarity(inp).0;
                    let src = by_name
                        .get(base)
                        .ok_or_else(|| format!("{}: missing reverse input {inp}", s.name))?;
                    if src.level != s.level + 1 {
                        return Err(format!(
                            "{}: reverse input {inp} at level {}, expected {}",
                            s.name,
                            src.level,
                            s.level + 1
                        ));
                    }
                }
            }
            Kind::Link { .. } => {
                return Err(format!(
                    "{}: link port is not supported in structural Verilog",
                    s.name
                ));
            }
        }
    }
    let mut seen_out = HashSet::with_capacity(outputs.len());
    for out in outputs {
        if !seen_out.insert(out.as_str()) {
            return Err(format!("duplicate output port {out:?}"));
        }
        let sig = by_name
            .get(out.as_str())
            .ok_or_else(|| format!("missing output signal {out:?}"))?;
        if !matches!(sig.kind, Kind::Stage { .. }) {
            return Err(format!("output {out:?} is not a stage signal"));
        }
    }
    for load in &ch.loads {
        let sig = by_name
            .get(load.from.as_str())
            .ok_or_else(|| format!("load references missing signal {:?}", load.from))?;
        let want_ph = (sig.level + 1).rem_euclid(TICKS as isize) as usize;
        if load.ph != want_ph {
            return Err(format!(
                "load on {:?}: phase {}, expected {want_ph}",
                load.from, load.ph
            ));
        }
    }
    Ok(())
}

/// Compute exact structural counts for a scheduled netlist and its chain.
pub fn stats(net: &Netlist, sched: &Schedule, ch: &Chain, outputs: usize) -> Stats {
    let mut inputs = 0usize;
    let mut end_copies = 0usize;
    let mut forward_stages = 0usize;
    let mut reverse_stages = 0usize;
    for (n, node) in net.graph.nodes.iter().enumerate() {
        if !sched.live[n] {
            continue;
        }
        let mut stages = match node.gate {
            Gate::Input { .. } => {
                inputs += 1;
                0
            }
            Gate::Op { .. } => 1,
        };
        if let Some(m) = sched.last[n] {
            end_copies += 1;
            let l = sched.level[n];
            if m >= l + 2 {
                stages += (m - l) as usize;
            }
        }
        match node.half {
            Half::Forward => forward_stages += stages,
            Half::Reverse => reverse_stages += stages,
        }
    }
    let mut buf_stages = 0usize;
    let mut and_stages = 0usize;
    let mut xor_stages = 0usize;
    let mut mux_stages = 0usize;
    for s in &ch.signals {
        if let Kind::Stage { op, .. } = s.kind {
            match op {
                Op::Buf => buf_stages += 1,
                Op::And => and_stages += 1,
                Op::Xor => xor_stages += 1,
                Op::Mux => mux_stages += 1,
                Op::Select(_) => {}
            }
        }
    }
    Stats {
        width: net.width,
        inputs,
        outputs,
        end_copies,
        depth: sched.depth(),
        buf_stages,
        and_stages,
        xor_stages,
        mux_stages,
        forward_stages,
        reverse_stages,
    }
}
