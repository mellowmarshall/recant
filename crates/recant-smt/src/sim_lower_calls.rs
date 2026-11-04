//! The call sites of a `lower-sim` block (`crate::sim_lower`): an R-MIR
//! call gives free words and a free outcome, and a core call takes the
//! outcome of an R-MIR call of the same procedure and direction on the same
//! words (the callee's certificate, by induction over call depth). Both
//! sides treat a callee as a function of its words.

use crate::core_exec::Out;
use crate::core_seg;
use crate::rmir::EncodeError;
use crate::rmir_block::{Called, Calls};
use crate::smtlib::{Script, Sort, and, eq, ite, not};
use recant_mir::ir::Dir;

/// The R-MIR block's calls: free words and a free outcome each.
pub(crate) struct Record {
    pub(crate) tag: String,
    /// Each call made: its procedure, direction, words in, outcome.
    pub(crate) made: Vec<(usize, Dir, Vec<String>, Called)>,
    pub(crate) inputs: Vec<String>,
}

impl Calls for Record {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        args: &[String],
    ) -> Result<Called, EncodeError> {
        let n = self.made.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let ok = decl(format!("{}_c{n}_ok", self.tag), Sort::Bool);
        let why = decl(format!("{}_c{n}_assert", self.tag), Sort::Bool);
        let results = (0..args.len())
            .map(|i| decl(format!("{}_c{n}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        // a callee is a function of its words: a second call of it on the
        // same words has the first one's outcome
        let fresh = Called {
            assert: and(&[not(&ok), why]),
            ok,
            results,
        };
        let c = same_outcome(&self.made, (proc, dir, args), fresh);
        self.made.push((proc, dir, args.to_vec(), c.clone()));
        Ok(c)
    }
}

/// The core segment's calls: a call of the same procedure in the same
/// direction on the same words as an R-MIR call has its outcome (the
/// callee's certificate); any other has free words and a free outcome.
/// The R-MIR calls are functions of their words too ([`Record`]), so a
/// second call on the words of a first has the same outcome on both sides.
pub(crate) struct Match<'r> {
    pub(crate) tag: String,
    pub(crate) made: &'r [(usize, Dir, Vec<String>, Called)],
    pub(crate) inputs: Vec<String>,
}

impl core_seg::Calls for Match<'_> {
    fn call(
        &mut self,
        s: &mut Script,
        uncall: bool,
        proc: usize,
        args: &[String],
    ) -> core_seg::Called {
        let n = self.inputs.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let ok = decl(format!("{}_m{n}_ok", self.tag), Sort::Bool);
        let assert = decl(format!("{}_m{n}_assert", self.tag), Sort::Bool);
        let results: Vec<String> = (0..args.len())
            .map(|i| decl(format!("{}_m{n}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let dir = match uncall {
            true => Dir::Backward,
            false => Dir::Forward,
        };
        let fresh = Called {
            assert: and(&[not(&ok), assert]),
            ok,
            results,
        };
        let c = same_outcome(self.made, (proc, dir, args), fresh);
        core_seg::Called {
            out: Out {
                assert: c.assert,
                ok: c.ok,
                store: c.results,
            },
        }
    }
}

/// The outcome of a call of `proc` in direction `dir` on `args`, given the
/// calls already `made`: the outcome of the first of them of the same
/// procedure and direction on equal words, else `fresh` (the callee's
/// certificate makes it a function of its words).
fn same_outcome(
    made: &[(usize, Dir, Vec<String>, Called)],
    (proc, dir, args): (usize, Dir, &[String]),
    fresh: Called,
) -> Called {
    let mut c = fresh;
    for (p, d, a, m) in made.iter().rev() {
        if *p != proc || *d != dir || a.len() != args.len() {
            continue;
        }
        let same = and(&a
            .iter()
            .zip(args)
            .map(|(x, y)| eq(x, y))
            .collect::<Vec<_>>());
        c = Called {
            ok: ite(&same, &m.ok, &c.ok),
            assert: ite(&same, &m.assert, &c.assert),
            results: c
                .results
                .iter()
                .zip(&m.results)
                .map(|(mine, theirs)| ite(&same, theirs, mine))
                .collect(),
        };
    }
    c
}
