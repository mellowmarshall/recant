use crate::lint::Rule;
use crate::sarif::OutputFormat;

pub(crate) const FLAGS: &[&str] = &[
    "--fix",
    "--json",
    "--format=",
    "--rule=",
    "--exclude=",
    "--params=",
];
pub(crate) const USAGE: &str =
    "  recant lint [--fix] [--format human|json|sarif] [--json] [--params SET]
              [--rule RULE[,RULE...]] [--exclude RULE[,RULE...]] PATH...
             Check .rc files and directories for thermodynamic lints.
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
             --fix applies verified rewrites. Exit 1 if any lint remains.
";

#[doc = "The input paths, parameter set and output options for lint."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintCmd {
    pub(crate) paths: Vec<String>,
    pub(crate) fix: bool,
    pub(crate) format: OutputFormat,
    pub(crate) rules: Vec<Rule>,
    pub(crate) params: Option<String>,
}

pub(crate) fn lint<'a>(
    paths: Vec<String>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    flags: &[(&str, Option<&str>)],
) -> Result<LintCmd, String> {
    if paths.is_empty() {
        return Err("no input path".into());
    }
    let params = get("--params").flatten();
    if params.is_some_and(|p| p.is_empty() || p.starts_with("--")) {
        return Err("--params needs a parameter set".into());
    }
    Ok(LintCmd {
        paths,
        fix: get("--fix").is_some(),
        format: OutputFormat::parse(
            get("--json").is_some() && get("--format").flatten() != Some("json"),
            get("--format").flatten(),
        )?,
        rules: selected(flags)?,
        params: params.map(str::to_owned),
    })
}

fn selected(flags: &[(&str, Option<&str>)]) -> Result<Vec<Rule>, String> {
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
