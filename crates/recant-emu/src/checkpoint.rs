//! Periodic reversible checkpointing and bidirectional seek engine for PISA-T.
//!
//! Captures immutable [`Machine`] snapshots every `stride` cycles during a
//! bounded forward run, then serves arbitrary `seek(target_cycle)` queries by
//! selecting the nearest checkpoint and stepping either forward (`Dir::Forward`)
//! or backward (`Dir::Backward`, flipping direction back on completion) when
//! the next checkpoint is closer, reversible, and non-trapped.

use std::fmt;

use crate::asm::Program;
use crate::checkpoint_index::{
    code_has_horizon, index_horizon_free, index_stepwise, push_checkpoint,
};
use crate::code::Code;
use crate::machine::{Dir, Machine, Res, Trap};
use crate::step::{DEFAULT_STEPS, run_code_counted};

/// Default DoS cap on stored checkpoints in one [`CheckpointIndex`].
pub const DEFAULT_MAX_CHECKPOINTS: usize = 4_096;

/// Hard upper bound on stored checkpoints accepted by [`CheckpointConfig`].
pub const HARD_MAX_CHECKPOINTS: usize = 65_536;

/// Configuration for building a [`CheckpointIndex`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckpointConfig {
    /// Capture one checkpoint every `stride` completed cycles (must be `>= 1`).
    pub stride: u64,
    /// Maximum forward cycles to index.
    pub max_steps: u64,
    /// Upper bound on stored checkpoints (`1..=HARD_MAX_CHECKPOINTS`).
    pub max_checkpoints: usize,
}

impl Default for CheckpointConfig {
    fn default() -> CheckpointConfig {
        CheckpointConfig {
            stride: 64,
            max_steps: DEFAULT_STEPS,
            max_checkpoints: DEFAULT_MAX_CHECKPOINTS,
        }
    }
}

impl CheckpointConfig {
    /// Construct a configuration with explicit `stride` and `max_steps`.
    pub fn new(stride: u64, max_steps: u64) -> CheckpointConfig {
        CheckpointConfig {
            stride,
            max_steps,
            max_checkpoints: DEFAULT_MAX_CHECKPOINTS,
        }
    }

    /// Override the maximum number of checkpoints stored by the index.
    pub fn with_max_checkpoints(mut self, max_checkpoints: usize) -> CheckpointConfig {
        self.max_checkpoints = max_checkpoints;
        self
    }
}

/// Fail-closed error returned by [`CheckpointIndex`] construction or `seek`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckpointError {
    /// `stride` was zero.
    InvalidStride,
    /// `max_checkpoints` was zero or exceeded [`HARD_MAX_CHECKPOINTS`].
    InvalidMaxCheckpoints {
        /// Requested maximum checkpoint count.
        requested: usize,
        /// Hard maximum permitted checkpoint count.
        limit: usize,
    },
    /// Forward indexing needed more checkpoints than `max_checkpoints`.
    CheckpointLimitExceeded {
        /// Configured checkpoint limit.
        limit: usize,
        /// Cycle at which the limit was reached.
        cycle: u64,
    },
    /// Initial machine direction is unsupported (only `Dir::Forward` is indexed).
    UnsupportedDirection(Dir),
    /// Requested `target_cycle` exceeds the indexed run length `max_cycle`.
    OutOfRange {
        /// Requested cycle.
        target: u64,
        /// Maximum valid cycle in this index (`total_cycles`).
        max_cycle: u64,
    },
    /// Unexpected trap encountered while replaying from a checkpoint.
    SeekTrap {
        /// Requested target cycle.
        target: u64,
        /// Trap that interrupted replay.
        trap: Trap,
    },
}

impl fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckpointError::InvalidStride => write!(f, "checkpoint stride must be >= 1"),
            CheckpointError::InvalidMaxCheckpoints { requested, limit } => write!(
                f,
                "max_checkpoints {requested} out of valid range 1..={limit}"
            ),
            CheckpointError::CheckpointLimitExceeded { limit, cycle } => {
                write!(f, "checkpoint limit {limit} exceeded at cycle {cycle}")
            }
            CheckpointError::UnsupportedDirection(dir) => write!(
                f,
                "checkpoint indexing requires Dir::Forward, found {dir:?}"
            ),
            CheckpointError::OutOfRange { target, max_cycle } => write!(
                f,
                "target cycle {target} exceeds indexed run length {max_cycle}"
            ),
            CheckpointError::SeekTrap { target, trap } => {
                write!(f, "unexpected trap {trap} while seeking to cycle {target}")
            }
        }
    }
}

impl std::error::Error for CheckpointError {}

/// Direction chosen by [`CheckpointIndex::seek`] to reach `target_cycle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeekDirection {
    /// Target cycle landed directly on a stored checkpoint (`0` steps executed).
    ExactHit,
    /// Replayed forward from the preceding checkpoint.
    Fwd,
    /// Reversed backward from the following reversible non-trapped checkpoint.
    Bwd,
}

/// One immutable checkpoint snapshot captured during forward indexing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// Completed forward cycle index (`0` = initial state).
    pub cycle: u64,
    /// Immutable snapshot of machine state at `cycle` (`state.dir == Dir::Forward`).
    pub state: Machine,
    /// Whether the interval from the preceding checkpoint to `cycle` contained
    /// zero horizon instructions (`BURN`, `IN_EXCH`, `OUT_COMMIT`) and did not trap.
    pub reversible_from_prev: bool,
    /// Whether execution stopped with a trap right at this checkpoint cycle.
    pub is_trapped: bool,
}

/// Result returned by [`CheckpointIndex::seek`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeekResult {
    /// Reached cycle index.
    pub cycle: u64,
    /// Number of PISA-T steps executed to reach `cycle` from the chosen checkpoint.
    pub steps_executed: u64,
    /// Direction taken from the chosen checkpoint.
    pub direction_used: SeekDirection,
    /// Cycle index of the checkpoint used as the seek starting point.
    pub checkpoint_cycle: u64,
    /// Restored [`Machine`] state at `cycle` (always `Dir::Forward`).
    pub machine: Machine,
    /// Stop trap if `cycle == total_cycles` and execution stopped with a trap.
    pub stop_trap: Option<Trap>,
}

/// Indexed forward execution trace supporting bidirectional reversible `seek`.
#[derive(Clone, Debug)]
pub struct CheckpointIndex {
    stride: u64,
    total_cycles: u64,
    stop_trap: Option<Trap>,
    checkpoints: Vec<Checkpoint>,
    code: Code,
}

impl CheckpointIndex {
    /// Run `program` forward from its initial machine state and build a checkpoint index.
    pub fn from_program(
        program: &Program,
        config: CheckpointConfig,
    ) -> Result<CheckpointIndex, CheckpointError> {
        CheckpointIndex::from_machine(program.machine.clone(), Some(program.code()), config)
    }

    /// Run `initial` forward up to `config.max_steps` and capture periodic checkpoints.
    pub fn from_machine(
        initial: Machine,
        code: Option<&Code>,
        config: CheckpointConfig,
    ) -> Result<CheckpointIndex, CheckpointError> {
        if config.stride == 0 {
            return Err(CheckpointError::InvalidStride);
        }
        if config.max_checkpoints == 0 || config.max_checkpoints > HARD_MAX_CHECKPOINTS {
            return Err(CheckpointError::InvalidMaxCheckpoints {
                requested: config.max_checkpoints,
                limit: HARD_MAX_CHECKPOINTS,
            });
        }
        if initial.dir != Dir::Forward {
            return Err(CheckpointError::UnsupportedDirection(initial.dir));
        }

        let code_owned = match code {
            Some(c) if c.is_of_prog(&initial.prog) => c.clone(),
            _ => Code::from_prog(&initial.prog),
        };
        let mut checkpoints = Vec::new();
        push_checkpoint(
            &mut checkpoints,
            config.max_checkpoints,
            Checkpoint {
                cycle: 0,
                state: initial.clone(),
                reversible_from_prev: false,
                is_trapped: false,
            },
        )?;

        let (total_cycles, stop_trap) = if !code_has_horizon(&code_owned)
            && initial.regs.len() == 32
            && initial.park.len() == 32
        {
            index_horizon_free(initial, &code_owned, config, &mut checkpoints)?
        } else {
            index_stepwise(initial, &code_owned, config, &mut checkpoints)?
        };

        Ok(CheckpointIndex {
            stride: config.stride,
            total_cycles,
            stop_trap,
            checkpoints,
            code: code_owned,
        })
    }

    /// Configured checkpoint stride in cycles.
    pub fn stride(&self) -> u64 {
        self.stride
    }

    /// Total completed forward cycles indexed.
    pub fn total_cycles(&self) -> u64 {
        self.total_cycles
    }

    /// Trap that halted the forward indexing run, if any.
    pub fn stop_trap(&self) -> Option<Trap> {
        self.stop_trap
    }

    /// Stored immutable checkpoints in ascending cycle order.
    pub fn checkpoints(&self) -> &[Checkpoint] {
        &self.checkpoints
    }

    /// Number of stored checkpoints.
    pub fn checkpoint_count(&self) -> usize {
        self.checkpoints.len()
    }

    /// Seek to `target_cycle` using the nearest checkpoint, stepping backward
    /// (`SeekDirection::Bwd`) from the following reversible non-trapped
    /// checkpoint whenever strictly closer than forward replay.
    pub fn seek(&self, target_cycle: u64) -> Result<SeekResult, CheckpointError> {
        if target_cycle > self.total_cycles {
            return Err(CheckpointError::OutOfRange {
                target: target_cycle,
                max_cycle: self.total_cycles,
            });
        }
        let end_trap = (target_cycle == self.total_cycles)
            .then_some(self.stop_trap)
            .flatten();

        match self
            .checkpoints
            .binary_search_by_key(&target_cycle, |cp| cp.cycle)
        {
            Ok(idx) => {
                let cp = &self.checkpoints[idx];
                Ok(SeekResult {
                    cycle: target_cycle,
                    steps_executed: 0,
                    direction_used: SeekDirection::ExactHit,
                    checkpoint_cycle: cp.cycle,
                    machine: cp.state.clone(),
                    stop_trap: end_trap,
                })
            }
            Err(idx) => {
                let prev = &self.checkpoints[idx - 1];
                let fwd_dist = target_cycle - prev.cycle;
                if let Some(next) = self.checkpoints.get(idx)
                    && !next.is_trapped
                    && next.reversible_from_prev
                {
                    let bwd_dist = next.cycle - target_cycle;
                    if bwd_dist < fwd_dist {
                        let start = next.state.with_dir(Dir::Backward);
                        let (res, _) = run_code_counted(bwd_dist, Res::Run(start), &self.code);
                        match res {
                            Res::Run(mut m) => {
                                m.dir = Dir::Forward;
                                return Ok(SeekResult {
                                    cycle: target_cycle,
                                    steps_executed: bwd_dist,
                                    direction_used: SeekDirection::Bwd,
                                    checkpoint_cycle: next.cycle,
                                    machine: m,
                                    stop_trap: end_trap,
                                });
                            }
                            Res::Stop(Trap::THorizon, _) => {}
                            Res::Stop(trap, _) => {
                                return Err(CheckpointError::SeekTrap {
                                    target: target_cycle,
                                    trap,
                                });
                            }
                        }
                    }
                }

                let (res, _) = run_code_counted(fwd_dist, Res::Run(prev.state.clone()), &self.code);
                match res {
                    Res::Run(m) => Ok(SeekResult {
                        cycle: target_cycle,
                        steps_executed: fwd_dist,
                        direction_used: SeekDirection::Fwd,
                        checkpoint_cycle: prev.cycle,
                        machine: m,
                        stop_trap: end_trap,
                    }),
                    Res::Stop(trap, _) => Err(CheckpointError::SeekTrap {
                        target: target_cycle,
                        trap,
                    }),
                }
            }
        }
    }
}
