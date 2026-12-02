//! The flags of `recant harness` (`crate::harness`), read by
//! `crate::args::parse` like every other command's: each at most once, a
//! value flag with its value, one candidate file. `--vectors` and
//! `--budgets` are required: the task owns both, not the candidate.

/// The flags `harness` takes; those that take a value end in `=`.
pub const FLAGS: &[&str] = &["--vectors=", "--budgets=", "--params=", "--prove", "--json"];

/// The synopsis and flags of `harness` in `recant --help`.
pub const USAGE: &str = "  harness    accept a candidate kernel only when every gate passes (src/harness.rs states them):
             its static checks (L1, L2, L3, L6, L7, L8, L10), each task vector forward and backward on R-MIR
             and PISA-T, with --prove at least one contract and every contract proved by live Z3, and at
             least one budget of --budgets naming it, every one met; --json: one verdict object
             (src/harness_json.rs states it); the exit is 0 only when the candidate is accepted
  --vectors V harness: the task's golden vectors, `// run:` lines as spec/lang/README.md (Examples)
             writes them, each ending with a store; read from V, never from the candidate
";

/// `harness CANDIDATE.rc ...` (`crate::harness`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HarnessCmd {
    /// The candidate program.
    pub candidate: String,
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
}

/// The `harness` command from its candidate and flag values (`val`,
/// `None` when a flag is not given; `prove` and `json`, whether those
/// flags are).
pub fn harness<'a>(
    candidate: String,
    prove: bool,
    json: bool,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<HarnessCmd, String> {
    let need = |f: &str, what: &str| {
        val(f)
            .map(String::from)
            .ok_or_else(|| format!("`harness` needs `{f} {what}`: the task owns it"))
    };
    Ok(HarnessCmd {
        candidate,
        vectors: need("--vectors", "VECTORS.txt")?,
        budgets: need("--budgets", "BUDGETS.txt")?,
        params: val("--params").map(String::from),
        prove,
        json,
    })
}
