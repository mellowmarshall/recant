use crate::args::CheckCmd;
use crate::sarif::OutputFormat;

pub(crate) const FLAGS: &[&str] = &[
    "--json",
    "--format=",
    "--prove",
    "--explain",
    "--budgets=",
    "--params=",
    "--library",
    "--fail-fast",
    "--zero-burn",
];
pub(crate) const USAGE: &str =
    "  recant check PATH... [--json | --format sarif] [--prove [--explain]] [--budgets FILE]
               [--params PARAMS] [--library] [--fail-fast] [--zero-burn]
             Check .rc files and directories. More than one path, or a directory,
             checks each .rc file and prints one summary, JSON object or SARIF log.
             --library accepts a module with no main entry point.
             --fail-fast stops at the first file that fails.
             --zero-burn refuses each burn or unburn (R-NRG-003).
";

pub(crate) fn check<'a>(
    files: Vec<String>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<CheckCmd, String> {
    if files.is_empty() {
        return Err("no input path".into());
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
    })
}
