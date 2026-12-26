#![doc = "Resident weight registers for reversible TCN classification."]

use crate::emit::ProcWriter;
use crate::emit_tcn::{TcnProgram, build_tcn};
use crate::tcn::{MAX_TCN_STORE_WORDS, TcnError, TcnStreamSpec};
use crate::tcn_stream::TCN_RMIR_FUEL;
use recant_mir::charge_audit::{self, ChargeClassification};
use recant_mir::interp::{self, Ran, State};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Module};
use std::collections::BTreeMap;

/// Allocation of the immutable, zero-point-adjusted coefficients used by MACs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParkedWeightConfig {
    /// Identical shifted coefficients share one register, even across layers.
    #[default]
    SharedValues,
    /// Keep a separate register for every referenced ROM weight address.
    PerWeight,
}

/// Audit and interpreter counts for one classification on the initial padded window.
#[derive(Clone, Debug, PartialEq)]
pub struct WeightLifecycle {
    /// Static classification of the entire module.
    pub classification: ChargeClassification,
    /// Park flags are valid in the module and its inverse.
    pub park_sound: bool,
    /// Inversion twice returns the original module.
    pub involutive: bool,
    /// Static burn and unburn sites, including unreachable procedures.
    pub burn_sites: usize,
    /// Dynamic weight parks, including initial loading and inverse calls.
    pub park_ops: u64,
    /// Dynamic weight wakes, including final unloading and inverse calls.
    pub wake_ops: u64,
    /// Resident 32-bit words parked between uses.
    pub parked_weight_words: usize,
    /// Peak simultaneously awake weight registers during computation.
    pub active_weight_words: usize,
    /// Fraction of weight word-steps parked at step entry, including setup and teardown.
    pub park_duty_cycle_frac: f64,
}

/// A classifier usable with the standard streaming executor, plus its verified lifecycle.
pub struct ParkedTcnProgram {
    /// Source, store layout, geometry and read-only ROM.
    pub program: TcnProgram,
    /// Audited module used for lifecycle and cost projections.
    pub module: Module,
    /// Weight residency and soundness.
    pub lifecycle: WeightLifecycle,
}

/// Lower a Baby Jev classifier with peak parking around every coefficient read.
/// The inverse loader clears all bank words and returns them live at the main boundary.
pub fn lower_tcn_parked(
    spec: &TcnStreamSpec,
    config: &ParkedWeightConfig,
) -> Result<ParkedTcnProgram, TcnError> {
    let mut bank = WeightBank::new(*config);
    let (program, module) = build_tcn(spec, Some(&mut bank))?;
    let fill = spec.layers[0].requant.input_zero();
    let input = vec![fill; program.layout.input.len()];
    let start = program.layout.store(&input, &program.rom);
    let lifecycle = bank.inspect(&module, &start)?;
    Ok(ParkedTcnProgram {
        program,
        module,
        lifecycle,
    })
}

pub(crate) struct WeightBank {
    config: ParkedWeightConfig,
    slots: BTreeMap<usize, usize>,
    addresses: Vec<usize>,
}

impl WeightBank {
    pub(crate) fn new(config: ParkedWeightConfig) -> Self {
        Self {
            config,
            slots: BTreeMap::new(),
            addresses: Vec::new(),
        }
    }

    pub(crate) fn write_tap(&mut self, pw: &mut ProcWriter<'_>, x: &str, addr: usize, weight: u32) {
        let key = match self.config {
            ParkedWeightConfig::SharedValues => weight as usize,
            ParkedWeightConfig::PerWeight => addr,
        };
        let slot = self.slots.entry(key).or_insert_with(|| {
            self.addresses.push(addr);
            self.addresses.len() - 1
        });
        pw.stmt(format_args!(
            "wake wt{slot}; acc += {x} * wt{slot}; park wt{slot}"
        ));
    }

    pub(crate) fn declare(&self, vars: &mut Vec<String>) -> Result<(), TcnError> {
        let actual = vars.len() + self.addresses.len();
        if actual > MAX_TCN_STORE_WORDS {
            return Err(TcnError::LimitExceeded {
                what: "parked store words",
                actual,
                limit: MAX_TCN_STORE_WORDS,
            });
        }
        vars.extend((0..self.addresses.len()).map(|i| format!("wt{i}")));
        Ok(())
    }

    pub(crate) fn write_loader(&self, source: &mut String) {
        let mut load = ProcWriter::start(source, format_args!("tcn_load"));
        for (i, addr) in self.addresses.iter().enumerate() {
            load.stmt(format_args!("wt{i} ^= m[{addr}]; park wt{i}"));
        }
        load.finish();
    }

    pub(crate) fn inspect(
        &self,
        module: &Module,
        start: &[u32],
    ) -> Result<WeightLifecycle, TcnError> {
        let audit = charge_audit::audit(module);
        if audit.classification != ChargeClassification::ZeroBurn {
            return Err(TcnError::Emit(audit.classification_reason));
        }
        let checked = recant_mir::wf::check(module)
            .map_err(|e| TcnError::Emit(format!("R-MIR wf failed: {e:?}")))?;
        let state = State::flat(module.vars.len(), start)
            .ok_or_else(|| TcnError::Execution("invalid parked store".into()))?;
        let words = self.addresses.len();
        let mut parked = 0usize;
        let mut peak = 0;
        let mut parks = 0;
        let mut wakes = 0;
        let mut parked_steps = 0u64;
        let mut steps = 0u64;
        let loader = module.procs.iter().position(|p| p.name == "tcn_load");
        interp::run_seen(&checked, Dir::Forward, TCN_RMIR_FUEL, 0, state, |step| {
            steps += 1;
            parked_steps += parked as u64;
            if let Ran::Instr(Oriented::Flag { op, .. }) = step.ran {
                match op {
                    FlagOp::Park { z: false } => {
                        parked += 1;
                        parks += 1;
                    }
                    FlagOp::Wake { z: false } => {
                        parked -= 1;
                        wakes += 1;
                        if step.proc != loader {
                            peak = peak.max(words - parked);
                        }
                    }
                    _ => {}
                }
            }
        })
        .map_err(|e| TcnError::Execution(format!("parked classification stopped: {e:?}")))?;
        Ok(WeightLifecycle {
            classification: audit.classification,
            park_sound: audit.park_valid && audit.involution.inverse_park_valid,
            involutive: audit.involution.holds,
            burn_sites: audit.burn_sites().count(),
            park_ops: parks,
            wake_ops: wakes,
            parked_weight_words: words,
            active_weight_words: peak,
            park_duty_cycle_frac: parked_steps as f64 / (words as u64 * steps) as f64,
        })
    }
}
