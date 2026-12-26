use crate::lint::Rule;
use crate::sarif::OutputFormat;

pub(crate) const FLAGS: &[&str] = &[
    "--fix",
    "--diff",
    "--json",
    "--format=",
    "--rule=",
    "--exclude=",
    "--params=",
    "--no-cache",
    "--stdin-filepath=",
];
pub(crate) const USAGE: &str =
    "  recant lint [--fix | --diff] [--format human|json|sarif] [--json] [--params SET]
              [--rule RULE[,RULE...]] [--exclude RULE[,RULE...]] [--no-cache]
              [--stdin-filepath PATH] PATH|-...
             Check .rc files and directories for thermodynamic lints.
             - reads one source from stdin (once, not with --fix); after --
             it is a file named -. --stdin-filepath PATH names stdin in the
             output and resolves its imports from PATH's directory.
             Rules accept names or LINT-001 through LINT-027; flags can repeat.
             Exclusions take priority. --json is an alias for --format json.
             Algebraic rules: zero-update, inverse-pair, self-swap, double-swap
             (both editions).
             Cleanup rules: unused-const-mut, unused-const-let (2027 const fn),
             redundant-rotate, unused-local, redundant-assert, double-negation,
             zero-shift, identity-op, self-comparison, idempotent-op, self-cancel,
             redundant-bool-logic (both editions), empty-else,
             redundant-match-guard, empty-with, redundant-bool-cmp,
             noop-const-assign (2027).
             --fix applies verified rewrites. --diff previews them as a unified
             diff on stdout without editing files (unfixed lints on stderr).
             --no-cache bypasses the .recant/store incremental cache in read-only mode.
             Exit 1 if any lint or diff remains.
";

#[doc = "The input paths, parameter set and output options for lint."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintCmd {
    pub(crate) paths: Vec<String>,
    pub(crate) fix: bool,
    pub(crate) diff: bool,
    pub(crate) format: OutputFormat,
    pub(crate) rules: Vec<Rule>,
    pub(crate) params: Option<String>,
    pub(crate) no_cache: bool,
    pub(crate) stdin: bool,
    pub(crate) stdin_filepath: Option<String>,
}

pub(crate) fn lint<'a>(
    paths: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    flags: &[(&str, Option<&str>)],
) -> Result<LintCmd, String> {
    if paths.is_empty() && stdin_count == 0 {
        return Err("no input path".into());
    }
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    let params = get("--params").flatten();
    if params.is_some_and(|p| p.is_empty() || p.starts_with("--")) {
        return Err("--params needs a parameter set".into());
    }
    let fix = get("--fix").is_some();
    let diff = get("--diff").is_some();
    if stdin && fix {
        return Err("--fix cannot be combined with stdin `-`".into());
    }
    let stdin_filepath = get("--stdin-filepath").flatten();
    if get("--stdin-filepath").is_some() {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    if fix && diff {
        return Err("--diff and --fix cannot be combined".into());
    }
    if diff && (get("--json").is_some() || get("--format").is_some()) {
        return Err("--diff cannot be combined with --json or --format".into());
    }
    Ok(LintCmd {
        paths,
        fix,
        diff,
        format: OutputFormat::parse(
            get("--json").is_some() && get("--format").flatten() != Some("json"),
            get("--format").flatten(),
        )?,
        rules: selected(flags)?,
        params: params.map(str::to_owned),
        no_cache: get("--no-cache").is_some(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
    })
}

pub(crate) fn selected(flags: &[(&str, Option<&str>)]) -> Result<Vec<Rule>, String> {
    let mut include = Vec::new();
    let mut exclude = Vec::new();
    for &(flag, value) in flags {
        let target = match flag {
            "--rule" => &mut include,
            "--exclude" => &mut exclude,
            _ => continue,
        };
        for text in value.unwrap_or_default().split(',') {
            let rule = Rule::parse(text)
                .ok_or_else(|| format!("{flag}: unknown or empty rule '{text}'"))?;
            target.push(rule);
        }
    }
    Ok(Rule::ALL
        .into_iter()
        .filter(|rule| (include.is_empty() || include.contains(rule)) && !exclude.contains(rule))
        .collect())
}
