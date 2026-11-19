//! Reproducible Beachhead Crypto & DSP profitability scorecard (#52).
//!
//! Covers the 12 beachhead workloads (`aes128`, `chacha20`, `sha256`,
//! `poly1305`, `crc32`, `fir`, `iir`, `fft`, `xcorr`, `wavelet`,
//! `ekf_q16`, `pid`), pairing each with:
//!
//! 1. Its measured/sampled CMOS baseline from Baseline A
//!    (`crates/recant-energy/data/baseline_a.tsv` and
//!    `baseline_a_crc32_table.tsv`, gated PicoRV32, ASAP7 TT 500 MHz).
//! 2. Its live LLVM-IR lift status on RV32IM (`recant-lift`) — either
//!    lifted directly or refused with the lifter's exact reason.
//! 3. For every lifted beachhead kernel, exact R-MIR and PISA-T dynamic
//!    class counts and erasure-site counts.
//! 4. Kernel-level profitability (`tier`, `E_sys/E_CMOS`, `M`, closed-form
//!    `eta*`) ONLY when backed by a real measured PicoRV32 RV32IM count
//!    (`--cmos-rv32`, via `recant_baseline::kernel::count`, `Reference::Measured`).
//!    When no measured kernel CMOS count is available, profitability fields
//!    remain `None` (never fabricated from R-MIR forward counts).

use crate::analyze::{self, Tier};
use crate::args::{Engine, RunOpts};
use crate::profile::{CLASSES, Class, Level};
use recant_baseline::kernel::{self, Call};
use recant_baseline::tools::Tools;
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::{
    BASELINE_A_CRC32_TABLE_TSV, BASELINE_A_TSV, Estimate, EtaBreakeven, Params, Reference,
    estimate, eta_breakeven_of, measured::Table,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// High R-MIR fuel so multi-round lifted kernels run to completion.
const SCORECARD_FUEL: u32 = 100_000;
/// High R-MIR loop budget so 20-round ChaCha20 runs to completion.
const SCORECARD_BUDGET: u32 = 1_000;

/// Options controlling how [`build`] collects scorecard data.
#[derive(Clone, Debug, Default)]
pub struct ScorecardOpts {
    /// Measure real PicoRV32 RV32IM retired instruction counts for lifted
    /// kernels via `recant_baseline::kernel::count` (requires Icarus Verilog
    /// under `RECANT_TOOLS` / `config/tools-dir`).
    pub measure_rv32: bool,
}

/// How to look up a workload's top-level entry in the LLVM IR.
#[derive(Clone, Copy)]
enum EntryTarget {
    /// A plain Rust module path (e.g. `recant_workloads::sha256::compress`).
    Path(&'static str),
    /// An inherent method on a type (found in IR without hardcoding the
    /// crate disambiguator): `(display_name, mod_seg, type_seg, method_seg)`.
    Method(&'static str, &'static str, &'static str, &'static str),
}

/// Static specification of one lifted beachhead kernel.
#[derive(Clone, Copy)]
struct KernelSpec {
    /// Full Rust path in `recant_workloads` RV32IM IR.
    func: &'static str,
    /// Relative path to the standalone workload module file (for `--cmos-rv32`).
    source_file: &'static str,
    /// Function name inside `source_file`.
    fn_name: &'static str,
    /// Optional Baseline A whole-workload row for an upper-bound `N_CMOS`
    /// sanity check (valid when the kernel is a strict subset of that workload).
    whole_baseline_row: Option<&'static str>,
}

/// Static specification of one beachhead workload.
struct WorkloadSpec {
    name: &'static str,
    domain: &'static str,
    baseline_rows: &'static [(&'static str, bool)],
    entry: EntryTarget,
    kernels: &'static [KernelSpec],
}

/// The 12 beachhead workloads: 5 crypto, 7 DSP & control.
///
/// Each `baseline_rows` item is `(row_name, from_crc32_table_tsv)`.
const BEACHHEAD: [WorkloadSpec; 12] = [
    WorkloadSpec {
        name: "aes128",
        domain: "Crypto",
        baseline_rows: &[("aes128", false)],
        entry: EntryTarget::Path("recant_workloads::aes128::encrypt_block"),
        kernels: &[
            KernelSpec {
                func: "recant_workloads::aes128::sub_bytes_table",
                source_file: "crates/recant-workloads/src/aes128.rs",
                fn_name: "sub_bytes_table",
                whole_baseline_row: None,
            },
            KernelSpec {
                func: "recant_workloads::aes128::sbox",
                source_file: "crates/recant-workloads/src/aes128.rs",
                fn_name: "sbox",
                whole_baseline_row: None,
            },
            KernelSpec {
                func: "recant_workloads::aes128::gmul",
                source_file: "crates/recant-workloads/src/aes128.rs",
                fn_name: "gmul",
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "chacha20",
        domain: "Crypto",
        baseline_rows: &[("chacha20", false)],
        entry: EntryTarget::Path("recant_workloads::chacha20::encrypt"),
        kernels: &[
            KernelSpec {
                func: "recant_workloads::chacha20::rounds",
                source_file: "crates/recant-workloads/src/chacha20.rs",
                fn_name: "rounds",
                whole_baseline_row: Some("chacha20"),
            },
            KernelSpec {
                func: "recant_workloads::chacha20::quarter_round",
                source_file: "crates/recant-workloads/src/chacha20.rs",
                fn_name: "quarter_round",
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "sha256",
        domain: "Crypto",
        baseline_rows: &[("sha256", false)],
        entry: EntryTarget::Path("recant_workloads::sha256::compress"),
        kernels: &[],
    },
    WorkloadSpec {
        name: "poly1305",
        domain: "Crypto",
        baseline_rows: &[("poly1305", false)],
        entry: EntryTarget::Path("recant_workloads::poly1305::mac"),
        kernels: &[],
    },
    WorkloadSpec {
        name: "crc32",
        domain: "Crypto",
        baseline_rows: &[("crc32", false), ("crc32_table", true)],
        entry: EntryTarget::Path("recant_workloads::crc32::checksum"),
        kernels: &[
            KernelSpec {
                func: "recant_workloads::crc32::update_block",
                source_file: "crates/recant-workloads/src/crc32.rs",
                fn_name: "update_block",
                whole_baseline_row: None,
            },
            KernelSpec {
                func: "recant_workloads::crc32::update_byte_table",
                source_file: "crates/recant-workloads/src/crc32.rs",
                fn_name: "update_byte_table",
                whole_baseline_row: None,
            },
            KernelSpec {
                func: "recant_workloads::crc32::update_byte",
                source_file: "crates/recant-workloads/src/crc32.rs",
                fn_name: "update_byte",
                whole_baseline_row: None,
            },
            KernelSpec {
                func: "recant_workloads::crc32::step",
                source_file: "crates/recant-workloads/src/crc32.rs",
                fn_name: "step",
                whole_baseline_row: None,
            },
        ],
    },
    WorkloadSpec {
        name: "fir",
        domain: "DSP",
        baseline_rows: &[("fir", false)],
        entry: EntryTarget::Path("recant_workloads::fir::filter"),
        kernels: &[KernelSpec {
            func: "recant_workloads::fir::round_sat_q15",
            source_file: "crates/recant-workloads/src/fir.rs",
            fn_name: "round_sat_q15",
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "iir",
        domain: "DSP",
        baseline_rows: &[("iir", false)],
        entry: EntryTarget::Path("recant_workloads::iir::filter_q14"),
        kernels: &[KernelSpec {
            func: "recant_workloads::iir::round_sat_q14",
            source_file: "crates/recant-workloads/src/iir.rs",
            fn_name: "round_sat_q14",
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "fft",
        domain: "DSP",
        baseline_rows: &[("fft", false)],
        entry: EntryTarget::Path("recant_workloads::fft::fft_q15"),
        kernels: &[],
    },
    WorkloadSpec {
        name: "xcorr",
        domain: "DSP",
        baseline_rows: &[("xcorr", false)],
        entry: EntryTarget::Path("recant_workloads::xcorr::direct"),
        kernels: &[],
    },
    WorkloadSpec {
        name: "wavelet",
        domain: "DSP",
        baseline_rows: &[("wavelet_d4", false), ("wavelet_haar", false)],
        entry: EntryTarget::Path("recant_workloads::wavelet::d4_forward_int"),
        kernels: &[],
    },
    WorkloadSpec {
        name: "ekf_q16",
        domain: "DSP",
        baseline_rows: &[("ekf_q16", false)],
        entry: EntryTarget::Method(
            "recant_workloads::ekf_q16::EkfQ16::predict",
            "7ekf_q16",
            "6EkfQ16",
            "7predict",
        ),
        kernels: &[KernelSpec {
            func: "recant_workloads::q16::wrap_angle",
            source_file: "crates/recant-workloads/src/q16.rs",
            fn_name: "wrap_angle",
            whole_baseline_row: None,
        }],
    },
    WorkloadSpec {
        name: "pid",
        domain: "Control",
        baseline_rows: &[("pid", false)],
        entry: EntryTarget::Method(
            "recant_workloads::pid::PidQ15::step",
            "3pid",
            "6PidQ15",
            "4step",
        ),
        kernels: &[],
    },
];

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
    pub counts: [u64; 6],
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
    /// All 12 beachhead workload reports.
    pub workloads: Vec<WorkloadReport>,
}

/// Temporary directory owning a freshly emitted `recant_workloads` RV32IM IR file.
struct TempIr {
    dir: Option<PathBuf>,
    path: PathBuf,
}

impl Drop for TempIr {
    fn drop(&mut self) {
        if let Some(d) = &self.dir {
            std::fs::remove_dir_all(d).ok();
        }
    }
}

/// Emit `recant-workloads` RV32IM LLVM IR to `ir_path` using `target_dir`
/// (shared between [`build`] and tests so IR generation has one source of truth).
pub fn emit_workloads_ir(root: &Path, ir_path: &Path, target_dir: &Path) -> Result<(), String> {
    if let Some(parent) = ir_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let emit_arg = format!("--emit=llvm-ir={}", ir_path.display());
    let output = Command::new("cargo")
        .current_dir(root)
        .args([
            "rustc",
            "--locked",
            "--quiet",
            "-p",
            "recant-workloads",
            "--lib",
            "--no-default-features",
            "--target",
            recant_lift::llvm::RUSTC_TARGET,
            "--target-dir",
        ])
        .arg(target_dir)
        .arg("--")
        .arg(&emit_arg)
        .args(
            recant_lift::llvm::RUSTC_FLAGS
                .iter()
                .copied()
                .filter(|f| *f != "--edition" && *f != "2024"),
        )
        .args(["-C", "debuginfo=0"])
        .output()
        .map_err(|e| format!("cargo rustc: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "cargo rustc --emit=llvm-ir failed for recant-workloads: {}",
            stderr.trim()
        ));
    }
    Ok(())
}

/// Emit `recant-workloads` RV32IM LLVM IR into an isolated temp directory.
fn temp_workloads_ir(root: &Path) -> Result<TempIr, String> {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("recant-scorecard-{}-{n}", std::process::id()));
    let target_dir = dir.join("target");
    let ir_path = dir.join("recant_workloads.ll");
    if let Err(e) = emit_workloads_ir(root, &ir_path, &target_dir) {
        std::fs::remove_dir_all(&dir).ok();
        return Err(e);
    }
    Ok(TempIr {
        dir: Some(dir),
        path: ir_path,
    })
}

/// Parse one Baseline A row from `table`.
fn read_baseline(table: &Table, name: &str) -> Result<BaselineRow, String> {
    let row = table.one(&[("workload", name)])?;
    Ok(BaselineRow {
        label: name.to_string(),
        figure: row.cell("figure")?.to_string(),
        cycles: row.num("cycles")? as u64,
        retired: row.num("retired")? as u64,
        energy_nj: row.num("energy_nj")?,
        pj_per_instr: row.num("pj_per_instr")?,
        alpha_cmos: row.num("alpha_cmos")?,
    })
}

/// Find a mangled v0 method symbol in `ir` matching module, type, and method segments.
fn find_method_symbol(ir: &str, mod_seg: &str, type_seg: &str, method_seg: &str) -> Option<String> {
    for line in ir.lines() {
        if !line.starts_with("define ") {
            continue;
        }
        let Some(at) = line.find("@_R") else {
            continue;
        };
        let rest = &line[at + 1..];
        let Some(end) = rest.find('(') else {
            continue;
        };
        let sym = &rest[..end];
        if sym.contains("16recant_workloads")
            && sym.contains(mod_seg)
            && sym.contains(type_seg)
            && sym.ends_with(method_seg)
        {
            return Some(sym.to_string());
        }
    }
    None
}

/// Extract a concise, single-line summary of a lifter refusal message.
pub fn concise_reason(err: &str) -> String {
    let line = err.lines().next().unwrap_or(err).trim();
    let Some(i) = line.find("unsupported ") else {
        return line.chars().take(90).collect();
    };
    let tail = &line[i + "unsupported ".len()..];
    if tail.starts_with("a slice parameter") {
        let short = tail
            .split(": the data memory")
            .next()
            .unwrap_or(tail)
            .trim();
        return short.chars().take(90).collect();
    }
    let before = tail.split(": the lifter").next().unwrap_or(tail).trim();
    if let Some(idx) = before.rfind("` (") {
        let hint = before[idx + 3..].trim_end_matches(')').trim();
        if !hint.is_empty() {
            return hint.chars().take(90).collect();
        }
    }
    before.chars().take(90).collect()
}

/// Concise single-line reason when `recant_baseline::kernel::count` refuses a kernel.
fn concise_cmos_reason(err: &str) -> String {
    let first = err.lines().next().unwrap_or(err).trim();
    if err.contains("mismatched types") {
        return "parameter/return type outside PicoRV32 kernel harness scalar set (e.g. i64)"
            .to_string();
    }
    if let Some(idx) = first.find(" calls ") {
        return format!("helper call{}", &first[idx..])
            .chars()
            .take(90)
            .collect();
    }
    first.chars().take(90).collect()
}

/// Measure a lifted kernel's retired RV32IM instructions on PicoRV32 RTL.
fn measure_kernel_rv32(
    root: &Path,
    tools: &Tools,
    spec: &KernelSpec,
    lifted: &recant_lift::Lifted,
) -> CmosStatus {
    // Pointer/array parameters (`init.is_none()`) are outside `kernel_harness`'s scalar ABI.
    if lifted
        .memory
        .as_ref()
        .is_some_and(|w| w.memory.arrays.iter().any(|a| a.init.is_none()))
    {
        return CmosStatus::Unavailable(
            "array-pointer parameter outside PicoRV32 kernel harness scalar ABI".to_string(),
        );
    }
    let src_abs = match root.join(spec.source_file).canonicalize() {
        Ok(p) => p,
        Err(e) => return CmosStatus::Unavailable(format!("{}: {e}", spec.source_file)),
    };
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let n = RUNS.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("recant-scorecard-rv32-{}-{n}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return CmosStatus::Unavailable(format!("{}: {e}", dir.display()));
    }
    let wrapper = dir.join("root.rs");
    let wrapper_src = format!(
        "#![no_std]\nextern crate alloc;\n#[path = {:?}]\npub mod m;\n",
        src_abs.display()
    );
    if let Err(e) = std::fs::write(&wrapper, wrapper_src) {
        std::fs::remove_dir_all(&dir).ok();
        return CmosStatus::Unavailable(format!("{}: {e}", wrapper.display()));
    }
    let path = format!("k::m::{}", spec.fn_name);
    let args = vec![0u32; lifted.inputs.len()];
    let call = Call {
        root: &wrapper,
        path: &path,
        args: &args,
        results: lifted.out_widths.len(),
    };
    let work_dir = dir.join("work");
    let res = kernel::count(tools, &call, &work_dir);
    std::fs::remove_dir_all(&dir).ok();
    match res {
        Ok(c) => CmosStatus::Measured(c.retired),
        Err(why) => CmosStatus::Unavailable(concise_cmos_reason(&why)),
    }
}

/// Compute [`Profitability`] for `l` under `params` and a real measured `n_cmos`.
fn profitability_of(l: &Level, params: &Params, n_cmos: u64) -> Result<Profitability, String> {
    let pairs: Vec<(&str, u64)> = CLASSES.iter().map(|(c, n)| (*n, l.get(*c))).collect();
    let est = estimate(
        params,
        &pairs,
        "forward",
        Some((n_cmos, Reference::Measured)),
    )?;
    let breakeven = eta_breakeven_of(params, &est)?;
    let tier = analyze::tier(&est);
    Ok(Profitability {
        estimate: est,
        tier,
        breakeven,
    })
}

/// Build a [`LevelReport`] from a profiled level and optional measured `n_cmos`.
fn level_report(
    l: &Level,
    params: &Params,
    measured_cmos: Option<u64>,
) -> Result<LevelReport, String> {
    let profitability = match measured_cmos {
        Some(n) => Some(profitability_of(l, params, n)?),
        None => None,
    };
    let mut counts = [0u64; 6];
    for (c, _) in CLASSES {
        counts[c as usize] = l.get(c);
    }
    Ok(LevelReport {
        steps: l.steps,
        counts,
        finished: l.finished(),
        profitability,
    })
}

/// Build the complete Beachhead Crypto & DSP Scorecard.
///
/// If `ir_override` is `Some`, uses that RV32IM LLVM IR file directly;
/// otherwise compiles `crates/recant-workloads` on the fly into a temp dir.
pub fn build(
    root: &Path,
    ir_override: Option<&Path>,
    params: &Params,
    params_file: &str,
    opts: &ScorecardOpts,
) -> Result<Scorecard, String> {
    let base_a = Table::parse(BASELINE_A_TSV, "workload")?;
    let base_crc = Table::parse(BASELINE_A_CRC32_TABLE_TSV, "workload")?;
    let temp = match ir_override {
        Some(p) => TempIr {
            dir: None,
            path: p.to_path_buf(),
        },
        None => temp_workloads_ir(root)?,
    };
    let ir_text =
        std::fs::read_to_string(&temp.path).map_err(|e| format!("{}: {e}", temp.path.display()))?;
    let gated =
        recant_lift::gate(&ir_text).map_err(|(line, msg)| format!("gate line {line}: {msg}"))?;
    let ir_str = temp
        .path
        .to_str()
        .ok_or("IR path is not valid UTF-8")?
        .to_string();
    let run_opts = RunOpts {
        store: None,
        backward: false,
        engine: Engine::Mir,
        fuel: SCORECARD_FUEL,
        budget: SCORECARD_BUDGET,
        steps: DEFAULT_STEPS,
    };
    let tools = opts.measure_rv32.then(Tools::from_env);

    let mut workloads = Vec::with_capacity(BEACHHEAD.len());
    for spec in &BEACHHEAD {
        let mut baselines = Vec::new();
        for &(row_name, from_crc) in spec.baseline_rows {
            let tbl = if from_crc { &base_crc } else { &base_a };
            baselines.push(read_baseline(tbl, row_name)?);
        }
        let (entry_display, entry_sym) = match spec.entry {
            EntryTarget::Path(p) => (p.to_string(), Some(p.to_string())),
            EntryTarget::Method(disp, m, t, f) => {
                (disp.to_string(), find_method_symbol(&ir_text, m, t, f))
            }
        };
        let entry = match entry_sym {
            Some(sym) => match recant_lift::lift_gated(&gated, &sym) {
                Ok(_) => EntryStatus {
                    name: entry_display,
                    lifted: true,
                    reason: None,
                },
                Err(e) => EntryStatus {
                    name: entry_display,
                    lifted: false,
                    reason: Some(concise_reason(&e.to_string())),
                },
            },
            None => EntryStatus {
                name: entry_display,
                lifted: false,
                reason: Some("symbol not emitted in no_std RV32IM IR".to_string()),
            },
        };

        let mut kernels = Vec::new();
        for kspec in spec.kernels {
            let lifted = recant_lift::lift_gated(&gated, kspec.func)
                .map_err(|e| format!("expected beachhead kernel `{}` to lift: {e}", kspec.func))?;
            let memory_backed = lifted.memory.is_some();
            let (an, _) = analyze::analyze(&ir_str, Some(kspec.func), false, &run_opts)
                .map_err(|_| format!("analyze failed on beachhead kernel `{}`", kspec.func))?;
            let rmir_lvl = &an.profile.rmir;
            let pisa_lvl = &an.profile.pisa;
            if !rmir_lvl.finished() || !pisa_lvl.finished() {
                return Err(format!(
                    "beachhead kernel `{}` did not finish cleanly",
                    kspec.func
                ));
            }
            let cmos = match &tools {
                Some(t) => measure_kernel_rv32(root, t, kspec, &lifted),
                None => CmosStatus::NotRequested,
            };
            let measured_n = match cmos {
                CmosStatus::Measured(n) => Some(n),
                CmosStatus::Unavailable(_) | CmosStatus::NotRequested => None,
            };
            let rmir = level_report(rmir_lvl, params, measured_n)?;
            let pisa = level_report(pisa_lvl, params, measured_n)?;
            let erasure_sites = analyze::erasure_sites(&an).len();
            let whole_baseline_check = match kspec.whole_baseline_row {
                Some(row_label) => {
                    let row = baselines
                        .iter()
                        .find(|b| b.label == row_label)
                        .ok_or_else(|| format!("missing baseline row `{row_label}`"))?;
                    let pisa_prof = profitability_of(pisa_lvl, params, row.retired)?;
                    Some(WholeBaselineCheck {
                        baseline_label: row.label.clone(),
                        n_cmos_whole: row.retired,
                        pisa: pisa_prof,
                    })
                }
                None => None,
            };
            kernels.push(KernelReport {
                workload: spec.name.to_string(),
                func: kspec.func.to_string(),
                memory_backed,
                cmos,
                erasure_sites,
                rmir,
                pisa,
                whole_baseline_check,
            });
        }

        workloads.push(WorkloadReport {
            name: spec.name.to_string(),
            domain: spec.domain.to_string(),
            baselines,
            entry,
            kernels,
        });
    }

    Ok(Scorecard {
        params: params.clone(),
        params_file: params_file.to_string(),
        measured_rv32: opts.measure_rv32,
        workloads,
    })
}
