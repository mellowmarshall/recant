//! The golden-vector gate of `recant harness` (`crate::harness`): the
//! task's vectors, read from their own file with `recant_ast::runs` (so
//! a candidate cannot pass by changing its own `// run:` lines), each run
//! on the candidate four ways: forward and backward, on the R-MIR
//! interpreter (`recant_mir::interp`, with the vector's fuel and budget)
//! and on the compiled program on the PISA-T emulator (`recant_backend`,
//! `recant_emu`, with a data memory of the vector's memory words and the
//! default step limit). Forward from START must give the vector's store
//! exactly; backward from that store must give START exactly, or, for a
//! vector `with horizon`, stop with `SHorizon`.
//!
//! **Input rules.** A vector file with no run line, a line that does not
//! read, or a vector that states `stop REASON` is a usage error: a golden
//! vector states its end store. A vector whose store does not fit the
//! candidate's variables is a failed vector, not a usage error: the task's
//! layout is part of what the candidate must meet.

use crate::exit::Exit;
use crate::stages::{self, emulated, fail, result, uses_memory};
use recant_ast::runs::{Outcome, Run};
use recant_backend::compile_mem;
use recant_emu::machine::Dir as EmuDir;
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::interp::run as interp;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::Checked;
use recant_syntax::render::string;

/// The first vector that fails, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// The vector, from 1, in file order.
    pub vector: usize,
    /// `r-mir`, `pisa-t`, or `store` (the store does not fit).
    pub engine: &'static str,
    /// `forward` or `backward`.
    pub direction: &'static str,
    /// What the vector states, as a run line writes it.
    pub want: String,
    /// What the candidate gave.
    pub got: String,
}

/// The verdict of the vector gate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vectors {
    /// The vector file.
    pub file: String,
    /// Its vectors.
    pub vector_count: usize,
    /// Those that pass all four runs.
    pub passed: usize,
    /// Those that fail one.
    pub failed: usize,
    /// The first failure; `None` when every vector passes.
    pub mismatch: Option<Mismatch>,
}

impl Vectors {
    /// Does every vector pass?
    pub fn ok(&self) -> bool {
        self.failed == 0 && self.vector_count > 0
    }

    /// As one JSON object.
    pub fn json(&self) -> String {
        let mismatch = self.mismatch.as_ref().map_or("null".to_string(), |m| {
            format!(
                "{{\"vector\":{},\"engine\":{},\"direction\":{},\"want\":{},\"got\":{}}}",
                m.vector,
                string(m.engine),
                string(m.direction),
                string(&m.want),
                string(&m.got)
            )
        });
        format!(
            "{{\"file\":{},\"vector_count\":{},\"passed\":{},\"failed\":{},\"mismatch\":{mismatch}}}",
            string(&self.file),
            self.vector_count,
            self.passed,
            self.failed
        )
    }
}

fn validate(file: &str, lines: Vec<Run>) -> Result<Vec<Run>, Exit> {
    if lines.is_empty() {
        return Err(fail(
            Exit::Usage,
            format!("{file}: no vector: write `// run: START -> STORE` lines"),
        ));
    }
    if let Some(i) = lines
        .iter()
        .position(|r| matches!(r.want, Outcome::Stop(_)))
    {
        return Err(fail(
            Exit::Usage,
            format!(
                "{file}: vector {} states a stop: a golden vector states its end store",
                i + 1
            ),
        ));
    }
    Ok(lines)
}

/// Flat golden vectors read without a candidate layout.
pub fn parse_flat(file: &str, text: &str) -> Result<Vec<Run>, Exit> {
    let lines =
        recant_ast::runs::runs(text).map_err(|e| fail(Exit::Usage, format!("{file}: {e}")))?;
    validate(file, lines)
}

/// Named golden vectors resolved against the candidate program's host layout.
pub fn parse_named(
    file: &str,
    text: &str,
    candidate: &str,
    candidate_src: &str,
    m: &Module,
) -> Result<Vec<Run>, Exit> {
    let names = crate::named_runs::Names::new(candidate, candidate_src, m)
        .map_err(|e| fail(Exit::Usage, format!("{file}: {e}")))?;
    let lines = crate::named_runs::runs_with_names(text, &names)
        .map_err(|e| fail(Exit::Usage, format!("{file}: {e}")))?;
    validate(file, lines)
}

#[doc = "Validate named golden vector syntax before reading the candidate source."]
pub(crate) fn check_named_syntax(file: &str, text: &str) -> Result<(), Exit> {
    let lines = crate::named_runs::check_runs_syntax(text)
        .map_err(|e| fail(Exit::Usage, format!("{file}: {e}")))?;
    validate(file, lines)?;
    Ok(())
}

#[doc = "Named golden vectors resolved against a host layout already captured during compilation."]
pub(crate) fn parse_named_with_layout(
    file: &str,
    text: &str,
    layout: recant_syntax::host_layout::Layout,
    m: &Module,
) -> Result<Vec<Run>, Exit> {
    let names = crate::named_runs::Names::from_layout(layout, m);
    let lines = crate::named_runs::runs_with_names(text, &names)
        .map_err(|e| fail(Exit::Usage, format!("{file}: {e}")))?;
    validate(file, lines)
}

/// Run every vector of `lines` on the checked candidate `m`.
pub fn gate(file: &str, m: &Module, lines: &[Run]) -> Result<Vectors, Exit> {
    let mut out = Vectors {
        file: file.to_string(),
        vector_count: lines.len(),
        passed: 0,
        failed: 0,
        mismatch: None,
    };
    stages::checked(m, |c| {
        for (i, r) in lines.iter().enumerate() {
            match one(c, m, r) {
                None => out.passed += 1,
                Some((engine, direction, want, got)) => {
                    out.failed += 1;
                    out.mismatch.get_or_insert(Mismatch {
                        vector: i + 1,
                        engine,
                        direction,
                        want,
                        got,
                    });
                }
            }
        }
        Ok(())
    })?;
    Ok(out)
}

/// A failed run: its engine, its direction, the wanted and the given result.
type Miss = (&'static str, &'static str, String, String);

/// The first of the four runs of the vector `r` that misses, if any.
fn one(c: &Checked, m: &Module, r: &Run) -> Option<Miss> {
    let n = m.vars.len();
    let Outcome::Ok(end) = &r.want else {
        return Some(("store", "forward", r.want.to_string(), "a stop".into()));
    };
    let fits = |s: &[u32]| s.len() == n || (s.len() > n && uses_memory(m));
    if !fits(&r.start) || end.len() != r.start.len() {
        let got = format!("{} variables ({})", n, m.vars.join(" "));
        let want = format!("{} start and {} end words", r.start.len(), end.len());
        return Some(("store", "forward", want, got));
    }
    let fwd = r.want.to_string();
    let back = match r.horizon {
        true => Outcome::Stop("SHorizon".into()).to_string(),
        false => Outcome::Ok(r.start.clone()).to_string(),
    };
    let mir = |dir, from: &[u32]| result(interp(c, dir, r.fuel, r.budget, from)).0;
    let check = |engine, direction, want: &str, got: String| {
        (got != want).then(|| (engine, direction, want.to_string(), got))
    };
    let missed = check("r-mir", "forward", &fwd, mir(Dir::Forward, &r.start))
        .or_else(|| check("r-mir", "backward", &back, mir(Dir::Backward, end)));
    if missed.is_some() {
        return missed;
    }
    let msize = u32::try_from(r.start.len() - n).unwrap_or(u32::MAX);
    let b = match compile_mem(c, msize) {
        Ok(b) => b,
        Err(e) => return Some(("pisa-t", "forward", fwd, format!("no build: {e}"))),
    };
    let emu = |dir, from: &[u32]| {
        let out = b.run(b.load(from, dir), DEFAULT_STEPS);
        emulated(&b, out, DEFAULT_STEPS).0
    };
    check("pisa-t", "forward", &fwd, emu(EmuDir::Forward, &r.start))
        .or_else(|| check("pisa-t", "backward", &back, emu(EmuDir::Backward, end)))
}
