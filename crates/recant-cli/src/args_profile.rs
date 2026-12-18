#![doc = "Argument parsing for `recant profile` (file or `-` standard input with `--stdin-filepath`)."]

use crate::args::{EnergyOpts, LIFT_NEEDS_CMOS_OPS, RunOpts, energy_opts, input_words, run_opts};
use crate::named_store::Set;

#[doc = "`profile FILE|- ...` (both engines, forward: `opts.engine` and `opts.backward` are unused)."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileArgs {
    #[doc = "The file; empty when reading standard input."]
    pub file: String,
    #[doc = "Read the one source from standard input (`-`)."]
    pub stdin: bool,
    #[doc = "The name of standard input in diagnostics, tables, JSON, and import/project lookup."]
    pub stdin_filepath: Option<String>,
    #[doc = "The lifted function, when the input is LLVM IR."]
    pub lift: Option<String>,
    #[doc = "The store, fuel, budget and step limit."]
    pub opts: RunOpts,
    #[doc = "Input words in stream order."]
    pub input: Vec<u32>,
    #[doc = "The rewrites of `--opt`, `--opt-pebble`, `--opt-park` and `--opt-sched`."]
    pub opt: crate::opt_pebble::Opt,
    #[doc = "Emit the profile, energy report or core ledger as JSON."]
    pub json: bool,
    #[doc = "The energy figure instead of the profile (`--energy`)."]
    pub energy: Option<EnergyOpts>,
    #[doc = "Named `--set PATH=VALUE` start values."]
    pub sets: Vec<Set>,
    #[doc = "Refuse a burn or unburn before the runs (`--zero-burn`)."]
    pub zero_burn: bool,
    #[doc = "The Recant-Core ledger instead of the profile (`--core`)."]
    pub core: Option<CoreOpts>,
}

#[doc = "The options of `profile --core`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreOpts {
    #[doc = "The stage-2 parameter set file whose clock pick prices the core; `None` is the default set."]
    pub params: Option<String>,
}

impl ProfileArgs {
    #[doc = "The input's display name: `file`, or for standard input `--stdin-filepath`, else `-`."]
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

pub(crate) fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    seen: &[(&str, Option<&str>)],
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<ProfileArgs, String> {
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `profile` takes one input"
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
    let sets = crate::named_store::sets(
        seen.iter()
            .filter(|(f, _)| *f == "--set")
            .filter_map(|(_, v)| *v),
        get("--store").is_some(),
    )?;
    if !sets.is_empty() && get("--lift").is_some() {
        return Err("--set requires a Recant source file, not --lift".into());
    }
    let opt = crate::opt_pebble::Opt::of(get)?;
    if get("--lift").is_some() {
        if opt.pebble {
            return Err(crate::opt_pebble::NOT_LIFTED.into());
        }
        if opt.park {
            return Err(crate::opt_park::NOT_LIFTED.into());
        }
        if opt.sched {
            return Err(crate::opt_sched::NOT_LIFTED.into());
        }
    }
    let core = get("--core").is_some();
    if core && get("--energy").is_some() {
        return Err(
            "`--energy` and `--core` together: one report, the class figure or the core ledger"
                .into(),
        );
    }
    let energy_val = |f: &str| match f {
        "--params" if core => None,
        _ => val(f),
    };
    if get("--energy").is_some()
        && get("--lift").is_some()
        && get("--cmos-ops").is_none()
        && get("--cmos-rv32").is_none()
    {
        return Err(LIFT_NEEDS_CMOS_OPS.into());
    }
    Ok(ProfileArgs {
        file: files.pop().unwrap_or_default(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
        lift: val("--lift").map(String::from),
        opts: run_opts(val, false, true, false)?,
        input: input_words(val("--input"))?,
        opt,
        json: get("--json").is_some(),
        energy: energy_opts(&energy_val, get("--energy").is_some())?,
        sets,
        zero_burn: get("--zero-burn").is_some(),
        core: core.then(|| CoreOpts {
            params: val("--params").map(String::from),
        }),
    })
}
