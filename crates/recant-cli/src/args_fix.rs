#![doc = "Command-line arguments for `recant fix`."]

use crate::args_lint::selected;
use crate::lint::Rule;

pub(crate) const FLAGS: &[&str] = &[
    "--check",
    "--diff",
    "--json",
    "--params=",
    "--rule=",
    "--exclude=",
];

pub(crate) const USAGE: &str = "  recant fix [--check | --diff] [--json] [--params SET]
             [--rule RULE[,RULE...]] [--exclude RULE[,RULE...]] [PATH...]
             Run safe verified `lint --fix` followed by canonical `fmt` in one pass.
             With no paths, uses recant.toml project roots or the current directory.
             --check verifies no lint or formatting changes remain without writing.
             --diff prints unified diffs for combined lint and formatting changes.
             --json emits one recant.fix.v1 report with scanned files, lint fixes,
             formatting changes, and remaining diagnostics. Exit 1 if any drift,
             unfixed lint, or diagnostic remains.
";

#[doc = "Parsed options for one-shot `recant fix`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixCmd {
    pub(crate) paths: Vec<String>,
    pub(crate) check: bool,
    pub(crate) diff: bool,
    pub(crate) json: bool,
    pub(crate) rules: Vec<Rule>,
    pub(crate) params: Option<String>,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<FixCmd>, String> {
    if matches!(args, [flag] if matches!(flag.as_str(), "-h" | "--help")) {
        return Ok(None);
    }
    let mut paths = Vec::new();
    let mut seen: Vec<(&str, Option<&str>)> = Vec::new();
    let mut files_only = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let a = arg.as_str();
        if a == "--" && !files_only {
            files_only = true;
            continue;
        }
        if files_only || !a.starts_with('-') {
            paths.push(a.to_owned());
            continue;
        }
        let takes = FLAGS.iter().find_map(|f| match f.strip_suffix('=') {
            Some(name) if name == a => Some(true),
            None if *f == a => Some(false),
            _ => None,
        });
        let value = match takes {
            None => return Err(format!("`fix` takes no flag `{a}`")),
            Some(true) => {
                let v = it
                    .next()
                    .map(String::as_str)
                    .ok_or_else(|| format!("`{a}` needs a value"))?;
                Some(v)
            }
            Some(false) => None,
        };
        if seen.iter().any(|(f, _)| *f == a) && !matches!(a, "--rule" | "--exclude") {
            return Err(format!("`{a}` is given twice"));
        }
        seen.push((a, value));
    }
    let get = |f: &str| seen.iter().find(|(g, _)| *g == f).map(|(_, v)| *v);
    let check = get("--check").is_some();
    let diff = get("--diff").is_some();
    if check && diff {
        return Err("--check and --diff cannot be combined".into());
    }
    let params = get("--params").flatten();
    if params.is_some_and(|p| p.is_empty() || p.starts_with("--")) {
        return Err("--params needs a parameter set".into());
    }
    Ok(Some(FixCmd {
        paths,
        check,
        diff,
        json: get("--json").is_some(),
        rules: selected(&seen)?,
        params: params.map(str::to_owned),
    }))
}
