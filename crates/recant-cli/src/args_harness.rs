//! The flags of `recant harness` (`crate::harness`), read by
//! `crate::args::parse` like every other command's: each at most once, a
//! value flag with its value, one candidate file. `--vectors` and
//! `--budgets` are required: the task owns both, not the candidate.

/// The flags `harness` takes; those that take a value end in `=`.
pub const FLAGS: &[&str] = &[
    "--vectors=",
    "--budgets=",
    "--params=",
    "--prove",
    "--json",
    "--zero-burn",
    "--stdin-filepath=",
];

/// The synopsis and flags of `harness` in `recant --help`.
pub const USAGE: &str = "  harness    accept a candidate kernel only when every gate passes (src/harness.rs states them):
             its static checks (L1, L2, L3, L6, L7, L8, L10), each task vector forward and backward on R-MIR
             and PISA-T, with --prove at least one contract and every contract proved by live Z3, and at
             least one budget of --budgets naming it, every one met; --json: one verdict object
             (src/harness_json.rs states it); --zero-burn also refuses a candidate whose R-MIR, or a
             procedure of its source that is not lowered, has a burn or unburn; - reads the candidate
             from stdin, after -- it is a file named -; --stdin-filepath PATH names stdin in diagnostics,
             verdicts, budgets and JSON and resolves its imports and project from PATH's directory; the
             exit is 0 only when the candidate is accepted
  --vectors V harness: the task's golden vectors, `// run:` lines as spec/lang/README.md (Examples)
             writes them, each ending with a store; read from V, never from the candidate
";

/// `harness CANDIDATE.rc|- ...` (`crate::harness`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarnessCmd {
    /// The candidate program; empty when reading standard input.
    pub candidate: String,
    #[doc = "Read the candidate source from standard input (`-`)."]
    pub stdin: bool,
    #[doc = "The name of standard input in diagnostics, verdicts, budgets, JSON, and import/project lookup."]
    pub stdin_filepath: Option<String>,
    /// The task's golden vectors.
    pub vectors: String,
    /// The task's budget file (`crate::energy_budget`).
    pub budgets: String,
    /// The parameter set file; `None` is the default set.
    pub params: Option<String>,
    /// Prove the contracts (`crate::check_prove`).
    pub prove: bool,
    /// The verdict as JSON on stdout.
    pub json: bool,
    /// Refuse a candidate that holds a burn or unburn (`crate::zero_burn`).
    pub zero_burn: bool,
}

impl HarnessCmd {
    #[doc = "The candidate's display name: `candidate`, or for standard input `--stdin-filepath`, else `-`."]
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.candidate
        }
    }
}

pub(crate) fn is_flag_token(token: &str) -> bool {
    matches!(token, "--" | "-h" | "--help")
        || FLAGS.iter().any(|f| f.trim_end_matches('=') == token)
}

/// The `harness` command from its candidate files, `-` count, and flags.
pub fn harness<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<HarnessCmd, String> {
    let on = |f: &str| get(f).is_some();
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
            "stdin `-` and the file `{file}` together: `harness` takes one candidate"
        ));
    }
    if !stdin && files.is_empty() {
        return Err("no input file".into());
    }
    let stdin_filepath = val("--stdin-filepath");
    if on("--stdin-filepath") {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let candidate = files.pop().unwrap_or_default();
    let need = |f: &str, what: &str| {
        val(f)
            .map(String::from)
            .ok_or_else(|| format!("`harness` needs `{f} {what}`: the task owns it"))
    };
    Ok(HarnessCmd {
        candidate,
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
        vectors: need("--vectors", "VECTORS.txt")?,
        budgets: need("--budgets", "BUDGETS.txt")?,
        params: val("--params").map(String::from),
        prove: on("--prove"),
        json: on("--json"),
        zero_burn: on("--zero-burn"),
    })
}
