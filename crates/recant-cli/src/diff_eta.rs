//! The differential suite's η report (#53, `recant-diff-eta`): every
//! algorithm of the two differential suites, lifted from real compiler
//! RV32IM LLVM IR, compiled to PISA-T, run forward and backward on the
//! R-MIR interpreter and the emulator on its native golden calls, counted
//! by class (`crate::profile`) and priced under the stage-2 energy model
//! (`recant_energy`, [`crate::diff_eta_price`]).
//!
//! **The suites,** each a committed IR file and a committed table of
//! native results ([`SUITES`]):
//! - `rust`: the 60 functions of `crates/recant-lift-suite` (no_std
//!   Rust), from rustc's RV32IM IR (`recant-lift-kernels/ir32/suite.ll`,
//!   `recant-ir32`); their calls are the published vectors' and the
//!   sweep's edge tuples, with native code's results
//!   (`recant-lift/tests/data/suite_golden.tsv`, pinned to native code by
//!   `recant-lift/tests/lift/suite_golden.rs`).
//! - `kernels`, `arrays`, `structs`, `tables`, `loops`: the C99 kernels of
//!   `recant-lift/tests/data/clang_c99/`, from clang's RV32IM IR
//!   (`recant-clang-ir`), with the compiled C's results (`*_golden.tsv`;
//!   the `tables` memory column is the parameter arrays' words alone, the
//!   lift placing its constant tables and zeroed locals, as `recant
//!   profile --store` reads them).
//!
//! An algorithm the lifter refuses is a row with the lifter's reason and
//! no figure. The table names every algorithm once, in suite order.

use recant_lift::clang_golden::parse_hex_words;
use recant_lift::clang_golden_rows::parse_golden;

/// The source language of a suite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    /// no_std Rust, compiled by rustc.
    Rust,
    /// C99, compiled by clang.
    C99,
}

impl Lang {
    /// Its name in the report.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "no_std Rust",
            Lang::C99 => "C99",
        }
    }
}

/// How a suite's golden table reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `path, source, args, want`: the Rust suite's table.
    Rust,
    /// `name, args, want`: scalar C99 kernels.
    Scalar,
    /// `name, args, mem, rets, stored`: C99 kernels with data memory,
    /// `mem` the whole data memory.
    Memory,
    /// As [`Form::Memory`], `mem` the parameter arrays' words alone (the
    /// lift places them, its constant tables and its zeroed locals).
    Params,
}

/// One differential suite: its IR and golden table, as committed.
pub struct Suite {
    /// Its name.
    pub name: &'static str,
    /// Its language.
    pub lang: Lang,
    /// The IR file, from the repository's root.
    pub file: &'static str,
    /// The IR text.
    pub ir: &'static str,
    /// The golden table's text.
    pub golden: &'static str,
    /// How the table reads.
    pub form: Form,
}

/// The C99 suite named `n` with IR `ir` and golden table `golden`.
macro_rules! c99 {
    ($n:literal, $form:expr) => {
        Suite {
            name: $n,
            lang: Lang::C99,
            file: concat!("crates/recant-lift/tests/data/clang_c99/", $n, "_rv32im.ll"),
            ir: include_str!(concat!(
                "../../recant-lift/tests/data/clang_c99/",
                $n,
                "_rv32im.ll"
            )),
            golden: include_str!(concat!(
                "../../recant-lift/tests/data/clang_c99/",
                $n,
                "_golden.tsv"
            )),
            form: $form,
        }
    };
}

/// Every differential suite, Rust first.
pub const SUITES: [Suite; 6] = [
    Suite {
        name: "rust",
        lang: Lang::Rust,
        file: "crates/recant-lift-kernels/ir32/suite.ll",
        ir: include_str!("../../recant-lift-kernels/ir32/suite.ll"),
        golden: include_str!("../../recant-lift/tests/data/suite_golden.tsv"),
        form: Form::Rust,
    },
    c99!("kernels", Form::Scalar),
    c99!("arrays", Form::Memory),
    c99!("structs", Form::Memory),
    c99!("tables", Form::Params),
    c99!("loops", Form::Memory),
];

/// Where a call's inputs come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// A call of a published vector (an RFC, OEIS, a reference output).
    Published,
    /// An edge tuple of the Rust suite's sweep.
    Edge,
    /// A row of a C99 golden table (the compiled C's result).
    Golden,
}

impl Source {
    /// Its name in the tables.
    pub fn name(self) -> &'static str {
        match self {
            Source::Published => "published",
            Source::Edge => "edge",
            Source::Golden => "golden",
        }
    }
}

/// One golden call: where it comes from, the scalar arguments, the data
/// memory words, the scalar results, and the stored words (the last two
/// as the table states them; scalar functions have one result and no
/// memory).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// Where its inputs come from.
    pub source: Source,
    /// The scalar arguments.
    pub args: Vec<u32>,
    /// The data memory at entry.
    pub mem: Vec<u32>,
    /// The scalar results.
    pub rets: Vec<u32>,
    /// The words stored to memory, in the lift's order.
    pub stored: Vec<u32>,
}

/// One algorithm of a suite and its golden calls, in table order.
pub struct Entry {
    /// Its suite.
    pub suite: &'static Suite,
    /// Its name: a Rust path or a C function.
    pub name: String,
    /// Its calls.
    pub calls: Vec<Call>,
}

/// The calls of `golden`, read as `form` says.
fn calls(form: Form, golden: &str) -> Result<Vec<(String, Call)>, String> {
    let words = |s: &str| parse_hex_words(s);
    let one = |s: &str| -> Result<u32, String> {
        u32::from_str_radix(s, 16).map_err(|e| format!("`{s}`: {e}"))
    };
    let lines = golden
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
    match form {
        Form::Memory | Form::Params => Ok(parse_golden(golden)?
            .into_iter()
            .map(|(n, args, mem, rets, stored)| {
                let source = Source::Golden;
                (
                    n,
                    Call {
                        source,
                        args,
                        mem,
                        rets,
                        stored,
                    },
                )
            })
            .collect()),
        Form::Rust | Form::Scalar => lines
            .map(|line| {
                let cols: Vec<&str> = line.split('\t').collect();
                let (name, source, args, want) = match (form, cols.as_slice()) {
                    (Form::Rust, [n, "published", a, w]) => (n, Source::Published, a, w),
                    (Form::Rust, [n, "edge", a, w]) => (n, Source::Edge, a, w),
                    (Form::Scalar, [n, a, w]) => (n, Source::Golden, a, w),
                    _ => return Err(format!("a golden row that does not read: `{line}`")),
                };
                let call = Call {
                    source,
                    args: words(args)?,
                    mem: Vec::new(),
                    rets: vec![one(want)?],
                    stored: Vec::new(),
                };
                Ok((name.to_string(), call))
            })
            .collect(),
    }
}

/// Every algorithm of `suites`, each with its calls, in the order its
/// suite's table first names it.
pub fn entries(suites: &'static [Suite]) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = Vec::new();
    for s in suites {
        let first = out.len();
        let rows = calls(s.form, s.golden).map_err(|e| format!("{}: {e}", s.name))?;
        for (name, call) in rows {
            match out[first..].iter_mut().find(|e| e.name == name) {
                Some(e) => e.calls.push(call),
                None => out.push(Entry {
                    suite: s,
                    name,
                    calls: vec![call],
                }),
            }
        }
    }
    Ok(out)
}
