#![doc = "Arguments for `recant check`."]

use crate::sarif::OutputFormat;

#[doc = "`check PATH... ...` (`crate::check_gate`)."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckCmd {
    #[doc = "The files and directories."]
    pub files: Vec<String>,
    #[doc = "Output format (`human`, `json`, or `sarif`)."]
    pub format: OutputFormat,
    #[doc = "Prove the contracts (`crate::check_prove`)."]
    pub prove: bool,
    #[doc = "Explain refuted contracts."]
    pub explain: bool,
    #[doc = "The budget file to check the entry points against."]
    pub budgets: Option<String>,
    #[doc = "The parameter set file; `None` is the default set."]
    pub params: Option<String>,
    #[doc = "Accept a module with no entry point."]
    pub library: bool,
    #[doc = "Stop at the first file that fails."]
    pub fail_fast: bool,
    #[doc = "Refuse each burn or unburn (`crate::zero_burn`)."]
    pub zero_burn: bool,
    #[doc = "Bypass `.recant/store` incremental cache reads and writes."]
    pub no_cache: bool,
    #[doc = "Skip slow proof and runtime loss-execution passes during rapid edit-check loops."]
    pub fast: bool,
    #[doc = "Emit structured JSON phase timing records to stderr."]
    pub trace_phases: bool,
    #[doc = "Check one source from standard input (`-`)."]
    pub(crate) stdin: bool,
    #[doc = "The name of standard input in the output; its directory resolves imports."]
    pub(crate) stdin_filepath: Option<String>,
}

pub(crate) const FLAGS: &[&str] = &[
    "--json",
    "--format=",
    "--prove",
    "--explain",
    "--budgets=",
    "--params=",
    "--stdin-filepath=",
    "--no-cache",
    "--fast",
    "--trace-phases",
    "--library",
    "--fail-fast",
    "--zero-burn",
];
pub(crate) const USAGE: &str =
    "  recant check PATH... [--json | --format sarif] [--prove [--explain]] [--budgets FILE]
               [--params PARAMS] [--library] [--fail-fast] [--zero-burn]
               [--fast] [--no-cache] [--trace-phases] [--stdin-filepath PATH] (inputs: PATH|-...)
             Check .rc files and directories. More than one path, or a directory,
             checks each .rc file and prints one summary, JSON object or SARIF log.
             - reads one source from stdin (once, checked after the files); after --
             it is a file named -. --stdin-filepath PATH names stdin in the
             output and resolves its imports from PATH's directory.
             --library accepts a module with no main entry point.
             --fail-fast stops at the first file that fails.
             --zero-burn refuses each burn or unburn (R-NRG-003).
             --fast skips slow proof and runtime loss-execution passes while keeping
             full syntax, type, reversibility, borrow, effect, park and budget checks.
             --no-cache bypasses the .recant/store incremental cache.
             --trace-phases emits JSON phase timings (lex, parse, check, mir, total,
             cache_hit) to stderr.
";

pub(crate) fn check<'a>(
    files: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<CheckCmd, String> {
    if files.is_empty() && stdin_count == 0 {
        return Err("no input path".into());
    }
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    let stdin_filepath = get("--stdin-filepath").flatten();
    if get("--stdin-filepath").is_some() {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let val = |f: &str| get(f).flatten().map(String::from);
    Ok(CheckCmd {
        files,
        format: OutputFormat::parse(get("--json").is_some(), get("--format").flatten())?,
        prove: get("--prove").is_some(),
        explain: get("--explain").is_some(),
        budgets: val("--budgets"),
        params: val("--params"),
        library: get("--library").is_some(),
        fail_fast: get("--fail-fast").is_some(),
        zero_burn: get("--zero-burn").is_some(),
        no_cache: get("--no-cache").is_some(),
        fast: get("--fast").is_some(),
        trace_phases: get("--trace-phases").is_some(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
    })
}
