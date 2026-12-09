//! The calls of an `invert-sim` block and its mirror (`crate::sim_invert`):
//! each call of the first block is cut (free outcome), and a call of the
//! mirror that undoes one of them ends with that call's start, by the
//! callee's claim. In a run with park flags and memory (#332) a call's
//! outcome has its stop code, end flags and end memory too, and an undoing
//! call must be given the first call's end flags and memory as well as
//! its words, and gives back its start flags and memory.

use crate::machine::{self, CODE};
use crate::rmir::EncodeError;
use crate::rmir_block::{Called, Calls, Outcome};
use crate::rmir_state::Side;
use crate::smtlib::{Script, Sort, and, eq, ite, not};
use recant_mir::ir::Dir;

/// One call the first block made: its procedure, direction, words, flags
/// and memory in, and its outcome.
pub(crate) struct Made {
    proc: usize,
    dir: Dir,
    args: Vec<String>,
    parks: Vec<String>,
    mem: Option<String>,
    called: Called,
}

/// A call's free outcome in a run with flags and memory; its words and
/// flags are counterexample inputs, its memory (an array, which the model
/// reader does not read) is not.
pub(crate) fn free_outcome(
    s: &mut Script,
    inputs: &mut Vec<String>,
    name: &str,
    n: usize,
    side: &Side,
) -> Option<Outcome> {
    if !side.machine {
        return None;
    }
    let mut decl = |name: String, sort| {
        let d = s.declare(&name, sort);
        inputs.push(d.clone());
        d
    };
    let stop = decl(format!("{name}_stop"), CODE);
    let parks = (0..n)
        .map(|i| decl(format!("{name}_p{i}"), machine::PARK))
        .collect();
    let mem = side
        .mem
        .as_ref()
        .map(|_| s.declare(&format!("{name}_mem"), Sort::Mem));
    Some(Outcome { stop, parks, mem })
}

/// The calls of the first block: free words and a free `Bool` each.
pub(crate) struct Record {
    pub(crate) tag: String,
    /// Each call made.
    pub(crate) made: Vec<Made>,
    pub(crate) inputs: Vec<String>,
}

impl Calls for Record {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        (args, parks, side): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let n = self.made.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let ok = decl(format!("{}_c{n}_ok", self.tag), Sort::Bool);
        let results = (0..args.len())
            .map(|i| decl(format!("{}_c{n}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let name = format!("{}_c{n}", self.tag);
        let machine = free_outcome(s, &mut self.inputs, &name, args.len(), side);
        let c = Called {
            assert: not(&ok),
            ok,
            results,
            machine,
        };
        self.made.push(Made {
            proc,
            dir,
            args: args.to_vec(),
            parks: parks.to_vec(),
            mem: side.mem.as_ref().map(|m| m.array.clone()),
            called: c.clone(),
        });
        Ok(c)
    }
}

/// The calls of the mirrored block: a call that undoes one of the first
/// block's calls (the same procedure, the other direction, on the words
/// it gave) ends with that call's words in, by the callee's claim; any
/// other call has free words and a free `Bool`.
pub(crate) struct Match<'r> {
    pub(crate) tag: String,
    pub(crate) made: &'r [Made],
    pub(crate) inputs: Vec<String>,
}

impl Calls for Match<'_> {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        (args, parks, side): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let n = self.inputs.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let mut ok = decl(format!("{}_m{n}_ok", self.tag), Sort::Bool);
        let mut results: Vec<String> = (0..args.len())
            .map(|i| decl(format!("{}_m{n}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let name = format!("{}_m{n}", self.tag);
        let mut machine = free_outcome(s, &mut self.inputs, &name, args.len(), side);
        let here = side.mem.as_ref().map(|m| m.array.clone());
        for m in self.made.iter().rev() {
            let c = &m.called;
            if m.proc != proc || m.dir.flip() != dir || m.args.len() != args.len() {
                continue;
            }
            let mut same = vec![c.ok.clone()];
            same.extend(args.iter().zip(&c.results).map(|(x, y)| eq(x, y)));
            let same = if let (Some(o), Some(first)) = (machine.as_mut(), &c.machine) {
                same.extend(parks.iter().zip(&first.parks).map(|(x, y)| eq(x, y)));
                if let (Some(a), Some(b)) = (&here, &first.mem) {
                    same.push(eq(a, b));
                }
                let same = s.define("same", Sort::Bool, &and(&same));
                o.parks = o
                    .parks
                    .iter()
                    .zip(&m.parks)
                    .map(|(r, x)| s.define("mp", machine::PARK, &ite(&same, x, r)))
                    .collect();
                if let (Some(r), Some(x)) = (&o.mem, &m.mem) {
                    o.mem = Some(s.define("mm", Sort::Mem, &ite(&same, x, r)));
                }
                same
            } else {
                and(&same)
            };
            // an undoing call given the first call's end ends (the callee's
            // own invert-sim claim, by induction over depth)
            ok = if machine.is_some() {
                s.define("mok", Sort::Bool, &ite(&same, "true", &ok))
            } else {
                ite(&same, "true", &ok)
            };
            results = results
                .iter()
                .zip(&m.args)
                .map(|(r, x)| {
                    let t = ite(&same, x, r);
                    if machine.is_some() {
                        s.define("mr", Sort::Bv(32), &t)
                    } else {
                        t
                    }
                })
                .collect();
        }
        Ok(Called {
            assert: not(&ok),
            ok,
            results,
            machine,
        })
    }
}
