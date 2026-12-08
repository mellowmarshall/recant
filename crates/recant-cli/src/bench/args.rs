use crate::args::Engine;
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, store, word, words};
use recant_emu::step::DEFAULT_STEPS;

#[doc = "The usage line of `recant bench`."]
pub const USAGE: &str =
    "  recant bench FILE.rc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--engine mir|emu|both]
                      [--iterations N] [--warmup N] [--fuel N] [--budget N] [--steps N]
                      [--opt | --compare-opt] [--round-trip] [--json | --markdown]
";

#[doc = "The flags of `recant bench`; a trailing `=` takes a value."]
pub const FLAGS: &[&str] = &[
    "--store=",
    "--set=",
    "--input=",
    "--engine=",
    "--iterations=",
    "--warmup=",
    "--fuel=",
    "--budget=",
    "--steps=",
    "--opt",
    "--compare-opt",
    "--round-trip",
    "--json",
    "--markdown",
];

#[doc = "Which optimizer variants run."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variants {
    #[doc = "The program as written."]
    Baseline,
    #[doc = "The optimized program only."]
    Opt,
    #[doc = "Both, with their results compared."]
    Compare,
}

#[doc = "The report format."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    #[doc = "Aligned text."]
    Human,
    #[doc = "`recant.bench.v1` JSON."]
    Json,
    #[doc = "GitHub Flavored Markdown tables."]
    Markdown,
}

#[doc = "The bench command's program, run options, iteration counts and report form."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    #[doc = "The file."]
    pub file: String,
    #[doc = "The start store; `None` is all 0."]
    pub store: Option<Vec<u32>>,
    #[doc = "Named `--set PATH=VALUE` start values."]
    pub sets: Vec<(String, String)>,
    #[doc = "Input words in stream order."]
    pub input: Vec<u32>,
    #[doc = "The engines, in report order."]
    pub engines: Vec<Engine>,
    #[doc = "Timed iterations (at least 1)."]
    pub iterations: u32,
    #[doc = "Untimed iterations before the timed ones."]
    pub warmup: u32,
    #[doc = "R-MIR fuel."]
    pub fuel: u32,
    #[doc = "R-MIR iteration budget."]
    pub budget: u32,
    #[doc = "Emulator step limit."]
    pub steps: u64,
    #[doc = "The optimizer variants."]
    pub variants: Variants,
    #[doc = "Run backward after forward and require the start store back."]
    pub round_trip: bool,
    #[doc = "The report format."]
    pub format: Format,
}

impl Args {
    #[doc = "The engine selection as the command line names it."]
    pub fn engine_name(&self) -> &'static str {
        match self.engines.as_slice() {
            [Engine::Mir] => "mir",
            [Engine::Emu] => "emu",
            _ => "both",
        }
    }

    #[doc = "`forward` or `round-trip`."]
    pub fn mode(&self) -> &'static str {
        match self.round_trip {
            true => "round-trip",
            false => "forward",
        }
    }
}

pub(crate) fn parse<'a>(
    file: String,
    sets: Vec<(String, String)>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<Args, String> {
    let on = |f: &str| get(f).is_some();
    let val = |f: &str| get(f).flatten();
    if on("--opt") && on("--compare-opt") {
        return Err("--opt and --compare-opt cannot be combined".into());
    }
    if on("--json") && on("--markdown") {
        return Err("--json and --markdown cannot be combined".into());
    }
    let engines = match val("--engine") {
        None | Some("mir") => vec![Engine::Mir],
        Some("emu") => vec![Engine::Emu],
        Some("both") => vec![Engine::Mir, Engine::Emu],
        Some(e) => return Err(format!("unknown engine `{e}`: mir, emu or both")),
    };
    let num = |f: &str, d: u32| val(f).map_or(Ok(d), |v| word(v).map_err(|e| format!("{f}: {e}")));
    let iterations = num("--iterations", 20)?;
    if iterations == 0 {
        return Err("--iterations: at least 1 timed iteration".into());
    }
    Ok(Args {
        file,
        store: val("--store")
            .map(|s| store(s).map_err(|e| format!("--store: {e}")))
            .transpose()?,
        sets,
        input: words(val("--input").unwrap_or_default()).map_err(|e| format!("--input: {e}"))?,
        engines,
        iterations,
        warmup: num("--warmup", 3)?,
        fuel: num("--fuel", DEFAULT_FUEL)?,
        budget: num("--budget", DEFAULT_BUDGET)?,
        steps: val("--steps").map_or(Ok(DEFAULT_STEPS), |v| {
            word(v).map(u64::from).map_err(|e| format!("--steps: {e}"))
        })?,
        variants: match (on("--opt"), on("--compare-opt")) {
            (true, _) => Variants::Opt,
            (_, true) => Variants::Compare,
            _ => Variants::Baseline,
        },
        round_trip: on("--round-trip"),
        format: match (on("--json"), on("--markdown")) {
            (true, _) => Format::Json,
            (_, true) => Format::Markdown,
            _ => Format::Human,
        },
    })
}
