//! Translation validation for finite spatial networks, including resident FIFO words.
//!
//! Each image is specialized to a fixed marking. All register and resident
//! word values are free BV32 inputs. Forward and backward obligations cover
//! successful MIR executions. The complementary guard obligation requires
//! TNull on rejected inputs. A marking with no rejected inputs makes that
//! last obligation vacuous, which the solver reports explicitly.
//!
//! The spatial backend resolves ring addresses before assembly. Its horizon
//! is a refusal by the spatial API based on receipt ranges. The underlying
//! PISA-T moves remain physically reversible, even after a commit.
//!
//! Run `cargo run -p recant-smt --example spatial_pisa_certs -- OUTPUT_DIR`
//! for the live proofs and concrete counterexample replays.

mod certs;
mod encode;
pub mod format;
mod mutants;
mod replay;
mod rings;

pub use certs::Obligation;
pub use mutants::Mutant;
use recant_backend::spatial::{LoweredSpatialPisa, lower_spatial_to_pisa};
use recant_mir::spatial::{SchedulePolicy, SpatialProgram, SpatialState};
use recant_opt::spatial_mir_opt::{Objective, SpatialOptConfig, optimize_spatial_program};
use std::borrow::Cow;

/// An assembled image paired with the original, pre-optimization specification.
pub struct Translation<'a> {
    source: &'a SpatialProgram,
    target: Cow<'a, SpatialProgram>,
    initial: &'a SpatialState,
    image: LoweredSpatialPisa,
}

impl<'a> Translation<'a> {
    /// Lower directly or first run the placement and FIFO-sizing pass.
    /// The concrete input supplies lengths and, for optimization, a live
    /// sizing witness. No payload or register value is fixed in the proof.
    pub fn new(
        source: &'a SpatialProgram,
        initial: &'a SpatialState,
        policy: SchedulePolicy,
        objective: Option<Objective>,
    ) -> Result<Self, String> {
        let target = match objective {
            None => Cow::Borrowed(source),
            Some(objective) => {
                let config = SpatialOptConfig {
                    objective,
                    initial: Some(initial.clone()),
                    ..Default::default()
                };
                let result = optimize_spatial_program(source, config).map_err(|e| e.to_string())?;
                Cow::Owned(result.optimized)
            }
        };
        let base = lower_spatial_to_pisa(&target, policy).map_err(|e| e.to_string())?;
        let image = match base.for_input(initial).map_err(|e| e.to_string())? {
            Cow::Borrowed(_) => base,
            Cow::Owned(specialized) => specialized,
        };
        Ok(Self {
            source,
            target,
            initial,
            image,
        })
    }

    /// The actual specialized words and EXCH-RAM layout under test.
    pub fn image(&self) -> &LoweredSpatialPisa {
        &self.image
    }
}
