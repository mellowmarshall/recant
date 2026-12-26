//! Deterministic streaming ring-buffer evaluator for lowered reversible dilated
//! TCN stream classifiers, with per-tick reference parity, zero-garbage, and
//! reverse-roundtrip verification.

use crate::emit_tcn::{TcnProgram, lower_tcn};
use crate::tcn::{TcnError, TcnStreamSpec, eval_tcn_reference};
use crate::tcn_report::TCN_REPORT_SCHEMA_VERSION;
use recant_mir::interp::{self, State};
use recant_mir::ir::{Dir, Module};

/// Default R-MIR execution fuel for TCN inference (call depth is 4).
pub const TCN_RMIR_FUEL: u32 = 16;

/// Bidirectional reversible execution backend for a lowered [`TcnProgram`].
pub trait TcnExecutor {
    /// Run `main` forward from `start`, returning `(end_words, step_count)`.
    fn run_forward(&mut self, start: &[u32]) -> Result<(Vec<u32>, u64), TcnError>;

    /// Run `main` backward from `end`, returning `(restored_words, step_count)`.
    fn run_backward(&mut self, end: &[u32]) -> Result<(Vec<u32>, u64), TcnError>;
}

/// R-MIR interpreter backend for executing a verified [`TcnProgram`].
pub struct RmirTcnExecutor {
    module: Module,
    var_count: usize,
    fuel: u32,
}

impl RmirTcnExecutor {
    /// Construct an R-MIR executor from a lowered [`TcnProgram`].
    pub fn new(program: &TcnProgram) -> Result<Self, TcnError> {
        let module = program.lowered_module()?;
        recant_mir::wf::check(&module)
            .map_err(|err| TcnError::Execution(format!("R-MIR wf::check failed: {err:?}")))?;
        Ok(Self {
            module,
            var_count: program.layout.vars.len(),
            fuel: TCN_RMIR_FUEL,
        })
    }

    fn execute(&self, dir: Dir, words: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        let checked = recant_mir::wf::check(&self.module)
            .map_err(|err| TcnError::Execution(format!("R-MIR wf::check failed: {err:?}")))?;
        let state = State::flat(self.var_count, words)
            .ok_or_else(|| TcnError::Execution("failed to initialize R-MIR flat store".into()))?;
        let mut steps = 0u64;
        let end = interp::run_seen(&checked, dir, self.fuel, 0, state, |_| steps += 1)
            .map_err(|stop| TcnError::Execution(format!("R-MIR stopped ({dir:?}): {stop:?}")))?;
        Ok((end.words(), steps))
    }
}

impl TcnExecutor for RmirTcnExecutor {
    fn run_forward(&mut self, start: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        self.execute(Dir::Forward, start)
    }

    fn run_backward(&mut self, end: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        self.execute(Dir::Backward, end)
    }
}

/// Per-tick streaming evaluation record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcnStepTrace {
    /// Zero-based streaming tick index.
    pub step: usize,
    /// Newly ingested input frame (`[in_channels]`).
    pub input_frame: Vec<i8>,
    /// Oldest frame evicted from the causal sliding window (`[in_channels]`).
    pub evicted_frame: Vec<i8>,
    /// Winning discrete class index (`0..num_classes`).
    pub predicted_class_id: usize,
    /// Human-readable class enum label.
    pub predicted_label: String,
    /// Reference integer logits computed at this tick.
    pub reference_logits: Vec<i32>,
    /// True when every intermediate hidden and scratch cell equaled zero at exit.
    pub scratch_zero_verified: bool,
    /// True when reverse execution restored the initial store bit-for-bit.
    pub reverse_roundtrip_verified: bool,
    /// Forward reversible execution step count.
    pub forward_steps: u64,
    /// Backward reversible execution step count.
    pub backward_steps: u64,
}

/// Aggregate streaming telemetry report for a reversible dilated TCN classifier.
#[derive(Clone, Debug, PartialEq)]
pub struct TcnStreamReport {
    /// Canonical JSON schema version (`TCN_REPORT_SCHEMA_VERSION`).
    pub schema_version: &'static str,
    /// Model identifier from [`TcnStreamSpec::name`].
    pub model_name: String,
    /// Causal sliding window length in frames.
    pub window_len: usize,
    /// Input feature channels per frame.
    pub in_channels: usize,
    /// Number of stacked dilated causal convolution stages.
    pub num_layers: usize,
    /// Number of discrete output classes.
    pub num_classes: usize,
    /// Cumulative causal receptive field in frames.
    pub receptive_field: usize,
    /// Discrete class label table.
    pub class_labels: Vec<String>,
    /// Multiply-accumulate operations per streaming step.
    pub macs_per_step: usize,
    /// Intermediate activation cells materialized during one forward pass.
    pub naive_activation_cells: usize,
    /// Peak reversible hidden plus scratch cells live prior to uncomputation.
    pub reversible_peak_scratch_cells: usize,
    /// Residual non-zero garbage cells remaining after Bennett uncomputation (0).
    pub residual_garbage_cells: usize,
    /// Static `Burn`/`Unburn` instruction count in the lowered classifier (0).
    pub burn_ops: usize,
    /// Statically inferred worst-case erased bits in `main` (0).
    pub static_erased_bits: u64,
    /// Bits evicted per step at the sliding-window input horizon (`in_channels * 8`).
    pub input_horizon_bits: u64,
    /// Bits copied per step at the enum output horizon (`ceil(log2(num_classes))`).
    pub output_horizon_bits: u64,
    /// Total Landauer erasure bits per step (`input_horizon_bits + output_horizon_bits + 32 * burn_ops`).
    pub total_erasure_bits_per_step: u64,
    /// Ratio of naive irreversible per-step erasure bits to Bennett reversible erasure bits.
    pub erasure_reduction_ratio: f64,
    /// True when every executed tick matched the integer reference classifier.
    pub all_parity_verified: bool,
    /// True when every executed tick ended with zero hidden and scratch cells.
    pub all_scratch_zero_verified: bool,
    /// True when every executed tick passed bit-exact reverse roundtrip recovery.
    pub all_reverse_roundtrip_verified: bool,
    /// Ordered per-tick streaming trace.
    pub steps: Vec<TcnStepTrace>,
}

/// Deterministic sliding-window streaming runner for a lowered [`TcnProgram`].
pub struct TcnStreamRunner {
    program: TcnProgram,
    ring: Vec<Vec<i8>>,
    head: usize,
    steps: Vec<TcnStepTrace>,
    max_residual_garbage_cells: usize,
}

impl TcnStreamRunner {
    /// Validate and lower `spec`, initializing the causal ring buffer with layer 0's input zero point.
    pub fn new(spec: &TcnStreamSpec) -> Result<Self, TcnError> {
        let program = lower_tcn(spec)?;
        let pad_value = spec.layers[0].requant.input_zero() as i8;
        Ok(Self::from_program(program, pad_value))
    }

    /// Construct a runner from an already-lowered [`TcnProgram`] and initial window fill value.
    pub fn from_program(program: TcnProgram, initial_fill: i8) -> Self {
        let window_len = program.spec.window_len;
        let in_channels = program.spec.in_channels;
        Self {
            program,
            ring: vec![vec![initial_fill; in_channels]; window_len],
            head: 0,
            steps: Vec::new(),
            max_residual_garbage_cells: 0,
        }
    }

    /// Borrow the lowered [`TcnProgram`].
    pub fn program(&self) -> &TcnProgram {
        &self.program
    }

    /// Snapshot the current causal sliding window in NCL `[in_channels, window_len]` layout.
    pub fn current_window_ncl(&self) -> Vec<i8> {
        let l = self.program.spec.window_len;
        let c = self.program.spec.in_channels;
        let mut out = vec![0i8; c * l];
        for pos in 0..l {
            let frame = &self.ring[(self.head + pos) % l];
            for ch in 0..c {
                out[ch * l + pos] = frame[ch];
            }
        }
        out
    }

    fn candidate_window_ncl(&self, next_frame: &[i8]) -> Vec<i8> {
        let l = self.program.spec.window_len;
        let c = self.program.spec.in_channels;
        let mut out = vec![0i8; c * l];
        for pos in 0..l.saturating_sub(1) {
            let frame = &self.ring[(self.head + 1 + pos) % l];
            for ch in 0..c {
                out[ch * l + pos] = frame[ch];
            }
        }
        let last_pos = l - 1;
        for (ch, &val) in next_frame.iter().enumerate() {
            out[ch * l + last_pos] = val;
        }
        out
    }

    /// Ingest one frame (`[in_channels]`), evict the oldest frame, run forward and backward on
    /// `executor`, and assert exact parity, zero residual scratch, and bit-exact roundtrip.
    pub fn step_with<E: TcnExecutor>(
        &mut self,
        frame: &[i8],
        executor: &mut E,
    ) -> Result<TcnStepTrace, TcnError> {
        let in_channels = self.program.spec.in_channels;
        if frame.len() != in_channels {
            return Err(TcnError::ShapeMismatch {
                context: "stream input frame",
                expected: in_channels,
                actual: frame.len(),
            });
        }
        let step_idx = self.steps.len();
        let window_ncl = self.candidate_window_ncl(frame);
        let ref_out = eval_tcn_reference(&self.program.spec, &window_ncl)?;
        let window_i32: Vec<i32> = window_ncl.iter().map(|&v| i32::from(v)).collect();
        let lay = &self.program.layout;
        let start = lay.store(&window_i32, &self.program.rom);
        let (end_words, forward_steps) = executor.run_forward(&start)?;
        if end_words.len() != start.len() {
            return Err(TcnError::Execution(format!(
                "step {step_idx}: forward store width mismatch ({} vs {})",
                end_words.len(),
                start.len()
            )));
        }
        if end_words[lay.input.clone()] != start[lay.input.clone()] {
            return Err(TcnError::Execution(format!(
                "step {step_idx}: forward run mutated causal input window"
            )));
        }
        if end_words[lay.vars.len()..] != start[lay.vars.len()..] {
            return Err(TcnError::Execution(format!(
                "step {step_idx}: forward run mutated read-only ROM"
            )));
        }
        let nonzero_cells = lay
            .hidden
            .clone()
            .chain(lay.scratch.clone())
            .filter(|&idx| end_words[idx] != 0)
            .count();
        if nonzero_cells != 0 {
            return Err(TcnError::NonZeroScratch {
                step: step_idx,
                nonzero_cells,
            });
        }
        let predicted_class_id = end_words[lay.output.start] as usize;
        if predicted_class_id != ref_out.predicted_class {
            return Err(TcnError::ParityMismatch {
                step: step_idx,
                expected: ref_out.predicted_class,
                actual: predicted_class_id,
            });
        }
        let (back_words, backward_steps) = executor.run_backward(&end_words)?;
        if back_words != start {
            return Err(TcnError::ReverseRoundtripMismatch { step: step_idx });
        }
        let predicted_label = self
            .program
            .spec
            .class_labels
            .get(predicted_class_id)
            .cloned()
            .ok_or_else(|| {
                TcnError::Execution(format!(
                    "step {step_idx}: predicted class {predicted_class_id} out of range"
                ))
            })?;
        let evicted_frame = std::mem::replace(&mut self.ring[self.head], frame.to_vec());
        self.head = (self.head + 1) % self.program.spec.window_len;
        self.max_residual_garbage_cells = self.max_residual_garbage_cells.max(nonzero_cells);
        let trace = TcnStepTrace {
            step: step_idx,
            input_frame: frame.to_vec(),
            evicted_frame,
            predicted_class_id,
            predicted_label,
            reference_logits: ref_out.logits,
            scratch_zero_verified: true,
            reverse_roundtrip_verified: true,
            forward_steps,
            backward_steps,
        };
        self.steps.push(trace.clone());
        Ok(trace)
    }

    /// Feed a multi-step frame sequence using a caller-supplied reversible executor.
    pub fn run_stream_with<E: TcnExecutor>(
        &mut self,
        frames: &[Vec<i8>],
        executor: &mut E,
    ) -> Result<TcnStreamReport, TcnError> {
        for frame in frames {
            self.step_with(frame, executor)?;
        }
        Ok(self.report())
    }

    /// Feed a multi-step frame sequence using the built-in R-MIR reversible interpreter.
    pub fn run_stream(&mut self, frames: &[Vec<i8>]) -> Result<TcnStreamReport, TcnError> {
        let mut executor = RmirTcnExecutor::new(&self.program)?;
        self.run_stream_with(frames, &mut executor)
    }

    /// Build the canonical [`TcnStreamReport`] from all executed streaming steps so far.
    pub fn report(&self) -> TcnStreamReport {
        let spec = &self.program.spec;
        let geom = &self.program.geometry;
        let burn_bits = (self.program.static_burn_ops as u64).saturating_mul(32);
        let total_erasure_bits_per_step = geom
            .input_horizon_bits
            .saturating_add(geom.output_horizon_bits)
            .saturating_add(burn_bits);
        let naive_bits = geom
            .input_horizon_bits
            .saturating_add((geom.naive_activation_cells as u64).saturating_mul(8))
            .saturating_add(geom.output_horizon_bits);
        let erasure_reduction_ratio = if total_erasure_bits_per_step > 0 {
            naive_bits as f64 / total_erasure_bits_per_step as f64
        } else {
            0.0
        };
        let all_scratch_zero_verified = self.max_residual_garbage_cells == 0
            && self.steps.iter().all(|s| s.scratch_zero_verified);
        let all_reverse_roundtrip_verified =
            self.steps.iter().all(|s| s.reverse_roundtrip_verified);
        TcnStreamReport {
            schema_version: TCN_REPORT_SCHEMA_VERSION,
            model_name: spec.name.clone(),
            window_len: spec.window_len,
            in_channels: spec.in_channels,
            num_layers: spec.layers.len(),
            num_classes: spec.class_labels.len(),
            receptive_field: geom.receptive_field,
            class_labels: spec.class_labels.clone(),
            macs_per_step: geom.macs_per_step,
            naive_activation_cells: geom.naive_activation_cells,
            reversible_peak_scratch_cells: geom.reversible_peak_scratch_cells,
            residual_garbage_cells: self.max_residual_garbage_cells,
            burn_ops: self.program.static_burn_ops,
            static_erased_bits: self.program.static_erased_bits,
            input_horizon_bits: geom.input_horizon_bits,
            output_horizon_bits: geom.output_horizon_bits,
            total_erasure_bits_per_step,
            erasure_reduction_ratio,
            all_parity_verified: true,
            all_scratch_zero_verified,
            all_reverse_roundtrip_verified,
            steps: self.steps.clone(),
        }
    }
}
