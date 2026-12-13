#![doc = "Argument parsing for `recant analyze` (file or `-` standard input with `--stdin-filepath`)."]

use crate::args::{
    ANALYZE_OPT_NEEDS_LIFT, EnergyOpts, LIFT_NEEDS_CMOS_OPS, RunOpts, energy_opts, input_words,
    run_opts,
};
use crate::named_store::Set;

#[doc = "`analyze FILE|- ...` (`crate::analyze`)."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalyzeArgs {
    #[doc = "The file; empty when reading standard input."]
    pub file: String,
    #[doc = "Read the one source from standard input (`-`)."]
    pub stdin: bool,
    #[doc = "The name of standard input in diagnostics, refusals, tables, JSON, and import/project lookup."]
    pub stdin_filepath: Option<String>,
    #[doc = "The lifted function, when the input is LLVM IR."]
    pub lift: Option<String>,
    #[doc = "With `lift`, optimize it under its entry contract (`crate::profile_opt`)."]
    pub opt: bool,
    #[doc = "The store, fuel, budget and step limit."]
    pub opts: RunOpts,
    #[doc = "Input words in stream order."]
    pub input: Vec<u32>,
    #[doc = "The analysis as JSON."]
    pub json: bool,
    #[doc = "The parameter set and the CMOS count."]
    pub energy: EnergyOpts,
    #[doc = "`--deny-thermodynamic-loss` (`crate::analyze_deny`)."]
    pub deny: bool,
    #[doc = "Named `--set PATH=VALUE` start values."]
    pub sets: Vec<Set>,
    #[doc = "Refuse a burn or unburn before the runs (`--zero-burn`)."]
    pub zero_burn: bool,
}

impl AnalyzeArgs {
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
) -> Result<AnalyzeArgs, String> {
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `analyze` takes one input"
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
    if get("--lift").is_some() && get("--cmos-ops").is_none() && get("--cmos-rv32").is_none() {
        return Err(LIFT_NEEDS_CMOS_OPS.into());
    }
    if get("--opt").is_some() && get("--lift").is_none() {
        return Err(ANALYZE_OPT_NEEDS_LIFT.into());
    }
    Ok(AnalyzeArgs {
        file: files.pop().unwrap_or_default(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
        lift: val("--lift").map(String::from),
        opt: get("--opt").is_some(),
        opts: run_opts(val, false, true, false)?,
        input: input_words(val("--input"))?,
        json: get("--json").is_some(),
        energy: energy_opts(val, true)?.unwrap_or(EnergyOpts {
            params: None,
            cmos_ops: None,
            cmos_rv32: None,
        }),
        deny: get("--deny-thermodynamic-loss").is_some(),
        sets,
        zero_burn: get("--zero-burn").is_some(),
    })
}
