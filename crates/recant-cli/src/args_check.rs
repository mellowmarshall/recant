use crate::args::CheckCmd;
use crate::sarif::OutputFormat;

pub(crate) const FLAGS: &[&str] = &[
    "--json",
    "--format=",
    "--prove",
    "--explain",
    "--budgets=",
    "--params=",
    "--stdin-filepath=",
    "--library",
    "--fail-fast",
    "--zero-burn",
];
pub(crate) const USAGE: &str =
    "  recant check PATH... [--json | --format sarif] [--prove [--explain]] [--budgets FILE]
               [--params PARAMS] [--library] [--fail-fast] [--zero-burn]
               [--stdin-filepath PATH] (inputs: PATH|-...)
             Check .rc files and directories. More than one path, or a directory,
             checks each .rc file and prints one summary, JSON object or SARIF log.
             - reads one source from stdin (once, checked after the files); after --
             it is a file named -. --stdin-filepath PATH names stdin in the
             output and resolves its imports from PATH's directory.
             --library accepts a module with no main entry point.
             --fail-fast stops at the first file that fails.
             --zero-burn refuses each burn or unburn (R-NRG-003).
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
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
    })
}
