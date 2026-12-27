//! The spatial checker elaborates transfers into the same AST that is
//! lowered here. No host callback implements a layer or a channel.

use super::{Config, Model, Program};
use crate::{rev_transformer, tcn::eval_tcn_reference};
use recant_ast::diag::Diagnostic;
use recant_mir::interp::{Cell, Ran, State, Stop, Streams, run_bounded_io};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, Module};
use recant_mir::spatial::{SpatialProgram, cost};
use recant_mir::{lower, park, wf};
use std::ops::Range;

const STEP_LIMIT: u32 = 50_000_000;

/// Outcome required of the actual backward execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backward {
    /// Every word and live/park flag matches the initial store.
    Restored,
    /// The first inverse commit stopped with SHorizon.
    Horizon,
}

/// One observed, reference-checked R-MIR execution.
#[derive(Debug, PartialEq, Eq)]
pub struct Verification {
    /// Signed activations or one winning class ID.
    pub output: Vec<i32>,
    /// Outcome of reversing the forward machine state.
    pub backward: Backward,
    /// Executed instructions and block ends.
    pub forward_steps: u64,
    /// Executed steps up through restoration or horizon refusal.
    pub backward_steps: u64,
    /// Forward traversal counts per channel in declaration order,
    /// including words returned by inverse calls during uncomputation.
    pub transfers: Vec<u64>,
}

fn diagnostic(ds: Vec<Diagnostic>) -> String {
    format!("{} diagnostics, first {:?}", ds.len(), ds.first())
}

fn slot(m: &Module, name: &str) -> Result<usize, String> {
    m.vars
        .iter()
        .position(|s| s == name)
        .ok_or_else(|| format!("missing lowered slot {name}"))
}

fn tensor(m: &Module, prefix: &str, len: usize) -> Result<Range<usize>, String> {
    let start = slot(m, &format!("{prefix}0"))?;
    for i in 0..len {
        if m.vars.get(start + i) != Some(&format!("{prefix}{i}")) {
            return Err(format!("noncontiguous tensor {prefix}"));
        }
    }
    Ok(start..start + len)
}

/// Only the coupled streams and the final delivery advance their FIFO
/// cursors by a net tensor. Every temporary route runs equally often in
/// both directions, restoring its original head and tail at any depth.
fn final_cursors(
    module: &Module,
    plan: &SpatialProgram,
    depth: usize,
) -> Result<Vec<(usize, u32)>, String> {
    let mut counters = Vec::new();
    for edge in &plan.topology.channels {
        let dst = &plan.topology.regions[edge.dst.0 as usize].name;
        if dst == "Output" || edge.name.starts_with("streams") || edge.name.starts_with("residual")
        {
            let offset = (edge.capacity % depth) as u32;
            for field in ["head", "tail"] {
                let name = format!("$stream${}${field}", edge.name);
                counters.push((slot(module, &name)?, offset));
            }
        }
    }
    Ok(counters)
}

impl<'a> Program<'a> {
    pub(super) fn lower(
        source: String,
        model: Model<'a>,
        config: Config,
        plan: &SpatialProgram,
        inputs: usize,
        outputs: usize,
    ) -> Result<Self, String> {
        let topology = &plan.topology;
        let parsed = recant_syntax::contracts::parse(&source).map_err(diagnostic)?;
        if parsed.edition != "2028" {
            return Err("expected spatial source".into());
        }
        let module = lower::lower(&parsed.program).map_err(diagnostic)?;
        let checked = wf::check(&module).map_err(|e| format!("R-MIR: {e:?}"))?;
        park::check(&checked).map_err(|e| format!("park: {e:?}"))?;
        let memory_words = module.declared_memory(&parsed.arrays);
        let input = tensor(&module, "Input::x", inputs)?;
        let mut counters = final_cursors(&module, plan, config.capacity)?;
        let (output, receipts) = if config.commit {
            let channel = &topology.channels.last().ok_or("no output")?.name;
            let key = format!("$stream${channel}$receipts");
            let r = parsed
                .arrays
                .iter()
                .find(|r| r.name == key && r.len as usize == outputs)
                .ok_or("invalid commit receipts")?;
            counters.push((
                slot(&module, &format!("$stream${channel}$written"))?,
                outputs as u32,
            ));
            (0..0, r.base as usize..r.base as usize + outputs)
        } else {
            (tensor(&module, "Output::y", outputs)?, 0..0)
        };
        let profiles = cost::report(plan).map_err(|e| e.to_string())?.links;
        let mut pushes = vec![None; module.procs.len()];
        for (i, edge) in topology.channels.iter().enumerate() {
            let owner = &topology.regions[edge.src.0 as usize].name;
            let sender = format!("{owner}::push_{}", edge.name);
            let proc = module
                .procs
                .iter()
                .position(|p| p.name == sender)
                .ok_or_else(|| format!("missing {sender}"))?;
            pushes[proc] = Some(i);
        }
        Ok(Self {
            source,
            module,
            model,
            config,
            input,
            output,
            receipts,
            counters,
            memory_words,
            regions: topology.regions.len(),
            profiles,
            pushes,
        })
    }

    /// Compare output and the complete forward store, then execute the
    /// inverse on that store. Only the TCN preserves its input at exit.
    pub fn verify(&self, input: &[i32]) -> Result<Verification, String> {
        if input.len() != self.input.len() || input.iter().any(|&v| i8::try_from(v).is_err()) {
            return Err("expected one signed-byte input tensor".into());
        }
        let reference = match self.model {
            Model::Tcn(spec) => {
                let bytes = input.iter().map(|&x| x as i8).collect::<Vec<_>>();
                vec![
                    eval_tcn_reference(spec, &bytes)
                        .map_err(|e| e.to_string())?
                        .predicted_class as i32,
                ]
            }
            Model::Transformer(net) => rev_transformer::forward(net, input),
        };
        let mut initial = State {
            vars: vec![Cell::default(); self.module.vars.len()],
            mem: vec![0; self.memory_words],
        };
        let mut expected = initial.clone();
        for (index, &v) in self.input.clone().zip(input) {
            initial.vars[index] = Cell::live(v as u32);
        }
        if matches!(self.model, Model::Tcn(_)) {
            expected.clone_from(&initial);
        }
        for &(index, value) in &self.counters {
            expected.vars[index] = Cell::live(value);
        }
        for (index, &v) in self.output.clone().zip(&reference) {
            expected.vars[index] = Cell::live(v as u32);
        }
        for (index, &v) in self.receipts.clone().zip(&reference) {
            expected.mem[index] = v as u32;
        }
        let checked = wf::check(&self.module).map_err(|e| format!("R-MIR: {e:?}"))?;
        let mut io = Streams::default();
        let (mut forward_steps, mut backward_steps) = (0, 0);
        let mut transfers = vec![0u64; self.profiles.len()];
        let end = run_bounded_io(
            &checked,
            Dir::Forward,
            STEP_LIMIT,
            initial.clone(),
            &mut io,
            |step| {
                forward_steps += 1;
                if let Ran::Instr(Oriented::Call { proc, .. }) = step.ran
                    && let Some(i) = self.pushes[proc]
                {
                    transfers[i] += 1;
                }
            },
        )
        .map_err(|e| format!("forward stopped: {e:?}"))?;
        for (&words, edge) in transfers.iter().zip(&self.profiles) {
            if words == 0 || !words.is_multiple_of(edge.words as u64) {
                return Err(format!("incomplete tensor traffic on {}", edge.name));
            }
        }
        let output: Vec<_> = if self.config.commit {
            io.output.iter().map(|&v| v as i32).collect()
        } else {
            end.vars[self.output.clone()]
                .iter()
                .map(|v| v.w as i32)
                .collect()
        };
        if output != reference || (!self.config.commit && !io.output.is_empty()) {
            return Err(format!(
                "R-MIR result {output:?} differs from reference {reference:?}"
            ));
        }
        if end != expected {
            let first = end
                .vars
                .iter()
                .zip(&expected.vars)
                .position(|(a, b)| a != b)
                .map(|i| &self.module.vars[i]);
            return Err(format!(
                "unexpected forward scratch, flags, FIFO or receipt state at {first:?}"
            ));
        }
        let reverse = run_bounded_io(&checked, Dir::Backward, STEP_LIMIT, end, &mut io, |_| {
            backward_steps += 1
        });
        let backward =
            match (self.config.commit, reverse) {
                (false, Ok(restored)) if restored == initial => Backward::Restored,
                (true, Err(Stop::Horizon)) => Backward::Horizon,
                (_, Err(e)) => return Err(format!("unexpected backward stop: {e:?}")),
                _ => return Err(
                    "backward execution violated the output policy or failed to restore the store"
                        .into(),
                ),
            };
        Ok(Verification {
            output,
            backward,
            forward_steps,
            backward_steps,
            transfers,
        })
    }
}
