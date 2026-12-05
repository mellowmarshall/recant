pub(crate) const FLAGS: &[&str] = &["--fix", "--json", "--params="];
pub(crate) const USAGE: &str = "  recant lint [--fix] [--json] [--params SET] PATH...
             Check .rc files and directories for thermodynamic lints.
             Edition 2027: manual-uncompute, redundant-skip, identity-cast.
             --fix applies verified rewrites. Exit 1 if any lint remains.
";

#[doc = "The input paths, parameter set and output options for lint."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintCmd {
    pub(crate) paths: Vec<String>,
    pub(crate) fix: bool,
    pub(crate) json: bool,
    pub(crate) params: Option<String>,
}

pub(crate) fn lint<'a>(
    paths: Vec<String>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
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
        json: get("--json").is_some(),
        params: params.map(str::to_owned),
    })
}
