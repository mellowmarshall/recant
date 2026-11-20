//! `--cmos-rv32 CRATE.rs` (#266): N_CMOS of a lifted function measured
//! on Baseline A's RV32IM core, in place of a given `--cmos-ops`. The
//! method, its source and its limits are stated once, in
//! crates/recant-baseline/src/kernel.rs. The function is the `--lift`
//! function, built from `CRATE.rs` (the crate root its IR was made
//! from), on the `--store` arguments cut to the parameters' widths, as
//! the lifted run takes them. A function the count refuses is reported
//! with the reason, and the command gives no figure.
//!
//! **The IR must be of `CRATE.rs`**, else the count is of other code: the
//! `.ll`'s `source_filename` names its crate (`kernels.<hash>-cgu.0`),
//! which must be the `--lift` path's crate; and IR with debug info names
//! its crate root (its compile unit, `recant_lift::position::Debug::crate_root`),
//! which must be `CRATE.rs` (both made canonical). A mismatch is a usage
//! error, with no count. Without debug info only the crate's name is
//! checked.
//!
//! **The IR must be of the count's target** (#543): its `target
//! datalayout` must be the layout of the lifter's default target
//! (`recant_lift::llvm::RUSTC_TARGET`, RV32IM), the target the harness
//! builds for (recant-baseline's `workload::TARGET`), else the lifted
//! program and the count come from IR of two targets. Another layout is a
//! usage error, with no count.

use crate::args::{EnergyOpts, RunOpts};
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_baseline::kernel::{self, Call, Count};
use recant_baseline::tools::Tools;
use std::path::{Path, PathBuf};

/// Where the text forms say N_CMOS comes from when it was measured.
pub const MEASURED: &str = "measured: the instructions the function retires on RV32IM (PicoRV32, Baseline A), crates/recant-baseline/src/kernel.rs";

/// `e` with `--cmos-rv32` measured into `cmos_ops` (unchanged without
/// it).
pub fn resolve(
    file: &str,
    lift: Option<&str>,
    o: &RunOpts,
    mut e: EnergyOpts,
) -> Result<EnergyOpts, Exit> {
    let (Some(root), Some(func)) = (e.cmos_rv32.clone(), lift) else {
        return Ok(e);
    };
    let c = measure(file, func, Path::new(&root), o)?;
    e.cmos_ops = Some(c.retired);
    Ok(e)
}

/// `root` made canonical, when the IR `src` (of `file`) is of it (module
/// doc).
fn same_crate(file: &str, src: &str, func: &str, root: &Path) -> Result<PathBuf, Exit> {
    let bad = |why: String| {
        fail(
            Exit::Usage,
            format!("--cmos-rv32: {why} {}", crate::args::HINT),
        )
    };
    let canon = |p: &Path| {
        p.canonicalize()
            .map_err(|e| bad(format!("{}: {e}", p.display())))
    };
    let root = canon(root)?;
    let want = recant_lift::target::Target::of_rustc(recant_lift::llvm::RUSTC_TARGET)
        .expect("the default target is a target the lifter reads")
        .layout();
    let layout = src
        .lines()
        .find_map(|l| l.strip_prefix("target datalayout = \""))
        .and_then(|l| l.strip_suffix('"'));
    if layout != Some(want) {
        return Err(bad(format!(
            "{file} is not IR for {}, the target the count is measured on: its data layout is {layout:?}, not {want:?}",
            recant_lift::llvm::RUSTC_TARGET
        )));
    }
    let named = src
        .lines()
        .find_map(|l| l.strip_prefix("source_filename = \""))
        .and_then(|n| n.split('.').next());
    let krate = func.split("::").next().unwrap_or(func);
    if named != Some(krate) {
        return Err(bad(format!(
            "{file} is of the crate {named:?}, not `{krate}` (the --lift path's)"
        )));
    }
    if let Some(r) = recant_lift::position::Debug::of(src).crate_root()
        && canon(&r)? != root
    {
        return Err(bad(format!(
            "{file} was compiled from {}, not {}",
            r.display(),
            root.display()
        )));
    }
    Ok(root)
}

/// The count of `func` of the IR `file`, from the crate root `root`.
fn measure(file: &str, func: &str, root: &Path, o: &RunOpts) -> Result<Count, Exit> {
    let src = stages::read(file)?;
    let root = same_crate(file, &src, func, root)?;
    let root = root.as_path();
    let l = recant_lift::lift(&src, func)
        .map_err(|e| fail(Exit::Compile, format!("{file}: {func}: {e}")))?;
    let args = o.store.clone().unwrap_or_else(|| vec![0; l.inputs.len()]);
    if args.len() != l.inputs.len() {
        let n = l.inputs.len();
        let msg = format!(
            "--store has {} words; {func} takes {n} arguments",
            args.len()
        );
        return Err(fail(Exit::Usage, format!("{msg} {}", crate::args::HINT)));
    }
    let args: Vec<u32> = args
        .iter()
        .zip(&l.inputs)
        .map(|(a, w)| a & recant_lift::ops::mask(*w))
        .collect();
    let mem_inputs = l.memory.as_ref().map_or(0, |w| w.memory.words.len());
    let mem_outputs = l
        .memory
        .as_ref()
        .map_or(0, |w| w.memory.words.iter().filter(|x| x.stored).count());
    let scalar_args = l.inputs.len().saturating_sub(mem_inputs);
    if args[scalar_args..].iter().any(|&w| w != 0) {
        return Err(fail(
            Exit::Compile,
            format!(
                "{func}: no CMOS count: non-zero memory inputs are not supported by --cmos-rv32"
            ),
        ));
    }
    let params = kernel::params_from_ir(&src, func);
    let call = Call {
        root,
        path: func,
        args: &args[..scalar_args],
        results: l.out_widths.len().saturating_sub(mem_outputs),
        params: params.as_deref(),
        extern_rlib: None,
    };
    let dir = std::env::temp_dir().join(format!("recant-cmos-rv32-{}", std::process::id()));
    let c = kernel::count(&Tools::from_env(), &call, &dir);
    std::fs::remove_dir_all(&dir).ok();
    c.map_err(|why| fail(Exit::Compile, format!("{func}: no CMOS count: {why}")))
}
