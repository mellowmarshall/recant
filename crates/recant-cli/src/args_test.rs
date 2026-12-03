#![doc = "Arguments of the project-wide .rc test runner."]

use crate::sarif::OutputFormat;

pub(crate) const FLAGS: &[&str] = &[
    "--engine=",
    "--filter=",
    "--prove",
    "--budgets=",
    "--params=",
    "--json",
    "--format=",
];
pub(crate) const USAGE: &str =
    "  recant test [PATH...] [--engine mir|emu|both] [--prove] [--budgets FILE] [--params PARAMS]
                       [--filter SUBSTR] [--json | --format sarif]
             Check .rc files recursively (default recant.toml test roots or .).
             --filter selects paths containing SUBSTR.
             Verify each run line forward. From a final store, run backward to the start store
             or the stated burn horizon. For SFuel, verify the MIR stop at the stated fuel
             and compare the emulator with a MIR run that has enough fuel to finish.
             --prove checks contracts with Z3. --budgets checks the named entry points.
             --json prints the suite verdict, counts and per-file results.
             --format sarif prints SARIF 2.1.0 diagnostics.
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Engines {
    Mir,
    Emu,
    Both,
}

impl Engines {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mir => "mir",
            Self::Emu => "emu",
            Self::Both => "both",
        }
    }
}

#[doc = "The selected paths, engines, optional checks and report format."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCmd {
    pub(crate) paths: Vec<String>,
    pub(crate) engine: Engines,
    pub(crate) filter: Option<String>,
    pub(crate) prove: bool,
    pub(crate) budgets: Option<String>,
    pub(crate) params: Option<String>,
    pub(crate) format: OutputFormat,
}

pub(crate) fn test<'a>(
    paths: Vec<String>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<TestCmd, String> {
    let val = |f| get(f).flatten();
    let engine = match val("--engine").unwrap_or("mir") {
        "mir" => Engines::Mir,
        "emu" => Engines::Emu,
        "both" => Engines::Both,
        e => return Err(format!("unknown engine `{e}`: mir, emu or both")),
    };
    Ok(TestCmd {
        paths,
        engine,
        filter: val("--filter").map(String::from),
        prove: get("--prove").is_some(),
        budgets: val("--budgets").map(String::from),
        params: val("--params").map(String::from),
        format: OutputFormat::parse(get("--json").is_some(), val("--format"))?,
    })
}
