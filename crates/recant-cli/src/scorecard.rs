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
//!    lifted directly or refused with the lifter's exact reason. A slice
//!    entry (`crc32::checksum`, #704) is lifted at a stated capacity (the
//!    longest Baseline A input) and profiled whole on every Baseline A
//!    input (`crate::scorecard_entry`).
//! 3. For every lifted beachhead kernel, exact R-MIR and PISA-T dynamic
//!    class counts and erasure-site counts.
//! 4. Kernel-level profitability (`tier`, `E_sys/E_CMOS`, `M`, closed-form
//!    `eta*`) ONLY when backed by a real measured PicoRV32 RV32IM count
//!    (`--cmos-rv32`, via `recant_baseline::kernel::count`, `Reference::Measured`).
//!    When no measured kernel CMOS count is available, profitability fields
//!    remain `None` (never fabricated from R-MIR forward counts).
//! 5. With `--opt` only, each kernel's optimized figures, kept ONLY when Z3
//!    proves the optimized program (`crate::scorecard_opt`, #714).

use crate::analyze;
use crate::args::{Engine, RunOpts};
use crate::profile::{CLASSES, Level};
use crate::scorecard_entry::build_entry;
use crate::scorecard_opt::kernel_opt;
use crate::scorecard_spec::{BEACHHEAD, KernelSpec, WorkloadSpec, concise_cmos_reason};
use crate::scorecard_types::{
    BaselineRow, CmosStatus, KernelReport, LevelReport, Profitability, Scorecard, ScorecardOpts,
    TempDir, WholeBaselineCheck, WorkloadReport, create_exclusive_temp_dir,
};
use recant_baseline::kernel::{self, Call};
use recant_baseline::tools::Tools;
use recant_energy::{
    BASELINE_A_CRC32_TABLE_TSV, BASELINE_A_TSV, Params, Reference, estimate, eta_breakeven_of,
    measured::Table,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// High R-MIR fuel so multi-round lifted kernels run to completion.
const SCORECARD_FUEL: u32 = 100_000;
/// High R-MIR loop budget so 20-round ChaCha20 runs to completion.
const SCORECARD_BUDGET: u32 = 1_000;
/// PISA-T step limit (the emulator's default is 1,000,000): whole
/// `aes128::encrypt_block` (#1025) runs 11,915,575 steps on FIPS-197
/// Appendix C.1, its 200 S-boxes computed, not looked up.
const SCORECARD_STEPS: u64 = 16_000_000;

/// Temporary directory owning freshly emitted `recant_workloads` RV32IM IR
/// (and, when `--cmos-rv32` is enabled, its co-built [`kernel::BuiltRlib`]).
struct TempIr {
    _dir: Option<TempDir>,
    path: PathBuf,
    built_rlib: Option<kernel::BuiltRlib>,
}

/// Emit `recant-workloads` RV32IM LLVM IR to `ir_path` using `target_dir`
/// (shared between [`build`] and tests so IR generation has one source of truth).
pub fn emit_workloads_ir(root: &Path, ir_path: &Path, target_dir: &Path) -> Result<(), String> {
    if let Some(parent) = ir_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let emit_ir = format!("--emit=llvm-ir={}", ir_path.display());
    recant_meter::charge(recant_meter::Unit::Child, 1);
    // Keep incremental CGU emission on so `pub const fn` beachhead kernels
    // (e.g. `aes128::gmul`) retain standalone LLVM definitions even when CI
    // sets `CARGO_INCREMENTAL=0` (#925).
    let output = Command::new("cargo")
        .current_dir(root)
        .env("CARGO_INCREMENTAL", "1")
        .env("RUSTC_WRAPPER", "")
        .env("RUSTC_WORKSPACE_WRAPPER", "")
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
        .arg(&emit_ir)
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

/// Emit `recant-workloads` RV32IM LLVM IR (and co-built [`kernel::BuiltRlib`]
/// when `emit_rlib` is true) into an exclusively created temp directory.
fn temp_workloads_ir(root: &Path, emit_rlib: bool) -> Result<TempIr, String> {
    let dir = create_exclusive_temp_dir("recant-scorecard")?;
    let target_dir = dir.path().join("target");
    let ir_path = dir.path().join("recant_workloads.ll");
    if emit_rlib {
        let rlib_path = dir.path().join("librecant_workloads.rlib");
        let built = kernel::BuiltRlib::compile_package(
            root,
            "recant-workloads",
            &ir_path,
            &rlib_path,
            &target_dir,
        )?;
        Ok(TempIr {
            _dir: Some(dir),
            path: ir_path,
            built_rlib: Some(built),
        })
    } else {
        emit_workloads_ir(root, &ir_path, &target_dir)?;
        Ok(TempIr {
            _dir: Some(dir),
            path: ir_path,
            built_rlib: None,
        })
    }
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

/// Measure a lifted kernel's retired RV32IM instructions on PicoRV32 RTL using
/// the co-built `recant_workloads` [`kernel::BuiltRlib`] and rlib-bound
/// parameter shapes derived from its IR.
fn measure_kernel_rv32(
    tools: &Tools,
    built: &kernel::BuiltRlib,
    spec: &KernelSpec,
    sym: &str,
    lifted: &recant_lift::Lifted,
) -> CmosStatus {
    let Some(params) = built.params_for(sym) else {
        return CmosStatus::Unavailable(format!("could not read IR signature for `{sym}`"));
    };
    let dir = match create_exclusive_temp_dir("recant-scorecard-rv32") {
        Ok(d) => d,
        Err(e) => return CmosStatus::Unavailable(e),
    };
    let mem_inputs = lifted.memory.as_ref().map_or(0, |w| w.inputs.len());
    let scalar_args = lifted.inputs.len().saturating_sub(mem_inputs);
    let ret_words = crate::profile_lifted::lifted_return_words(lifted);
    let args = vec![0u32; scalar_args];
    let call = Call {
        root: Path::new(""),
        path: spec.target.display(),
        args: &args,
        results: ret_words,
        params: Some(&params),
        extern_rlib: Some(built.rlib_path()),
    };
    let work_dir = dir.path().join("work");
    match kernel::count(tools, &call, &work_dir) {
        Ok(c) => CmosStatus::Measured(c.retired),
        Err(why) => CmosStatus::Unavailable(concise_cmos_reason(&why)),
    }
}

/// Compute [`Profitability`] for `l` under `params` and a real measured `n_cmos`.
pub(crate) fn profitability_of(
    l: &Level,
    params: &Params,
    n_cmos: u64,
) -> Result<Profitability, String> {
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
pub(crate) fn level_report(
    l: &Level,
    params: &Params,
    measured_cmos: Option<u64>,
) -> Result<LevelReport, String> {
    let profitability = match measured_cmos {
        Some(n) => Some(profitability_of(l, params, n)?),
        None => None,
    };
    let mut counts = [0u64; crate::profile::CLASS_COUNT];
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

/// Shared read-only context passed to parallel per-workload evaluation threads.
pub(crate) struct BuildCtx<'a> {
    base_a: &'a Table,
    base_crc: &'a Table,
    pub(crate) ir_str: &'a str,
    pub(crate) ir_text: &'a str,
    pub(crate) gated: &'a recant_lift::Gated<'a>,
    pub(crate) run_opts: &'a RunOpts,
    pub(crate) params: &'a Params,
    tools: Option<&'a Tools>,
    built_rlib: Option<&'a kernel::BuiltRlib>,
    opt: bool,
}

fn build_kernel(
    spec: &WorkloadSpec,
    kspec: &KernelSpec,
    ctx: &BuildCtx<'_>,
    baselines: &[BaselineRow],
) -> Result<KernelReport, String> {
    let kdisplay = kspec.target.display();
    let ksym = kspec
        .target
        .resolve(ctx.ir_text)
        .ok_or_else(|| format!("expected beachhead kernel `{kdisplay}` in no_std RV32IM IR"))?;
    let lifted = recant_lift::lift_gated(ctx.gated, &ksym)
        .map_err(|e| format!("expected beachhead kernel `{kdisplay}` to lift: {e}"))?;
    let memory_backed = lifted.memory.is_some();
    let cmos = match (ctx.tools, ctx.built_rlib) {
        (Some(t), Some(built)) => measure_kernel_rv32(t, built, kspec, &ksym, &lifted),
        _ => CmosStatus::NotRequested,
    };
    let measured_n = match cmos {
        CmosStatus::Measured(n) => Some(n),
        CmosStatus::Unavailable(_) | CmosStatus::NotRequested => None,
    };
    let (an_res, opt_res) = if ctx.opt {
        std::thread::scope(|s| {
            let opt_h = s.spawn(recant_meter::carry(|| {
                kernel_opt(ctx, &ksym, kdisplay, &lifted, measured_n)
            }));
            let an_res = crate::analyze_lifted::analyze_lifted(
                ctx.ir_str,
                ctx.ir_text,
                &ksym,
                &lifted,
                false,
                ctx.run_opts,
            );
            (an_res, Some(opt_h.join().expect("kernel opt thread")))
        })
    } else {
        (
            crate::analyze_lifted::analyze_lifted(
                ctx.ir_str,
                ctx.ir_text,
                &ksym,
                &lifted,
                false,
                ctx.run_opts,
            ),
            None,
        )
    };
    let (an, _) = an_res.map_err(|_| format!("analyze failed on beachhead kernel `{kdisplay}`"))?;
    let rmir_lvl = &an.profile.rmir;
    let pisa_lvl = &an.profile.pisa;
    if !rmir_lvl.finished() || !pisa_lvl.finished() {
        return Err(format!(
            "beachhead kernel `{kdisplay}` did not finish cleanly"
        ));
    }
    let rmir = level_report(rmir_lvl, ctx.params, measured_n)?;
    let pisa = level_report(pisa_lvl, ctx.params, measured_n)?;
    let erasure_sites = analyze::erasure_sites(&an).len();
    let whole_baseline_check = match kspec.whole_baseline_row {
        Some(row_label) => {
            let row = baselines
                .iter()
                .find(|b| b.label == row_label)
                .ok_or_else(|| format!("missing baseline row `{row_label}`"))?;
            let pisa_prof = profitability_of(pisa_lvl, ctx.params, row.retired)?;
            Some(WholeBaselineCheck {
                baseline_label: row.label.clone(),
                n_cmos_whole: row.retired,
                pisa: pisa_prof,
            })
        }
        None => None,
    };
    let opt = match opt_res {
        Some(r) => Some(r?),
        None => None,
    };
    Ok(KernelReport {
        workload: spec.name.to_string(),
        func: kdisplay.to_string(),
        memory_backed,
        cmos,
        erasure_sites,
        rmir,
        pisa,
        whole_baseline_check,
        opt,
    })
}

fn build_workload(spec: &WorkloadSpec, ctx: &BuildCtx<'_>) -> Result<WorkloadReport, String> {
    let mut baselines = Vec::new();
    for &(row_name, from_crc) in spec.baseline_rows {
        let tbl = if from_crc { ctx.base_crc } else { ctx.base_a };
        baselines.push(read_baseline(tbl, row_name)?);
    }
    enum Item<'a> {
        Entry,
        Kernel(&'a KernelSpec),
    }
    enum Done {
        Entry(Box<Result<crate::scorecard_types::EntryStatus, String>>),
        Kernel(Box<Result<KernelReport, String>>),
    }
    let mut work = Vec::with_capacity(1 + spec.kernels.len());
    work.push(Item::Entry);
    work.extend(spec.kernels.iter().map(Item::Kernel));
    let mut done = recant_meter::par::each(&work, |item| match item {
        Item::Entry => Done::Entry(Box::new(build_entry(spec, ctx, &baselines))),
        Item::Kernel(kspec) => Done::Kernel(Box::new(build_kernel(spec, kspec, ctx, &baselines))),
    })
    .into_iter();
    let Some(Done::Entry(entry_res)) = done.next() else {
        unreachable!("first item is Entry");
    };
    let entry = (*entry_res)?;
    let mut kernels = Vec::with_capacity(spec.kernels.len());
    for item in done {
        let Done::Kernel(kr) = item else {
            unreachable!("remaining items are Kernels");
        };
        kernels.push((*kr)?);
    }

    Ok(WorkloadReport {
        name: spec.name.to_string(),
        domain: spec.domain.to_string(),
        baselines,
        entry,
        kernels,
    })
}

/// Build the complete Beachhead Crypto & DSP Scorecard.
///
/// If `ir_override` is `Some`, uses that RV32IM LLVM IR file directly;
/// otherwise compiles `crates/recant-workloads` on the fly into an exclusively
/// created temp dir. Refuses `ir_override.is_some() && opts.measure_rv32` so
/// `--cmos-rv32` measurements always match the exact checkout whose IR is profiled.
pub fn build(
    root: &Path,
    ir_override: Option<&Path>,
    params: &Params,
    params_file: &str,
    opts: &ScorecardOpts,
) -> Result<Scorecard, String> {
    if ir_override.is_some() && opts.measure_rv32 {
        return Err(
            "--cmos-rv32 measures the current checkout's recant-workloads Rust source and cannot be combined with --ir FILE"
                .to_string(),
        );
    }
    let base_a = Table::parse(BASELINE_A_TSV, "workload")?;
    let base_crc = Table::parse(BASELINE_A_CRC32_TABLE_TSV, "workload")?;
    let temp = match ir_override {
        Some(p) => TempIr {
            _dir: None,
            path: p.to_path_buf(),
            built_rlib: None,
        },
        None => temp_workloads_ir(root, opts.measure_rv32)?,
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
        steps: SCORECARD_STEPS,
    };
    let tools = opts.measure_rv32.then(Tools::from_env);
    let ctx = BuildCtx {
        base_a: &base_a,
        base_crc: &base_crc,
        ir_str: &ir_str,
        ir_text: &ir_text,
        gated: &gated,
        run_opts: &run_opts,
        params,
        tools: tools.as_ref(),
        built_rlib: temp.built_rlib.as_ref(),
        opt: opts.opt,
    };

    // Evaluate the 12 independent workloads concurrently, preserving catalog order.
    let results: Vec<Result<WorkloadReport, String>> =
        recant_meter::par::each(&BEACHHEAD, |spec| build_workload(spec, &ctx));
    let mut workloads = Vec::with_capacity(BEACHHEAD.len());
    for r in results {
        workloads.push(r?);
    }

    Ok(Scorecard {
        params: params.clone(),
        params_file: params_file.to_string(),
        measured_rv32: opts.measure_rv32,
        opt: opts.opt,
        workloads,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concise_cmos_reason_avoids_doubled_call_word() {
        assert_eq!(
            concise_cmos_reason("`k::m::foo` calls `k::m::bar` (at 0x100)"),
            "helper calls `k::m::bar` (at 0x100)"
        );
        assert!(concise_cmos_reason("error[E0308]: mismatched types").contains("scalar set"));
    }
}
