//! The PISA-T worst case (#394; `recant_backend::worst`) against the
//! Recant-Core model's counts (`recant_core_model`, its public API only):
//! every example's run lines (and this test's own programs), and seeded
//! runs of every lifted program `energy.lock` holds, compiled by the
//! backend and run on the core forward, then backward from the machine it
//! ends with and backward from a seeded store. Each run's retired
//! instructions by the core's EX class (`Events::passes`), its memory
//! accesses and its retired count are at most `main`'s PISA-T worst case.
//! The two levels agree: `main` is bounded at PISA-T exactly when it is
//! in R-MIR (the same loop rules), its PISA-T memory accesses are at least
//! its R-MIR memory statements, and a finished forward run of a program
//! with no branch (every target one block, and no statement's code
//! branching over a part) takes the PISA-T worst case exactly
//! (with its `HALT`, which stops the run and is not retired), as it takes
//! the R-MIR one.

use crate::cost::{FIXTURES, root, seeds};
use recant_backend::worst::{self, Worst};
use recant_backend::{Compiled, Target, compile_mem};
use recant_cli::energy_programs::{Costed, LIFTED, examples, functions, ir, native};
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::Timing;
use recant_core_model::uop::Class;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Trap};
use recant_mir::wf;

/// The kinds counted: the six EX classes (`Class::index`), a memory
/// access, a retired instruction.
const KINDS: usize = 8;

/// An instruction's counts.
fn weigh(i: Instr) -> [u64; KINDS] {
    let mut w = [0; KINDS];
    w[Class::of(i).index()] = 1;
    w[6] = u64::from(matches!(i, Instr::Exch { .. } | Instr::Mxor { .. }));
    w[7] = 1;
    w
}

/// The step limit of each run.
/// The step limit of each run: a run still going at it (`Core::run`
/// returns with the thread not stopped) is a prefix, checked against the
/// worst case as one, and tallied apart (`Tally::truncated`).
const LIMIT: u64 = 60_000;

/// A compiled program with its PISA-T worst case and its R-MIR one.
struct Pisa<'a> {
    c: &'a Costed,
    p: Compiled,
    main: Worst<KINDS>,
    one_block: bool,
}

impl<'a> Pisa<'a> {
    /// `c` compiled for a data memory of `msize` words.
    fn new(c: &'a Costed, msize: u32) -> Option<Pisa<'a>> {
        let checked = wf::check(&c.module).expect("well formed");
        let p = compile_mem(&checked, msize).ok()?;
        // the blocks' code covers the program, each word once, in order
        let mut at = 0;
        for b in &p.blocks {
            assert_eq!(b.start, at, "{}: {b:?}", c.id);
            at += b.len;
        }
        assert_eq!(at as usize, p.program.machine.prog.len(), "{}", c.id);
        let all = worst::targets(&p, &c.module, &weigh);
        let main = all
            .iter()
            .find(|(t, _)| *t == Target::Main)
            .expect("main")
            .1
            .clone();
        // no branch: every target one block, and no statement's code skips
        // (a rotation by a run-time amount branches over its stages)
        let branch = |w: &u32| {
            let i = recant_emu::encoding::decode(*w);
            matches!(
                i,
                Instr::Bnz { .. } | Instr::Bra { .. } | Instr::Cbnz { .. } | Instr::Cbra { .. }
            )
        };
        let one_block = !p.program.machine.prog.iter().any(branch)
            && all
                .iter()
                .all(|(t, _)| t.code(&c.module).is_some_and(|code| code.blocks.len() == 1));
        Some(Pisa {
            c,
            p,
            main,
            one_block,
        })
    }

    /// The two levels agree on `main` (module doc).
    fn agrees(&self) {
        assert_eq!(
            self.main.is_ok(),
            self.c.costs.main.is_ok(),
            "{}",
            self.c.id
        );
        if let (Ok(w), Ok(r)) = (&self.main, &self.c.costs.main) {
            assert!(w[6] >= r.0[4], "{}: {w:?} {r:?}", self.c.id);
        }
    }

    /// Run `m` on the core; check it against the worst case. The machine
    /// it ends with, and whether it halted with every count the worst
    /// case's.
    fn check(&self, m: Machine, t: &mut Tally) -> Machine {
        let mut core = Core::new(
            Timing::at(10e6).expect("the 10 MHz shape"),
            UnFetch::Carried,
            vec![m],
        );
        core.run(LIMIT, |_, _| {})
            .unwrap_or_else(|v| panic!("{}: {v}", self.c.id));
        let e = &core.events;
        let mut n = [0u64; KINDS];
        n[..6].copy_from_slice(&e.passes);
        n[6] = e.mem_accesses;
        n[7] = e.retired;
        let out = core.outcome(0);
        t.runs += 1;
        t.truncated += usize::from(out.trap().is_none());
        if let Ok(w) = &self.main {
            assert!(
                (0..KINDS).all(|k| n[k] <= w[k]),
                "{}: the core counts {n:?} over {w:?}",
                self.c.id
            );
            let halted = out.trap() == Some(Trap::THalt) && out.machine().dir == Dir::Forward;
            if halted && self.one_block {
                // the HALT stops the run: it is not retired
                let halt = weigh(Instr::Halt);
                let n: [u64; KINDS] = std::array::from_fn(|k| n[k] + halt[k]);
                assert_eq!(&n, w, "{}: one block a target, a halted run", self.c.id);
                t.exact += 1;
            }
        }
        out.machine().clone()
    }

    /// Check a run forward from `start`, backward from where it ends, and
    /// backward from `seeded`.
    fn there_and_back(&self, start: &[u32], seeded: &[u32], t: &mut Tally) {
        let mut end = self.check(self.p.load(start, Dir::Forward), t);
        end.dir = Dir::Backward;
        self.check(end, t);
        self.check(self.p.load(seeded, Dir::Backward), t);
    }
}

/// The runs checked, the ones at the worst case exactly, and the ones cut
/// at the limit.
#[derive(Default, Debug)]
struct Tally {
    runs: usize,
    exact: usize,
    /// Runs that reached [`LIMIT`] and did not stop.
    truncated: usize,
}

#[test]
fn pisa_worst_cases_cover_the_core_on_every_example_run() {
    let _budget = recant_meter::budget!();
    let (mut t, mut programs) = (Tally::default(), 0);
    let mut seed = seeds(1).into_iter().flatten().cycle();
    let mut ids = examples(root()).expect("the examples");
    ids.extend(FIXTURES.map(String::from));
    for id in ids {
        let Some(c) = native(&id, &root().join(&id)).expect("readable") else {
            continue;
        };
        let src = &c.source.as_ref().expect("native").0;
        let n = c.module.vars.len();
        for run in recant_syntax::runs::runs(src).expect("run lines") {
            let msize = (run.start.len() - n) as u32;
            let Some(p) = Pisa::new(&c, msize) else {
                continue;
            };
            p.agrees();
            let seeded: Vec<u32> = run.start.iter().map(|_| seed.next().unwrap_or(0)).collect();
            p.there_and_back(&run.start, &seeded, &mut t);
        }
        programs += 1;
    }
    eprintln!("examples on the core: {programs} programs, {t:?}");
    assert!(
        // truncated: the loops of step_even and step_moving (and the
        // fixtures' runs from a seeded store), which PISA-T, with no
        // iteration budget, never ends
        programs >= 32 && t.runs >= 150 && t.exact >= 12 && t.truncated <= 6,
        "{programs} {t:?}"
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program() {
    let _budget = recant_meter::budget!();
    let (mut t, mut programs, mut bounded) = (Tally::default(), 0, 0);
    for (source, name) in LIFTED {
        let text = ir(root(), source, name).expect("rustc emits the IR");
        for f in functions(&text, name) {
            let Ok(l) = recant_lift::lift(&text, &f) else {
                continue;
            };
            let wrapped = l.memory.clone();
            let module = wrapped
                .as_ref()
                .map_or(l.module.clone(), |w| w.module.clone());
            let c = Costed::new(format!("{source}@{f}"), module, None);
            let msize = wrapped.as_ref().map_or(0, |w| w.msize());
            let Some(p) = Pisa::new(&c, msize) else {
                continue;
            };
            p.agrees();
            let ints = l.inputs.len() - wrapped.as_ref().map_or(0, |w| w.inputs.len());
            // a loop's trip counts small, so its runs finish
            let small = f.contains("loop") || f.contains("rounds");
            let all: Vec<Vec<u32>> = seeds(ints)
                .into_iter()
                .map(|s| {
                    s.into_iter()
                        .map(|w| if small { w & 0x3f } else { w })
                        .collect()
                })
                .collect();
            for (k, args) in all.iter().enumerate() {
                let mut words = match &wrapped {
                    Some(w) => w.store(&l, args),
                    None => l.store(args),
                };
                if let Some(w) = &wrapped {
                    words.extend(args.iter().cycle().take(w.msize() as usize));
                    words.resize(c.module.vars.len() + w.msize() as usize, 7);
                }
                let other = &all[(k + 3) % all.len()];
                let seeded: Vec<u32> = (0..words.len())
                    .map(|i| other.get(i % other.len().max(1)).copied().unwrap_or(5))
                    .collect();
                p.there_and_back(&words, &seeded, &mut t);
            }
            programs += 1;
            bounded += usize::from(p.main.is_ok());
        }
    }
    eprintln!("lifted on the core: {programs} programs, {bounded} bounded; {t:?}");
    assert!(
        programs >= 85 && bounded >= 85 && t.runs >= 2040 && t.exact >= 500 && t.truncated <= 22,
        "{programs} {bounded} {t:?}"
    );
}
