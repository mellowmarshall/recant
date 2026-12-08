//! The flags of `recant cost` (`crate::cost`), read by `crate::args::parse`
//! like every other command's: each at most once, a value flag with its
//! value, one file. `--json` and `--markdown` are two forms of one report,
//! so they do not go together; `--proc` names one procedure, never none.

/// The flags `cost` takes; those that take a value end in `=`.
pub const FLAGS: &[&str] = &[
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

/// `cost FILE ...` (`crate::cost`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostCmd {
    /// The file.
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
    /// Report the one procedure of this name only.
    pub proc: Option<String>,
    /// Leave out the per-statement R-NRG-001 notes.
    pub summary: bool,
    /// Refuse every selected procedure that erases a bit or is unbounded.
    pub zero_burn: bool,
}

/// The `cost` command from its file and flags (`get`: `None` when a flag is
/// not given, else its value, `None` for a flag that takes none).
pub fn parse<'a>(
    file: String,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<CostCmd, String> {
    let val = |f: &str| get(f).flatten();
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
    Ok(CostCmd {
        file,
        lift: val("--lift").map(String::from),
        format,
        budgets: val("--budgets").map(String::from),
        params: val("--params").map(String::from),
        opt: get("--opt").is_some(),
        proc,
        summary: get("--summary").is_some(),
        zero_burn: get("--zero-burn").is_some(),
    })
}
