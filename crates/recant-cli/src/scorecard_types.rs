//! Report data types for the Beachhead Crypto & DSP Scorecard (#52).

use crate::analyze::Tier;
use crate::profile::Class;
use crate::scorecard_opt::KernelOpt;
use recant_energy::{Estimate, EtaBreakeven, Params};

/// Options controlling how [`crate::scorecard::build`] collects scorecard data.
#[derive(Clone, Debug, Default)]
pub struct ScorecardOpts {
    /// Measure real PicoRV32 RV32IM retired instruction counts for lifted
    /// kernels via `recant_baseline::kernel::count` (requires Icarus Verilog
    /// under `RECANT_TOOLS` / `config/tools-dir`).
    pub measure_rv32: bool,
    /// Also run each lifted kernel under `--lift F --opt` and report its
    /// optimized figures only when Z3 proves them (`crate::scorecard_opt`).
    pub opt: bool,
}

/// One measured/sampled CMOS Baseline A row.
#[derive(Clone, Debug)]
pub struct BaselineRow {
    /// Workload row label in Baseline A.
    pub label: String,
    /// Measurement mode (`measured` or `sampled`).
    pub figure: String,
    /// Clock cycles on gated PicoRV32.
    pub cycles: u64,
    /// Retired RV32IM instructions.
    pub retired: u64,
    /// Total measured/sampled energy in nanojoules.
    pub energy_nj: f64,
    /// Energy per retired instruction in picojoules.
    pub pj_per_instr: f64,
    /// Switching activity factor.
    pub alpha_cmos: f64,
}

/// How a kernel's CMOS reference count `N_CMOS` was obtained (or why not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CmosStatus {
    /// Measured directly on PicoRV32 RV32IM RTL via `recant_baseline::kernel::count`.
    Measured(u64),
    /// `--cmos-rv32` was requested, but the kernel harness could not measure this kernel.
    Unavailable(String),
    /// `--cmos-rv32` was not requested for this run.
    NotRequested,
}

/// Profitability figures computed from a real measured `N_CMOS`.
#[derive(Clone, Debug)]
pub struct Profitability {
    /// Energy ratio and multiplier estimate (`Reference::Measured`).
    pub estimate: Estimate,
    /// Profitability tier and `(M_low, M_high)` bounds.
    pub tier: Option<(Tier, f64, f64)>,
    /// Closed-form breakeven `eta*` band.
    pub breakeven: EtaBreakeven,
}

/// Counts (and optional measured profitability) at one execution level (R-MIR or PISA-T).
#[derive(Clone, Debug)]
pub struct LevelReport {
    /// Total dynamic steps executed at this level.
    pub steps: u64,
    /// Dynamic step counts indexed by [`Class`].
    pub counts: [u64; crate::profile::CLASS_COUNT],
    /// Whether the level completed without stopping early.
    pub finished: bool,
    /// Profitability figures when backed by a measured `N_CMOS`; `None` otherwise.
    pub profitability: Option<Profitability>,
}

impl LevelReport {
    /// Steps recorded for class `c`.
    pub fn count(&self, c: Class) -> u64 {
        self.counts[c as usize]
    }
}

/// Upper-bound `N_CMOS` sanity check comparing a single kernel's PISA-T
/// cost against its parent whole-workload Baseline A `retired` count.
#[derive(Clone, Debug)]
pub struct WholeBaselineCheck {
    /// Baseline A whole-workload row label.
    pub baseline_label: String,
    /// Whole-workload Baseline A retired RV32IM instruction count (`N_CMOS_whole >= N_CMOS_kernel`).
    pub n_cmos_whole: u64,
    /// PISA-T profitability evaluated against `n_cmos_whole`.
    pub pisa: Profitability,
}

/// Full dynamic profile (and optional measured profitability) of one lifted beachhead kernel.
#[derive(Clone, Debug)]
pub struct KernelReport {
    /// Parent beachhead workload name.
    pub workload: String,
    /// Full Rust function path lifted from RV32IM IR.
    pub func: String,
    /// Whether the lifted program uses data memory (`recant_lift::wrap`).
    pub memory_backed: bool,
    /// Kernel-level RV32IM CMOS measurement status.
    pub cmos: CmosStatus,
    /// Distinct source lines with dynamic `burn` steps.
    pub erasure_sites: usize,
    /// Architectural R-MIR counts and optional measured profitability.
    pub rmir: LevelReport,
    /// Compiled PISA-T counts and optional measured profitability.
    pub pisa: LevelReport,
    /// Optional whole-workload Baseline A upper-bound `N_CMOS` sanity check.
    pub whole_baseline_check: Option<WholeBaselineCheck>,
    /// The `--opt` verdict and certified figures; `None` without `--opt`.
    pub opt: Option<KernelOpt>,
}

/// Top-level entry lift status for one beachhead workload.
#[derive(Clone, Debug)]
pub struct EntryStatus {
    /// Entry function path or method display name.
    pub name: String,
    /// Whether `recant-lift` lifted this entry.
    pub lifted: bool,
    /// Concise refusal reason when `lifted` is false.
    pub reason: Option<String>,
    /// Whole-entry profile on Baseline A's exact inputs (#704, #726, #781).
    pub whole: Option<EntryProfile>,
}

/// How a whole entry's inputs are lifted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryShape {
    /// A read-only slice at a stated capacity (the longest Baseline A
    /// input).
    Slice {
        /// The capacity in elements.
        capacity: u32,
    },
    /// Fixed-size arrays (`&[T; N]`, `&mut [T; N]`).
    FixedArrays,
    /// One fixed struct (`&mut PidQ15`), one data word per field.
    FixedStruct,
}

impl EntryShape {
    /// The shape's name in the JSON.
    pub fn name(self) -> &'static str {
        match self {
            EntryShape::Slice { .. } => "slice",
            EntryShape::FixedArrays => "fixed_arrays",
            EntryShape::FixedStruct => "fixed_struct",
        }
    }
}

/// Dynamic profile of a whole entry run on Baseline A's exact inputs: a
/// slice entry lifted at a stated capacity, one call per input (#704), a
/// fixed-array entry, one call per unit of input (#726), or a fixed-struct
/// entry, one call per sample of a closed loop (#781). Counts are summed
/// over the calls.
#[derive(Clone, Debug)]
pub struct EntryProfile {
    /// How the entry's inputs are lifted.
    pub shape: EntryShape,
    /// Byte length of each Baseline A input, in order (empty for an entry
    /// on samples).
    pub input_lens: Vec<usize>,
    /// The samples of a closed loop the entry runs in, one call each;
    /// `None` for an entry on byte inputs.
    pub samples: Option<usize>,
    /// Entry calls profiled over all inputs.
    pub calls: usize,
    /// Distinct source lines with dynamic `burn` steps, over all calls.
    pub erasure_sites: usize,
    /// R-MIR counts summed over the calls (profitability is never set here).
    pub rmir: LevelReport,
    /// PISA-T counts summed over the calls (profitability is never set here).
    pub pisa: LevelReport,
    /// PISA-T against each same-input Baseline A row.
    pub checks: Vec<EntryBaselineCheck>,
}

impl EntryProfile {
    /// The stated slice capacity; `None` unless the entry is a slice.
    pub fn capacity(&self) -> Option<u32> {
        match self.shape {
            EntryShape::Slice { capacity } => Some(capacity),
            _ => None,
        }
    }
}

/// PISA-T of a whole entry against one same-input Baseline A row.
#[derive(Clone, Debug)]
pub struct EntryBaselineCheck {
    /// What the row's `retired` count is relative to the entry's own `N_CMOS`.
    pub reads_as: String,
    /// The row's count and PISA-T's profitability against it.
    pub check: WholeBaselineCheck,
}

/// One of the 12 beachhead workloads in the scorecard.
#[derive(Clone, Debug)]
pub struct WorkloadReport {
    /// Beachhead workload identifier.
    pub name: String,
    /// Domain category (`Crypto`, `DSP`, or `Control`).
    pub domain: String,
    /// Baseline A CMOS row(s) paired with this workload.
    pub baselines: Vec<BaselineRow>,
    /// Top-level RV32IM lift status.
    pub entry: EntryStatus,
    /// Lifted representative kernels profiled for this workload.
    pub kernels: Vec<KernelReport>,
}

/// Complete Beachhead Crypto & DSP Scorecard.
#[derive(Clone, Debug)]
pub struct Scorecard {
    /// Active energy parameter set.
    pub params: Params,
    /// Path or label of the parameter set.
    pub params_file: String,
    /// Whether kernel-level `--cmos-rv32` measurement was enabled.
    pub measured_rv32: bool,
    /// Whether `--opt` was run (`crate::scorecard_opt`).
    pub opt: bool,
    /// All 12 beachhead workload reports.
    pub workloads: Vec<WorkloadReport>,
}

/// Exclusively created temporary directory removed automatically on drop.
pub(crate) struct TempDir(std::path::PathBuf);

impl TempDir {
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Atomically create the first non-existent directory returned by `next_path`.
///
/// Retries only on [`std::io::ErrorKind::AlreadyExists`] so a pre-existing
/// directory, file, or symlink is never accepted, written into, or removed.
fn create_exclusive_dir_with(
    mut next_path: impl FnMut(usize) -> std::path::PathBuf,
) -> Result<TempDir, String> {
    for attempt in 0..1024 {
        let dir = next_path(attempt);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(TempDir(dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err("exhausted exclusive temporary directory attempts".to_string())
}

/// Per-call random salt combining OS entropy (`RandomState`) and timestamp.
fn random_salt() -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    RandomState::new().hash_one(nanos)
}

/// Create a fresh, exclusively owned temporary directory under `std::env::temp_dir()`.
pub(crate) fn create_exclusive_temp_dir(prefix: &str) -> Result<TempDir, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let salt = random_salt();
    create_exclusive_dir_with(|_| {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        base.join(format!("{prefix}-{pid}-{salt:016x}-{n}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_temp_dir_skips_existing_paths_and_preserves_files() {
        let sandbox = create_exclusive_temp_dir("recant-scorecard-unit").expect("sandbox dir");
        let existing_dir = sandbox.path().join("slot-0");
        std::fs::create_dir(&existing_dir).expect("pre-existing dir");
        let sentinel = existing_dir.join("keep.txt");
        std::fs::write(&sentinel, "do not delete").expect("sentinel file");

        let occupied = sandbox.path().join("slot-1");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&existing_dir, &occupied).expect("pre-existing symlink");
        #[cfg(not(unix))]
        std::fs::write(&occupied, "occupied").expect("pre-existing file");

        let created = create_exclusive_dir_with(|i| sandbox.path().join(format!("slot-{i}")))
            .expect("creates slot-2");
        assert_eq!(created.path(), sandbox.path().join("slot-2"));
        assert!(created.path().is_dir());
        assert_eq!(
            std::fs::read_to_string(&sentinel).expect("sentinel preserved"),
            "do not delete"
        );

        let created_path = created.path().to_path_buf();
        drop(created);
        assert!(!created_path.exists());
        assert_eq!(
            std::fs::read_to_string(&sentinel).expect("sentinel still preserved after drop"),
            "do not delete"
        );

        let mut attempts = 0usize;
        let err = create_exclusive_dir_with(|i| {
            attempts += 1;
            sandbox
                .path()
                .join("missing-parent")
                .join(format!("slot-{i}"))
        })
        .err()
        .expect("missing parent must fail");
        assert_eq!(attempts, 1, "must not retry non-AlreadyExists error: {err}");
    }
}
