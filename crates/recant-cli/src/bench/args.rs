use crate::args::Engine;
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, store, word, words};
use recant_emu::step::DEFAULT_STEPS;

#[doc = "The usage line of `recant bench`."]
pub const USAGE: &str =
    "  recant bench FILE.rc [--store W,W,... | --set PATH=VALUE ...] [--input W,W,...] [--engine mir|emu|both|native]
                      [--against REF.c] [--iterations N] [--warmup N] [--fuel N] [--budget N] [--steps N]
                      [--opt | --compare-opt] [--round-trip] [--zero-burn] [--json | --markdown]
                      [--save-baseline FILE] [--baseline FILE [--fail-on-regression] [--max-regression-pct PCT]]
                      [--stdin-filepath PATH] (input: FILE.rc|-)
";

#[doc = "The flags of `recant bench`; a trailing `=` takes a value."]
pub const FLAGS: &[&str] = &[
    "--store=",
    "--set=",
    "--input=",
    "--engine=",
    "--against=",
    "--iterations=",
    "--warmup=",
    "--fuel=",
    "--budget=",
    "--steps=",
    "--opt",
    "--compare-opt",
    "--round-trip",
    "--zero-burn",
    "--json",
    "--markdown",
    "--save-baseline=",
    "--baseline=",
    "--fail-on-regression",
    "--max-regression-pct=",
    "--stdin-filepath=",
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

#[doc = "A finite, non-negative regression threshold in percent."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pct(pub f64);

impl Eq for Pct {}

#[doc = "The bench command's program, run options, iteration counts and report form."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    #[doc = "The file; empty when reading standard input."]
    pub file: String,
    #[doc = "Read the one source from standard input (`-`)."]
    pub stdin: bool,
    #[doc = "The name of standard input in diagnostics, refusals, reports, JSON, and import/project lookup."]
    pub stdin_filepath: Option<String>,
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
    #[doc = "Refuse a module with a burn or unburn before any run."]
    pub zero_burn: bool,
    #[doc = "The report format."]
    pub format: Format,
    #[doc = "Write the `recant.bench.v1` snapshot of this run here."]
    pub save_baseline: Option<String>,
    #[doc = "Compare this run with the snapshot here."]
    pub baseline: Option<String>,
    #[doc = "Fail when a deterministic count regresses past this threshold."]
    pub fail_on_regression: Option<Pct>,
    #[doc = "The C reference a native bench is timed against (`--against`)."]
    pub against: Option<String>,
}

impl Args {
    #[doc = "The input's display name: `file`, or for standard input `--stdin-filepath`, else `-`."]
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }

    #[doc = "The engine selection as the command line names it."]
    pub fn engine_name(&self) -> &'static str {
        match self.engines.as_slice() {
            [Engine::Mir] => "mir",
            [Engine::Emu] => "emu",
            [Engine::Native] => "native",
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

pub(crate) fn is_flag_token(token: &str) -> bool {
    matches!(token, "--" | "-h" | "--help")
        || FLAGS.iter().any(|f| f.trim_end_matches('=') == token)
}

pub(crate) fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    sets: Vec<(String, String)>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<Args, String> {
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
            "stdin `-` and the file `{file}` together: `bench` takes one input"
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
    let file = files.pop().unwrap_or_default();
    for (path, _) in &sets {
        crate::named_store::parse_path(path).map_err(|e| format!("--set `{path}`: {e}"))?;
    }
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
        Some("native") => vec![Engine::Native],
        Some(e) => return Err(format!("unknown engine `{e}`: mir, emu, both or native")),
    };
    let native = engines == [Engine::Native];
    if native {
        let mir_emu = [
            "--fuel",
            "--budget",
            "--steps",
            "--compare-opt",
            "--round-trip",
            "--markdown",
            "--save-baseline",
            "--baseline",
            "--fail-on-regression",
            "--max-regression-pct",
        ];
        if let Some(f) = mir_emu.iter().find(|f| on(f)) {
            return Err(format!("`{f}` is not for --engine native"));
        }
    } else if on("--against") {
        return Err("`--against` requires --engine native".into());
    }
    let against = match val("--against") {
        Some("") => return Err("--against: an empty file name".into()),
        v => v.map(String::from),
    };
    let num = |f: &str, d: u32| val(f).map_or(Ok(d), |v| word(v).map_err(|e| format!("{f}: {e}")));
    let path = |f: &str| match val(f) {
        Some("") => Err(format!("{f}: an empty file name")),
        v => Ok(v.map(String::from)),
    };
    let baseline = path("--baseline")?;
    let save_baseline = path("--save-baseline")?;
    let guarded_input = if stdin {
        stdin_filepath
    } else {
        Some(file.as_str())
    };
    if let (Some(s), Some(input)) = (&save_baseline, guarded_input)
        && crate::args_path::same_file(s, input)
    {
        return Err(format!("`--save-baseline {s}` would overwrite the input"));
    }
    let fail_on_regression = match (on("--fail-on-regression"), val("--max-regression-pct")) {
        (_, Some(v)) => Some(pct(v)?),
        (true, None) => Some(Pct(0.0)),
        (false, None) => None,
    };
    if fail_on_regression.is_some() && baseline.is_none() {
        return Err("--fail-on-regression and --max-regression-pct require --baseline".into());
    }
    let iterations = num("--iterations", 20)?;
    if iterations == 0 {
        return Err("--iterations: at least 1 timed iteration".into());
    }
    Ok(Args {
        file,
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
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
        zero_burn: on("--zero-burn"),
        format: match (on("--json"), on("--markdown")) {
            (true, _) => Format::Json,
            (_, true) => Format::Markdown,
            _ => Format::Human,
        },
        save_baseline,
        baseline,
        fail_on_regression,
        against,
    })
}

fn pct(v: &str) -> Result<Pct, String> {
    match v.parse::<f64>() {
        Ok(p) if p.is_finite() && p >= 0.0 => Ok(Pct(p.abs())),
        _ => Err(format!(
            "--max-regression-pct: `{v}` is not a finite percentage of at least 0"
        )),
    }
}
