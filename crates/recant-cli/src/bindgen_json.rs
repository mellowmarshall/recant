#![doc = "`recant bindgen` outcomes: binding statistics, the `recant.bindgen.v1` object and the human report."]

use super::{Kernel, args::Args};
use crate::{exit::Exit, stages};
use recant_mir::ir::{FlagOp, Instr, Module};
use recant_syntax::render::string;

#[doc = "What one generated binding holds."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Stats {
    procedures: usize,
    globals: usize,
    records: usize,
    arrays: usize,
    words: usize,
    memory: usize,
    pub(super) consts: usize,
    bytes: usize,
    lines: usize,
}

impl Stats {
    #[doc = "The counts of `kernel` from `m`; the text counts stay 0 until [`Stats::text`]."]
    pub(super) fn of(m: &Module, kernel: &Kernel) -> Self {
        Self {
            procedures: m.procs.len() + 1,
            globals: kernel.layout.globals.len(),
            records: kernel.layout.records.len(),
            arrays: kernel.layout.arrays.len(),
            words: kernel.words.len(),
            memory: kernel.memory.len(),
            ..Self::default()
        }
    }

    #[doc = "Record the size of the generated `text`."]
    pub(super) fn text(&mut self, text: &str) {
        self.bytes = text.len();
        self.lines = text.lines().count();
    }
}

#[doc = "The `burn` sites in `main` and every procedure of `m`."]
pub(super) fn burn_sites(m: &Module) -> u64 {
    std::iter::once(&m.main)
        .chain(&m.procs)
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .filter(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Burn,
                    ..
                }
            )
        })
        .count() as u64
}

#[doc = "How one bindgen run ended."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Generated(String),
    Written,
    UpToDate,
    OutOfDate { line: usize, diff: Option<String> },
    Missing,
    Refused,
}

impl Status {
    fn name(&self) -> &'static str {
        match self {
            Self::Generated(_) => "generated",
            Self::Written => "written",
            Self::UpToDate => "up-to-date",
            Self::OutOfDate { .. } => "out-of-date",
            Self::Missing => "missing",
            Self::Refused => "refused",
        }
    }

    fn ok(&self) -> bool {
        matches!(self, Self::Generated(_) | Self::Written | Self::UpToDate)
    }
}

#[doc = "The canonical name of a `--lang` value."]
fn lang(l: &str) -> &str {
    match l {
        "py" => "python",
        "c++" => "cpp",
        "typescript" => "ts",
        "javascript" => "js",
        l => l,
    }
}

#[doc = "One `recant.bindgen.v1` JSON object, newline-terminated."]
fn json(a: &Args, status: &Status, burn_sites: u64, s: &Stats) -> String {
    let opt = |v: Option<&str>| v.map_or_else(|| "null".to_string(), string);
    let (drift, diff) = match status {
        Status::OutOfDate { line, diff } => (line.to_string(), opt(diff.as_deref())),
        _ => ("null".into(), "null".into()),
    };
    let code = match status {
        Status::Generated(text) => string(text),
        _ => "null".into(),
    };
    format!(
        "{{\"schema\":\"recant.bindgen.v1\",\"ok\":{},\"status\":\"{}\",\"file\":{},\
         \"lang\":\"{}\",\"name\":{},\"opt\":{},\"consts\":{},\"check\":{},\"out\":{},\
         \"written\":{},\"drift_line\":{drift},\"burn_sites\":{burn_sites},\"stats\":{{\
         \"procedures\":{},\"globals\":{},\"records\":{},\"arrays\":{},\"words\":{},\
         \"memory\":{},\"consts\":{},\"bytes\":{},\"lines\":{}}},\"code\":{code},\"diff\":{diff}}}\n",
        status.ok(),
        status.name(),
        string(a.path()),
        lang(&a.lang),
        string(&a.name),
        a.opt,
        a.consts,
        a.check,
        opt(a.out.as_deref()),
        *status == Status::Written,
        s.procedures,
        s.globals,
        s.records,
        s.arrays,
        s.words,
        s.memory,
        s.consts,
        s.bytes,
        s.lines,
    )
}

#[doc = "Print the run's outcome (one JSON object with `--json`) and give its exit."]
pub(super) fn report(a: &Args, status: &Status, burn_sites: u64, s: &Stats) -> Result<Exit, Exit> {
    let out = a.out.as_deref().unwrap_or_default();
    if a.json {
        stages::say(&json(a, status, burn_sites, s))?;
    } else {
        match status {
            Status::Generated(text) => stages::say(text)?,
            Status::Written | Status::UpToDate => {}
            Status::OutOfDate { line, diff } => {
                if let Some(diff) = diff {
                    stages::say(diff)?;
                }
                warn!(
                    "recant: {out}: binding is out of date from line {line} (run without --check to regenerate)"
                );
            }
            Status::Missing => {
                warn!("recant: {out}: binding file is missing (run without --check to generate)")
            }
            Status::Refused => warn!(
                "recant: error: --zero-burn failed: {} contains {burn_sites} burn site(s); {}",
                a.path(),
                match &a.out {
                    Some(out) => format!("{out} was not written"),
                    None => "no binding was generated".into(),
                }
            ),
        }
    }
    Ok(match status.ok() {
        true => Exit::Ok,
        false => Exit::Diagnostics,
    })
}
