//! `--cmos-rv32 CRATE.rs` (#266): N_CMOS of a lifted function measured
//! on Baseline A's RV32IM core, in place of a given `--cmos-ops`. The
//! method, its source and its limits are stated once, in
//! crates/recant-baseline/src/kernel.rs. The function is the `--lift`
//! function, built from `CRATE.rs` (the crate root its IR was made
//! from), on the `--store` arguments cut to the parameters' widths, as
//! the lifted run takes them. A function the count refuses is reported
//! with the reason, and the command gives no figure.

use crate::args::{EnergyOpts, RunOpts};
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_baseline::kernel::{self, Call, Count};
use recant_baseline::tools::Tools;
use std::path::Path;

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

/// The count of `func` of the IR `file`, from the crate root `root`.
fn measure(file: &str, func: &str, root: &Path, o: &RunOpts) -> Result<Count, Exit> {
    let src = stages::read(file)?;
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
    let call = Call {
        root,
        path: func,
        args: &args,
        results: l.out_widths.len(),
    };
    let dir = std::env::temp_dir().join(format!("recant-cmos-rv32-{}", std::process::id()));
    let c = kernel::count(&Tools::from_env(), &call, &dir);
    std::fs::remove_dir_all(&dir).ok();
    c.map_err(|why| fail(Exit::Compile, format!("{func}: no CMOS count: {why}")))
}
