//! `recant build`: compile a program to PISA-T assembly, with its data
//! memory sized from the declared arrays, optional statistics
//! ([`crate::build_stats`]) and the `--zero-burn` gate.

use crate::build_stats::{Report, Stats, json};
use crate::exit::Exit;
use crate::stages;
use recant_ast::runs::word;
use std::path::Path;

/// `build FILE [-o OUT] [--opt] [--msize N] [--budgets FILE] [--stats] [--json] [--zero-burn]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildArgs {
    /// The file.
    pub file: String,
    /// The output file; `None` is stdout.
    pub out: Option<String>,
    /// Rewrite the linear regions first.
    pub opt: bool,
    /// The data memory's size; `None` takes the declared arrays' size.
    pub msize: Option<u32>,
    /// The budget file (`crate::energy_budget`).
    pub budgets: Option<String>,
    /// Print the build statistics.
    pub stats: bool,
    /// Print one `recant.build.v1` object.
    pub json: bool,
    /// Refuse a program that holds a `BURN`.
    pub zero_burn: bool,
}

/// The [`BuildArgs`] of `file` and the flags `get` finds.
pub(crate) fn parse<'a>(
    file: String,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<BuildArgs, String> {
    let val = |f: &str| get(f).flatten();
    Ok(BuildArgs {
        file,
        out: val("-o").map(String::from),
        opt: get("--opt").is_some(),
        msize: val("--msize")
            .map(|v| word(v).map_err(|e| format!("--msize: {e}")))
            .transpose()?,
        budgets: val("--budgets").map(String::from),
        stats: get("--stats").is_some(),
        json: get("--json").is_some(),
        zero_burn: get("--zero-burn").is_some(),
    })
}

/// The data memory size the declared arrays of `file` need: the end of
/// the last region, hidden local arrays included; `None` with no array.
fn declared(file: &str, src: &str) -> Option<u32> {
    recant_syntax::contracts::parse_file(Path::new(file), src)
        .ok()?
        .arrays
        .iter()
        .map(|r| r.base.saturating_add(r.len))
        .max()
        .filter(|&n| n > 0)
}

/// The data memory size: the declared arrays' unless `given` is larger;
/// with no array in use, [`stages::msize`].
fn msize(m: &recant_mir::ir::Module, given: Option<u32>, need: Option<u32>) -> Result<u32, Exit> {
    match (need.filter(|_| stages::uses_memory(m)), given) {
        (None, given) => stages::msize(m, given),
        (Some(req), None) => Ok(req),
        (Some(req), Some(n)) if n < req => Err(stages::fail(
            Exit::Usage,
            format!(
                "--msize {n} is below the declared array memory size {req} {}",
                crate::args::HINT
            ),
        )),
        (Some(_), Some(n)) => Ok(n),
    }
}

/// `recant build`.
pub fn command(a: &BuildArgs) -> Result<Exit, Exit> {
    let src = stages::read(&a.file)?;
    let m = stages::module(&a.file, &src, a.opt)?;
    crate::cost::gate(&a.file, a.budgets.as_deref())?;
    let msize = msize(&m, a.msize, declared(&a.file, &src))?;
    let compiled = stages::checked(&m, |c| stages::build_mem(c, msize))?;
    let stats = Stats::of(&compiled);
    let refused = a.zero_burn && stats.burns() > 0;
    if !refused && let Some(o) = &a.out {
        std::fs::write(o, &compiled.asm)
            .map_err(|e| stages::fail(Exit::Io, format!("{o}: {e}")))?;
    }
    if a.json {
        let asm = (!refused && a.out.is_none()).then_some(compiled.asm.as_str());
        let report = Report {
            ok: !refused,
            file: &a.file,
            out: a.out.as_deref(),
            opt: a.opt,
            msize,
            asm,
        };
        stages::say(&json(&stats, &report))?;
    } else if refused {
        warn!(
            "recant: error: --zero-burn failed: compiled program contains {} burn instruction(s)",
            stats.burns()
        );
    } else {
        if a.out.is_none() {
            stages::say(&compiled.asm)?;
        }
        if a.stats {
            let text = stats.human(&a.file, msize);
            match a.out {
                None => warn!("{}", text.trim_end()),
                Some(_) => stages::say(&text)?,
            }
        }
    }
    match refused {
        true => Err(Exit::Diagnostics),
        false => Ok(Exit::Ok),
    }
}
