//! The flags of `recant cost` (`crate::cost`), read by `crate::args::parse`
//! like every other command's: each at most once, a value flag with its
//! value, one input: a file, or `-` for standard input (`--stdin-filepath`
//! names it). `--json` and `--markdown` are two forms of one report,
//! so they do not go together; `--proc` names one procedure, never none.

/// The flags `cost` takes; those that take a value end in `=`.
pub const FLAGS: &[&str] = &[
    "--target-arch=",
    "--multi-arch",
    "--charge-audit",
    "--stdin-filepath=",
    "--lift=",
    "--json",
    "--markdown",
    "--budgets=",
    "--params=",
    "--opt",
    "--proc=",
    "--summary",
    "--zero-burn",
];

/// The report's form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostFormat {
    /// The table for people.
    Human,
    /// One JSON object (`crate::cost` states it).
    Json,
    /// A GitHub-Flavored Markdown report.
    Markdown,
}

/// `cost FILE|- ...` (`crate::cost`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostCmd {
    /// The file; empty when the input is standard input.
    pub file: String,
    /// The lifted function, when FILE is LLVM IR.
    pub lift: Option<String>,
    /// The report's form.
    pub format: CostFormat,
    /// The budget file.
    pub budgets: Option<String>,
    /// The parameter set file; `None` is the default set.
    pub params: Option<String>,
    /// Optimize the R-MIR (recant-opt) before inferring its costs.
    pub opt: bool,
    /// One requested projection and optional optimizer model.
    pub target: Option<recant_mir::target::TargetArch>,
    /// Compare all four models for a common module.
    pub multi_arch: bool,
    /// Include a module-wide charge lifecycle audit.
    pub charge_audit: bool,
    /// Report the one procedure of this name only.
    pub proc: Option<String>,
    /// Leave out the per-statement R-NRG-001 notes.
    pub summary: bool,
    /// Refuse every selected procedure that erases a bit or is unbounded.
    pub zero_burn: bool,
    /// Cost one source from standard input (`-`).
    pub stdin: bool,
    /// The name of standard input in the output; its directory resolves imports.
    pub stdin_filepath: Option<String>,
}

impl CostCmd {
    /// The input's name: the file, or the name of standard input.
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

/// The `cost` command from its files, its count of `-` and its flags (`get`: `None` when a flag is
/// not given, else its value, `None` for a flag that takes none).
pub fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<CostCmd, String> {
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
            "stdin `-` and the file `{file}` together: `cost` takes one input"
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
    let format = match (get("--json").is_some(), get("--markdown").is_some()) {
        (true, true) => {
            return Err("`--json` and `--markdown` together: the report has one form".into());
        }
        (true, false) => CostFormat::Json,
        (false, true) => CostFormat::Markdown,
        (false, false) => CostFormat::Human,
    };
    let proc = val("--proc").map(String::from);
    if proc.as_deref() == Some("") {
        return Err("`--proc` needs a procedure name, not an empty one".into());
    }
    let raw = val("--target-arch");
    let target = raw
        .filter(|v| *v != "all")
        .map(|v| crate::target_arch::Arch::parse(v, true))
        .transpose()?
        .map(crate::target_arch::Arch::model);
    let multi_arch = get("--multi-arch").is_some() || raw == Some("all");
    if target.is_some() && multi_arch {
        return Err("--multi-arch conflicts with a single --target-arch".into());
    }
    let charge_audit = get("--charge-audit").is_some();
    if proc.is_some() && (multi_arch || target.is_some() || charge_audit) {
        return Err("--proc cannot filter module-wide architecture or charge reports".into());
    }
    Ok(CostCmd {
        target,
        multi_arch,
        charge_audit,
        file: files.pop().unwrap_or_default(),
        lift: val("--lift").map(String::from),
        format,
        budgets: val("--budgets").map(String::from),
        params: val("--params").map(String::from),
        opt: get("--opt").is_some(),
        proc,
        summary: get("--summary").is_some(),
        zero_burn: get("--zero-burn").is_some(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
    })
}
