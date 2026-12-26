#![doc = "Arguments of the project-wide .rc test runner."]

pub(crate) const FLAGS: &[&str] = &[
    "--stdin-filepath=",
    "--engine=",
    "--filter=",
    "--opt",
    "--prove",
    "--budgets=",
    "--params=",
    "--list",
    "--fail-fast",
    "-x",
    "--affected",
    "--fast",
    "--no-cache",
    "--trace-phases",
    "--json",
    "--format=",
    "--doc",
    "--zero-burn",
];
pub(crate) const USAGE: &str =
    "  recant test [PATH...] [--engine mir|emu|both|native] [--opt] [--prove] [--budgets FILE]
                       [--params PARAMS] [--filter SUBSTR] [--list] [--fail-fast|-x]
                       [--json | --format human|json|sarif|junit] [--doc] [--zero-burn]
                       [--affected] [--fast] [--no-cache] [--trace-phases]
                       [--stdin-filepath PATH] (inputs: PATH|-...)
             Check .rc files recursively (default recant.toml test roots or .).
             - reads one source from stdin (once, after files); after -- it is a file named -.
             --stdin-filepath PATH names stdin and resolves its imports, doc-tests and project.
             --filter selects paths containing SUBSTR.
             Verify each run line forward. From a final store, run backward to the start store
             or the stated burn horizon. For SFuel, verify the MIR stop at the stated fuel
             and compare the emulator with a MIR run that has enough fuel to finish.
             --opt also runs each vector on the optimized R-MIR (mir-opt, emu-opt).
             --prove checks contracts with Z3. --budgets checks the named entry points.
             --list prints each selected file, its kind and its vector count; it runs nothing.
             --fail-fast (-x) stops after the first failing file.
             --json prints the suite verdict, counts and per-file results.
             --format sarif prints SARIF 2.1.0 diagnostics; --format junit prints JUnit XML.
             --zero-burn fails each file whose R-MIR (after --opt) has a burn or unburn
             in main or any procedure, library files too.
             --affected skips test files whose transitive content digest is already PASS
             in .recant/store and reports skipped and run counts.
             --fast skips slow proof (--prove) and optimization (--opt) passes during rapid
             iteration and isolates its cache key from full-mode runs.
             --no-cache bypasses the .recant/store incremental cache.
             --trace-phases emits JSON phase timings (lex, parse, check, mir, total,
             cache_hit) to stderr.
             --doc runs the fenced recant or rc doc-tests of the selected files instead,
             with --engine, --opt, --filter, --list, --fail-fast and --zero-burn;
             one result per doc-test. --list with --zero-burn lists and runs nothing.
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Engines {
    Mir,
    Emu,
    Both,
    Native,
}

impl Engines {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mir => "mir",
            Self::Emu => "emu",
            Self::Both => "both",
            Self::Native => "native",
        }
    }
}

#[doc = "The report format of `recant test`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TestFormat {
    Human,
    Json,
    Sarif,
    Junit,
}

impl TestFormat {
    fn parse(json: bool, format: Option<&str>) -> Result<Self, String> {
        match (json, format) {
            (true, Some(f)) => Err(format!("`--json` and `--format {f}` cannot be combined")),
            (true, None) | (false, Some("json")) => Ok(Self::Json),
            (false, None | Some("human")) => Ok(Self::Human),
            (false, Some("sarif")) => Ok(Self::Sarif),
            (false, Some("junit")) => Ok(Self::Junit),
            (false, Some(f)) => Err(format!("unknown format `{f}`: human, json, sarif or junit")),
        }
    }
}

#[doc = "The selected paths, engines, optional checks and report format."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCmd {
    pub(crate) paths: Vec<String>,
    pub(crate) stdin: bool,
    pub(crate) stdin_filepath: Option<String>,
    pub(crate) engine: Engines,
    pub(crate) filter: Option<String>,
    pub(crate) opt: bool,
    pub(crate) prove: bool,
    pub(crate) budgets: Option<String>,
    pub(crate) params: Option<String>,
    pub(crate) list: bool,
    pub(crate) fail_fast: bool,
    pub(crate) doc: bool,
    pub(crate) zero_burn: bool,
    pub(crate) affected: bool,
    pub(crate) fast: bool,
    pub(crate) no_cache: bool,
    pub(crate) trace_phases: bool,
    pub(crate) format: TestFormat,
}

pub(crate) fn test<'a>(
    paths: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<TestCmd, String> {
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    let val = |f| get(f).flatten();
    let stdin_filepath = val("--stdin-filepath");
    if get("--stdin-filepath").is_some() {
        let Some(_) = stdin_filepath.filter(|p| crate::doc_input::valid_stdin_filepath(p)) else {
            return Err("--stdin-filepath needs a non-empty file path".into());
        };
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let engine = match val("--engine").unwrap_or("mir") {
        "mir" => Engines::Mir,
        "emu" => Engines::Emu,
        "both" => Engines::Both,
        "native" => Engines::Native,
        e => return Err(format!("unknown engine `{e}`: mir, emu, both or native")),
    };
    let format = TestFormat::parse(get("--json").is_some(), val("--format"))?;
    let list = get("--list").is_some();
    if list && matches!(format, TestFormat::Sarif | TestFormat::Junit) {
        return Err("`--list` prints human or JSON output only".into());
    }
    let doc = get("--doc").is_some();
    if doc {
        for flag in [
            "--prove",
            "--budgets",
            "--params",
            "--affected",
            "--trace-phases",
        ] {
            if get(flag).is_some() {
                return Err(format!("`--doc` cannot be combined with `{flag}`"));
            }
        }
    }
    Ok(TestCmd {
        paths,
        stdin,
        stdin_filepath: stdin_filepath.map(String::from),
        engine,
        filter: val("--filter").map(String::from),
        opt: get("--opt").is_some(),
        prove: get("--prove").is_some(),
        budgets: val("--budgets").map(String::from),
        params: val("--params").map(String::from),
        list,
        fail_fast: get("--fail-fast").is_some() || get("-x").is_some(),
        doc,
        zero_burn: get("--zero-burn").is_some(),
        affected: get("--affected").is_some(),
        fast: get("--fast").is_some(),
        no_cache: get("--no-cache").is_some(),
        trace_phases: get("--trace-phases").is_some(),
        format,
    })
}
