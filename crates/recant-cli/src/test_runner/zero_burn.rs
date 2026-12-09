#![doc = "`recant test --zero-burn`: refuse a file whose checked (or `--opt`) R-MIR burns or unburns."]

use crate::args_test::{TestCmd, TestFormat};
use crate::sarif::{self, SarifResult};
use recant_ast::span::Lines;
use recant_mir::interp::Site;
use recant_mir::ir::{FlagOp, Instr, Module};
use recant_mir::lower::SourceMap;

/// The places a `--zero-burn` failure of the file at `path` goes.
pub(super) struct Sink<'a> {
    pub(super) path: &'a str,
    pub(super) errors: &'a mut Vec<String>,
    pub(super) sarif: &'a mut Vec<SarifResult>,
}

/// Record a `--zero-burn` failure in `out` when `target` has a burn or an
/// unburn in `main` or a procedure. `map` locates the first site in `src`.
pub(super) fn check(
    c: &TestCmd,
    out: Sink<'_>,
    target: &Module,
    map: Option<&SourceMap>,
    src: &str,
) {
    let mut burns = 0;
    let mut names = Vec::new();
    let mut first = None;
    for (index, proc) in std::iter::once(&target.main)
        .chain(&target.procs)
        .enumerate()
    {
        let before = burns;
        for (b, block) in proc.blocks.iter().enumerate() {
            for (k, instr) in block.body.iter().enumerate() {
                if matches!(
                    instr,
                    Instr::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    }
                ) {
                    burns += 1;
                    first.get_or_insert((index.checked_sub(1), Site::Instr(b, k)));
                }
            }
        }
        if burns > before {
            names.push(format!("`{}`", proc.name));
        }
    }
    if burns == 0 {
        return;
    }
    let message = format!(
        "--zero-burn failed: {burns} burn/unburn instruction(s) in {}",
        names.join(", ")
    );
    if c.format == TestFormat::Sarif {
        let line = first
            .zip(map)
            .and_then(|((proc, site), map)| map.at(proc, site))
            .map(|s| Lines::new(src).pos(s.span.start).line);
        out.sarif.push(sarif::test_failure(
            Some(out.path),
            line,
            None,
            message.clone(),
        ));
    }
    out.errors.push(message);
}
