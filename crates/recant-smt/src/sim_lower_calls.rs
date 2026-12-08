//! The call sites of a `lower-sim` block (`crate::sim_lower`): an R-MIR
//! call gives free words and a free outcome, and a core call takes the
//! outcome of an R-MIR call of the same procedure and direction on the same
//! store (the callee's certificate, by induction over call depth). Both
//! sides treat a callee as a function of its store: its words, and with
//! park flags and memory (a program that uses them) its flags and memory.
//! An outcome is whether the callee ends, its stop code, and its end store.

use crate::core_exec::Out;
use crate::core_seg;
use crate::machine::{self, Code, Mem};
use crate::rmir::EncodeError;
use crate::rmir_block::{Called, Calls, Outcome};
use crate::rmir_state::Side;
use crate::smtlib::{Script, Sort, and, eq, ite, not};
use recant_mir::ir::Dir;

/// A store a call is made on: its words, flags and memory's array.
type Args = (Vec<String>, Vec<String>, Option<String>);

/// A call made: its procedure, direction, store, outcome.
type Made = (usize, Dir, Args, Called);

/// The R-MIR block's calls: free words and a free outcome each.
pub(crate) struct Record {
    pub(crate) tag: String,
    /// Each call made.
    pub(crate) made: Vec<Made>,
    pub(crate) inputs: Vec<String>,
}

/// A free outcome on a store like `args`, its names `<tag>_<n>...`: the
/// end flags are free when the store has a memory (a program with park
/// flags and memory), else live; the end memory is free when it has one.
fn fresh(s: &mut Script, inputs: &mut Vec<String>, name: &str, args: &Args) -> Called {
    let mut decl = |n: String, sort| {
        let d = s.declare(&n, sort);
        inputs.push(d.clone());
        d
    };
    let ok = decl(format!("{name}_ok"), Sort::Bool);
    let stop = decl(format!("{name}_stop"), machine::CODE);
    let results = (0..args.0.len())
        .map(|i| decl(format!("{name}_r{i}"), Sort::Bv(32)))
        .collect();
    let parks = match args.2 {
        Some(_) => (0..args.1.len())
            .map(|i| decl(format!("{name}_p{i}"), machine::PARK))
            .collect(),
        None => vec![machine::live(); args.1.len()],
    };
    // an array is not a model value the counterexample reader takes
    let mem = args
        .2
        .as_ref()
        .map(|_| s.declare(&format!("{name}_m"), Sort::Mem));
    Called {
        assert: and(&[not(&ok), eq(&stop, &Code::Assert.lit())]),
        ok,
        results,
        machine: Some(Outcome { stop, parks, mem }),
    }
}

impl Calls for Record {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        (words, parks, side): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let args: Args = (
            words.to_vec(),
            parks.to_vec(),
            side.mem.as_ref().map(|m| m.array.clone()),
        );
        let name = format!("{}_c{}", self.tag, self.made.len());
        let free = fresh(s, &mut self.inputs, &name, &args);
        // a callee is a function of its store: a second call of it on the
        // same store has the first one's outcome
        let c = same_outcome(s, &self.made, (proc, dir, &args), free);
        self.made.push((proc, dir, args, c.clone()));
        Ok(c)
    }
}

/// The core segment's calls: a call of the same procedure in the same
/// direction on the same store as an R-MIR call has its outcome (the
/// callee's certificate); any other has a free outcome. The R-MIR calls
/// are functions of their store too ([`Record`]), so a second call on the
/// store of a first has the same outcome on both sides.
pub(crate) struct Match<'r> {
    pub(crate) tag: String,
    pub(crate) made: &'r [Made],
    pub(crate) inputs: Vec<String>,
}

impl core_seg::Calls for Match<'_> {
    fn call(&mut self, s: &mut Script, uncall: bool, proc: usize, st: &Out) -> core_seg::Called {
        let args: Args = (
            st.store.clone(),
            st.parks.clone(),
            st.mem.as_ref().map(|m| m.array.clone()),
        );
        let name = format!("{}_m{}", self.tag, self.inputs.len());
        let free = fresh(s, &mut self.inputs, &name, &args);
        let dir = match uncall {
            true => Dir::Backward,
            false => Dir::Forward,
        };
        let c = same_outcome(s, self.made, (proc, dir, &args), free);
        let o = c.machine.unwrap_or_else(|| Outcome {
            stop: Code::Assert.lit(),
            parks: st.parks.clone(),
            mem: None,
        });
        core_seg::Called {
            out: Out {
                ok: c.ok,
                stop: o.stop,
                store: c.results,
                parks: o.parks,
                mem: st.mem.as_ref().zip(o.mem).map(|(m, array)| Mem {
                    array,
                    size: m.size.clone(),
                }),
            },
        }
    }
}

/// The outcome of a call of `proc` in direction `dir` on `args`, given the
/// calls already `made`: the outcome of the first of them of the same
/// procedure and direction on an equal store, else `free` (the callee's
/// certificate makes it a function of its store).
fn same_outcome(
    s: &mut Script,
    made: &[Made],
    (proc, dir, args): (usize, Dir, &Args),
    free: Called,
) -> Called {
    let mut c = free;
    let share = args.2.is_some();
    for (p, d, a, m) in made.iter().rev() {
        if *p != proc || *d != dir || a.0.len() != args.0.len() {
            continue;
        }
        let mut all: Vec<String> = a.0.iter().zip(&args.0).map(|(x, y)| eq(x, y)).collect();
        // The flags given to the call. No near miss pins this part: a flag
        // that differs before a call becomes a different flag check after
        // the `uncall` in the inverse block, which the summary does not
        // hide (#323 re-review). The memory part is pinned by
        // `a_call_given_a_different_memory_is_refuted`.
        all.extend(
            (a.1.iter().zip(&args.1))
                .filter(|(x, y)| x != y)
                .map(|(x, y)| eq(x, y)),
        );
        if let (Some(x), Some(y)) = (&a.2, &args.2)
            && x != y
        {
            all.push(eq(x, y));
        }
        let same = match share {
            true => s.define("lsame", Sort::Bool, &and(&all)),
            false => and(&all),
        };
        let mut pick = |tag: &str, sort: Sort, theirs: &String, mine: &String| {
            let t = ite(&same, theirs, mine);
            match share {
                true => s.define(tag, sort, &t),
                false => t,
            }
        };
        let machine = match (&m.machine, &c.machine) {
            (Some(t), Some(o)) => Some(Outcome {
                stop: pick("lstop", machine::CODE, &t.stop, &o.stop),
                parks: t
                    .parks
                    .iter()
                    .zip(&o.parks)
                    .map(|(x, y)| pick("lp", machine::PARK, x, y))
                    .collect(),
                mem: match (&t.mem, &o.mem) {
                    (Some(x), Some(y)) => Some(pick("lm", Sort::Mem, x, y)),
                    _ => o.mem.clone(),
                },
            }),
            _ => c.machine.clone(),
        };
        c = Called {
            ok: pick("lok", Sort::Bool, &m.ok, &c.ok),
            assert: pick("lass", Sort::Bool, &m.assert, &c.assert),
            results: (c.results.iter().zip(&m.results))
                .map(|(mine, theirs)| pick("lr", Sort::Bv(32), theirs, mine))
                .collect(),
            machine,
        };
    }
    c
}
