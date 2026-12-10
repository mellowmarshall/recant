//! `recant build`: compile a program to PISA-T assembly, with its data
//! memory sized from the declared arrays, optional statistics
//! ([`crate::build_stats`]) and the `--zero-burn` gate.

use crate::build_stats::{Report, Stats, json};
use crate::exit::Exit;
use crate::stages;
use recant_ast::runs::word;
use std::path::Path;

/// `build FILE|- [-o OUT] [--opt] [--msize N] [--budgets FILE] [--stats] [--json] [--zero-burn] [--stdin-filepath PATH]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildArgs {
    /// The file; empty when the input is standard input.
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
    /// Read the one source from standard input (`-`).
    pub stdin: bool,
    /// The name of standard input in the output; its directory resolves
    /// imports and finds its project.
    pub stdin_filepath: Option<String>,
}

impl BuildArgs {
    /// The input's name: the file, or the name of standard input.
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

/// The [`BuildArgs`] of the one input (`files`, or standard input when
/// `stdin_count` is 1) and the flags `get` finds.
pub(crate) fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<BuildArgs, String> {
    let val = |f: &str| get(f).flatten();
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `build` takes one input"
        ));
    }
    if !stdin && files.is_empty() {
        return Err("no input file".into());
    }
    let stdin_filepath = val("--stdin-filepath");
    if get("--stdin-filepath").is_some() {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    if val("-o") == Some("") {
        return Err("-o needs a file path".into());
    }
    Ok(BuildArgs {
        file: files.pop().unwrap_or_default(),
        out: val("-o").map(String::from),
        opt: get("--opt").is_some(),
        msize: val("--msize")
            .map(|v| word(v).map_err(|e| format!("--msize: {e}")))
            .transpose()?,
        budgets: val("--budgets").map(String::from),
        stats: get("--stats").is_some(),
        json: get("--json").is_some(),
        zero_burn: get("--zero-burn").is_some(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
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
    let name = a.path();
    let src = if a.stdin {
        crate::check_gate::read_stdin()?
    } else {
        stages::read(&a.file)?
    };
    let m = stages::module(name, &src, a.opt)?;
    if a.stdin {
        let named = a.stdin_filepath.is_some();
        crate::cost::gate_src(name, src.clone(), named, a.budgets.as_deref())?;
    } else {
        crate::cost::gate(&a.file, a.budgets.as_deref())?;
    }
    let msize = msize(&m, a.msize, declared(name, &src))?;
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
            file: name,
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
            let text = stats.human(name, msize);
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
