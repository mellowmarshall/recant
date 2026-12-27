#![doc = "Symbolic execution of a checked static firing order."]

use super::{SchedulePolicy, ring::Ring, schedule::schedule_marked};
use crate::smtlib::{MAX_QUERY_BYTES, Script, Sort, and, app, eq, lit};
use crate::spatial_l13_fifo::{bv_add, bv_xor};
use recant_mir::spatial::{ChannelId, ChannelOp, RegionId, SpatialError, SpatialProgram};
use std::collections::BTreeMap;

/// BV32 terms in register index order, keyed by stable region ID.
pub type Registers = BTreeMap<RegionId, Vec<String>>;

/// Free input words, their definitions and one forward traversal.
#[derive(Debug)]
pub struct Encoding {
    /// SMT-LIB declarations and definitions without assertions.
    pub script: Script,
    /// Names of the initial registers.
    pub inputs: Registers,
    /// Symbolic execution conditional on [Trace::no_trap].
    pub output: Trace,
}

/// Symbolic boundary state. A second traversal can continue on the same rings.
#[derive(Debug)]
pub struct Trace {
    /// Final register terms.
    pub registers: Registers,
    /// Per-channel commit receipts in pop order.
    pub committed: BTreeMap<ChannelId, Vec<String>>,
    pub(super) channels: BTreeMap<ChannelId, Ring>,
    guards: Vec<String>,
}

pub(super) fn input_name(region: RegionId, index: usize) -> String {
    format!("r_init_{}_{index}", region.0)
}

/// Validate before declaring any input. Each arithmetic result has a fresh
/// definition to bound script growth even when registers are read repeatedly.
pub fn encode(program: &SpatialProgram, policy: SchedulePolicy) -> Result<Encoding, String> {
    Ok(encode_marked(program, policy, &BTreeMap::new())?.0)
}

pub(crate) type Tokens = BTreeMap<ChannelId, Vec<String>>;

pub(crate) fn encode_marked(
    program: &SpatialProgram,
    policy: SchedulePolicy,
    occupied: &BTreeMap<ChannelId, usize>,
) -> Result<(Encoding, Tokens), String> {
    let order = schedule_marked(program, policy, occupied).map_err(|e| e.to_string())?;
    let mut script = Script::new();
    let mut inputs = Registers::new();
    for r in &program.topology.regions {
        if r.local_words > MAX_QUERY_BYTES / "(declare-const r (_ BitVec 32))".len() {
            return Err("spatial input declarations exceed the query limit".into());
        }
        let mut words = Vec::new();
        for idx in 0..r.local_words {
            words.push(script.declare(&input_name(r.id, idx), Sort::Bv(32)));
            check_size(&script)?;
        }
        inputs.insert(r.id, words);
    }
    let mut output = Trace::new(program, &inputs);
    let mut tokens = Tokens::new();
    let mut guards = Vec::new();
    for (&id, &len) in occupied {
        let ring = output.channels.get_mut(&id).ok_or("unknown FIFO")?;
        for index in 0..len {
            let word = script.declare(&format!("fifo_init_{}_{index}", id.0), Sort::Bv(32));
            check_size(&script)?;
            ring.push(false, word.clone(), &mut guards)
                .map_err(|e| e.to_string())?;
            tokens.entry(id).or_default().push(word);
        }
    }
    output.run(&mut script, program, policy, order)?;
    output.guards.extend(guards);
    Ok((
        Encoding {
            script,
            inputs,
            output,
        },
        tokens,
    ))
}

fn check_size(script: &Script) -> Result<(), String> {
    if script.text().len() > MAX_QUERY_BYTES / 2 {
        return Err("spatial certificate exceeds the two-check query limit".into());
    }
    Ok(())
}

impl Trace {
    /// Exact condition for a successful traversal, including every dynamic
    /// width, empty destination and clean slot check.
    pub fn no_trap(&self) -> String {
        and(&self.guards)
    }

    /// Words in logical FIFO order, independent of slot indices or capacity.
    pub fn resident(&self) -> BTreeMap<ChannelId, Vec<String>> {
        self.channels
            .iter()
            .map(|(&id, q)| (id, q.resident()))
            .collect()
    }

    pub(super) fn restored(&self) -> String {
        and(&self
            .channels
            .values()
            .map(Ring::restored)
            .collect::<Vec<_>>())
    }

    pub(super) fn new(program: &SpatialProgram, inputs: &Registers) -> Self {
        Self {
            registers: inputs.clone(),
            committed: BTreeMap::new(),
            channels: program
                .topology
                .channels
                .iter()
                .map(|ch| (ch.id, Ring::new(ch)))
                .collect(),
            guards: Vec::new(),
        }
    }

    pub(super) fn run(
        &mut self,
        script: &mut Script,
        program: &SpatialProgram,
        policy: SchedulePolicy,
        order: Vec<(RegionId, ChannelOp)>,
    ) -> Result<(), String> {
        self.guards.clear();
        script.comment(&format!("Spatial MIR {policy:?}"));
        for ch in &program.topology.channels {
            script.comment(&format!(
                "FIFO {} from {} to {} capacity {} width {} link {}",
                ch.id.0,
                ch.src.0,
                ch.dst.0,
                ch.capacity,
                ch.word_bits,
                ch.link.name()
            ));
        }
        for (id, op) in order {
            script.comment(&format!("region {} {op:?}", id.0));
            self.step(script, id, op).map_err(|e| e.to_string())?;
            check_size(script)?;
        }
        Ok(())
    }

    fn step(
        &mut self,
        script: &mut Script,
        id: RegionId,
        op: ChannelOp,
    ) -> Result<(), SpatialError> {
        use ChannelOp::*;
        let regs = self
            .registers
            .get_mut(&id)
            .ok_or(SpatialError::UnknownRegion(id))?;
        match op {
            Send { channel, reg } | Unrecv { channel, reg } => {
                let word = std::mem::replace(&mut regs[reg], lit(32, 0));
                self.channels
                    .get_mut(&channel)
                    .ok_or(SpatialError::UnknownChannel(channel))?
                    .push(matches!(op, Unrecv { .. }), word, &mut self.guards)?;
            }
            Recv { channel, reg } | Unsend { channel, reg } => {
                self.guards.push(eq(&regs[reg], &lit(32, 0)));
                regs[reg] = self
                    .channels
                    .get_mut(&channel)
                    .ok_or(SpatialError::UnknownChannel(channel))?
                    .pop(matches!(op, Unsend { .. }))?;
            }
            Commit { channel } => {
                let word = self
                    .channels
                    .get_mut(&channel)
                    .ok_or(SpatialError::UnknownChannel(channel))?
                    .pop(false)?;
                self.committed.entry(channel).or_default().push(word);
            }
            AddImm { reg, imm } => {
                let sum = bv_add(&regs[reg], &lit(32, u64::from(imm)));
                regs[reg] = script.define("add", Sort::Bv(32), &sum);
            }
            XorReg { dst, src } => {
                let xor = bv_xor(&regs[dst], &regs[src]);
                regs[dst] = script.define("xor", Sort::Bv(32), &xor);
            }
            SwapReg { a, b } => regs.swap(a, b),
            RotlImm { reg, bits } => {
                let shift = bits % 32;
                if shift != 0 {
                    let term = app(&format!("(_ rotate_left {shift})"), &[&regs[reg]]);
                    regs[reg] = script.define("rot", Sort::Bv(32), &term);
                }
            }
        }
        Ok(())
    }
}
