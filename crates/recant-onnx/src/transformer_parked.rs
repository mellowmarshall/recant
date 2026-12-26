//! Parked projection weights with exact integer and whole-store verification.
//! The interpreter counts every forward instruction and block end, including
//! both boundaries and recomputation inside inverse calls.

use crate::ImportError;
use crate::attention::{MultiHeadAttention, eval_multi_head};
use crate::emit::{Layout, Rom};
use crate::emit_multi_head::{self, Writer};
use crate::emit_transformer;
use crate::rev_transformer::{self, RevTransformer};
use crate::transformer_parked_emit::{LOADER, WeightBank};
use crate::transformer_roofline::TransformerRoofline;
use recant_mir::charge_audit::{self, ChargeClassification};
use recant_mir::interp::{self, Cell, Ran, State};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Module};
use recant_mir::wf;

const FUEL: u32 = 16;

/// Allocation of nonzero, zero-point-adjusted projection coefficients.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransformerParkPolicy {
    /// Refill a bank sized to the largest projection on each call and uncall.
    #[default]
    SharedBank,
    /// Load disjoint registers for each layer's projections once at entry.
    PerLayer,
}

impl TransformerParkPolicy {
    /// Stable policy name used in roofline reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SharedBank => "SharedBank",
            Self::PerLayer => "PerLayer",
        }
    }
}

/// Static audit and dynamic measurements for the supplied sample.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformerLifecycle {
    /// Whole-module charge classification, including unreachable code.
    pub classification: ChargeClassification,
    /// Both directions satisfy the charge rules.
    pub park_sound: bool,
    /// Structural double inversion reproduces the module.
    pub involutive: bool,
    /// Static burn and unburn sites.
    pub burn_sites: usize,
    /// Physical capacity of the projection bank.
    pub parked_weight_words: usize,
    /// Peak simultaneously awake weights during computation, excluding main's loader.
    pub active_weight_words: usize,
    /// Dynamic weight parks including initialization and inverse calls.
    pub park_ops: u64,
    /// Dynamic weight wakes including unloading and inverse calls.
    pub wake_ops: u64,
    /// Forward steps, including every block end.
    pub forward_steps: u64,
    /// Backward steps, including every block end.
    pub backward_steps: u64,
    /// Sum of parked weights on entry to each forward step.
    pub parked_word_steps: u64,
    /// Fraction of all forward weight word-steps parked, zero for an empty bank.
    pub park_duty_cycle_frac: f64,
    /// Output agrees with the integer evaluator.
    pub forward_parity_verified: bool,
    /// All non-output cells, flags and ROM agree with their initial state.
    pub scratch_zero_verified: bool,
    /// The inverse restored every word and charge flag.
    pub backward_restoration_verified: bool,
}

/// A checked program and the roofline derived from its own module and run.
pub struct ParkedTransformerProgram {
    /// Generated Recant source.
    pub source: String,
    /// Immutable folded parameters and tables.
    pub rom: Rom,
    /// Input, output, hidden workspace and scalars, followed by weight slots.
    pub layout: Layout,
    /// Parsed and checked R-MIR used for verification and projection.
    pub module: Module,
    /// Static costs and measured lifecycle.
    pub report: TransformerRoofline,
}

/// Lower a reversible stack and verify a token-major pair of signed-byte streams.
pub fn lower_transformer_parked(
    net: &RevTransformer,
    policy: TransformerParkPolicy,
    input: &[i32],
) -> Result<ParkedTransformerProgram, ImportError> {
    lower(Model::Stack(net), policy, input)
}

/// Lower standalone multi-head attention. The forward run preserves the input
/// and writes a separate output. The backward run clears the output.
pub fn lower_multi_head_parked(
    block: &MultiHeadAttention,
    policy: TransformerParkPolicy,
    input: &[i32],
) -> Result<ParkedTransformerProgram, ImportError> {
    lower(Model::Attention(block), policy, input)
}

#[derive(Clone, Copy)]
pub(crate) enum Model<'a> {
    Stack(&'a RevTransformer),
    Attention(&'a MultiHeadAttention),
}

fn lower(
    model: Model<'_>,
    policy: TransformerParkPolicy,
    input: &[i32],
) -> Result<ParkedTransformerProgram, ImportError> {
    let writer = Writer {
        bank: Some(WeightBank::new(policy)),
        ..Writer::new()
    };
    let (writer, mut layout) = match model {
        Model::Stack(net) => emit_transformer::build(net, writer)?,
        Model::Attention(block) => emit_multi_head::build(block, writer)?,
    };
    if input.len() != layout.input.len() || input.iter().any(|&x| i8::try_from(x).is_err()) {
        return Err(ImportError::Graph(format!(
            "expected {} signed input bytes",
            layout.input.len()
        )));
    }
    let bank = writer
        .bank
        .as_ref()
        .ok_or_else(|| ImportError::Emit("missing transformer weight bank".into()))?;
    let words = bank.words();
    layout.vars.extend((0..words).map(|i| format!("wt{i}")));
    let (source, rom, module) = writer.compile(&layout)?;
    let reference = match model {
        Model::Stack(net) => {
            let y = rev_transformer::forward(net, input);
            if rev_transformer::inverse(net, &y) != input {
                return Err(ImportError::Emit("integer inverse mismatch".into()));
            }
            y
        }
        Model::Attention(block) => eval_multi_head(block, input),
    };
    let start = State::flat(module.vars.len(), &layout.store(input, &rom))
        .ok_or_else(|| ImportError::Emit("invalid transformer store".into()))?;
    let lifecycle = verify(&module, &layout, start, &reference, words)?;
    let report = TransformerRoofline::project(model, policy, &module, &layout, &rom, lifecycle)?;
    Ok(ParkedTransformerProgram {
        source,
        rom,
        layout,
        module,
        report,
    })
}

fn duty(parked_word_steps: u64, words: usize, steps: u64) -> f64 {
    let total = words as u64 * steps;
    if total == 0 {
        0.0
    } else {
        parked_word_steps as f64 / total as f64
    }
}

fn verify(
    module: &Module,
    layout: &Layout,
    start: State,
    reference: &[i32],
    words: usize,
) -> Result<TransformerLifecycle, ImportError> {
    let audit = charge_audit::audit(module);
    if audit.classification != ChargeClassification::ZeroBurn {
        return Err(ImportError::Emit(audit.classification_reason));
    }
    let checked = wf::check(module).map_err(|e| ImportError::Emit(format!("R-MIR wf: {e:?}")))?;
    let loader = module
        .procs
        .iter()
        .position(|p| p.name == LOADER)
        .ok_or_else(|| ImportError::Emit("missing transformer weight loader".into()))?;
    let (mut parked, mut peak) = (0usize, 0);
    let (mut parks, mut wakes, mut parked_word_steps) = (0, 0, 0);
    let (mut forward_steps, mut backward_steps) = (0, 0);
    let end = interp::run_seen(&checked, Dir::Forward, FUEL, 0, start.clone(), |step| {
        forward_steps += 1;
        parked_word_steps += parked as u64;
        if let Ran::Instr(Oriented::Flag { op, .. }) = step.ran {
            match op {
                FlagOp::Park { z: false } => {
                    parked += 1;
                    parks += 1;
                }
                FlagOp::Wake { z: false } => {
                    parked -= 1;
                    wakes += 1;
                    if step.proc != Some(loader) {
                        peak = peak.max(words - parked);
                    }
                }
                _ => {}
            }
        }
    })
    .map_err(|e| ImportError::Emit(format!("transformer forward stopped: {e:?}")))?;
    let forward_parity_verified = end.vars[layout.output.clone()]
        .iter()
        .map(|x| x.w as i32)
        .eq(reference.iter().copied());
    if !forward_parity_verified {
        return Err(ImportError::Emit(
            "transformer forward reference mismatch".into(),
        ));
    }
    let mut expected = start.clone();
    for (cell, &v) in expected.vars[layout.output.clone()]
        .iter_mut()
        .zip(reference)
    {
        *cell = Cell::live(v as u32);
    }
    let scratch_zero_verified = end == expected;
    if !scratch_zero_verified || parked != 0 || parks != wakes {
        return Err(ImportError::Emit(
            "transformer left a dirty word or flag".into(),
        ));
    }
    let back = interp::run_seen(&checked, Dir::Backward, FUEL, 0, end, |_| {
        backward_steps += 1
    })
    .map_err(|e| ImportError::Emit(format!("transformer backward stopped: {e:?}")))?;
    let backward_restoration_verified = back == start;
    if !backward_restoration_verified {
        return Err(ImportError::Emit(
            "transformer backward store mismatch".into(),
        ));
    }
    Ok(TransformerLifecycle {
        classification: audit.classification,
        park_sound: audit.park_valid && audit.involution.inverse_park_valid,
        involutive: audit.involution.holds,
        burn_sites: audit.burn_sites().count(),
        parked_weight_words: words,
        active_weight_words: peak,
        park_ops: parks,
        wake_ops: wakes,
        forward_steps,
        backward_steps,
        parked_word_steps,
        park_duty_cycle_frac: duty(parked_word_steps, words, forward_steps),
        forward_parity_verified,
        scratch_zero_verified,
        backward_restoration_verified,
    })
}
