//! The PISA-T worst case (#394; `recant_backend::worst`) against the
//! Recant-Core model's counts (`recant_core_model`, its public API only):
//! every example's run lines (and this test's own programs), and seeded
//! runs of every lifted program `energy.lock` holds, compiled by the
//! backend and run on the core forward, then backward from the machine it
//! ends with and backward from a seeded store. Each run's retired
//! instructions by the core's EX class (`Events::passes`), its memory
//! accesses, its retired count and its operand reads (`id_reads +
//! wb_uncomputes`, the reads the core prices at `READ_SE` each) are at
//! most `main`'s PISA-T worst case in the run's own direction (#417: a
//! forward bound too low cannot hide behind the backward one), which is
//! at most the larger of the two.
//! The two levels agree: `main` is bounded at PISA-T exactly when it is
//! in R-MIR (the same loop rules), its PISA-T memory accesses are at least
//! its R-MIR memory statements, and a finished forward run of a program
//! with no branch (every target one block, and no statement's code
//! branching over a part) takes the PISA-T worst case exactly
//! (with its `HALT`, which stops the run and is not retired), as it takes
//! the R-MIR one.

use crate::cost::{FIXTURES, root, seeds};
use crate::cost_loops::fixture;
use crate::support::declared;
use recant_backend::worst::{self, Worst};
use recant_backend::{Compiled, Target, compile_mem};
use recant_cli::energy_programs::{Costed, LIFTED, examples, functions, ir, native};
use recant_core_model::pipeline::{Core, Outcome, UnFetch};
use recant_core_model::timing::Timing;
use recant_core_model::uop::Class;
use recant_emu::isa::Instr;
use recant_emu::machine::{Dir, Machine, Trap};
use recant_mir::ir::Dir as RDir;
use recant_mir::wf;

/// The kinds counted: the six EX classes (`Class::index`), a memory
/// access, a retired instruction, an operand read.
const KINDS: usize = 9;

/// An instruction's counts. Its operand reads are the registers ID reads
/// (`Instr::operands`) and the read-only ones WB uncomputes (the core's
/// `Uop::reads`, the same either way: a branch's or come-from's test
/// register, a park's or wake's register, and each plain instruction's
/// sources).
fn weigh(i: Instr) -> [u64; KINDS] {
    let mut w = [0; KINDS];
    w[Class::of(i).index()] = 1;
    w[6] = u64::from(matches!(i, Instr::Exch { .. } | Instr::Mxor { .. }));
    w[7] = 1;
    let uncomputes = match i {
        Instr::Andx { .. } | Instr::Orx { .. } | Instr::Mac { .. } | Instr::Sltux { .. } => 2,
        Instr::Add { .. }
        | Instr::Sub { .. }
        | Instr::Xor { .. }
        | Instr::Sllx { .. }
        | Instr::Srlx { .. }
        | Instr::Cswap { .. }
        | Instr::Exch { .. }
        | Instr::Mxor { .. }
        | Instr::Bnz { .. }
        | Instr::Cbnz { .. }
        | Instr::Bgtz { .. }
        | Instr::Cbgtz { .. }
        | Instr::Park { .. }
        | Instr::Wake { .. }
        | Instr::Parkz { .. }
        | Instr::Wakez { .. }
        | Instr::Out { .. } => 1,
        _ => 0,
    };
    w[8] = i.operands().len() as u64 + uncomputes;
    w
}

/// The counts of the word a run stops on (`worst`'s module doc, The
/// stop): decoded, so ID reads its operands (`Events::count_decode`, a
/// trapped word included), and not retired, so no EX class, memory
/// access, retirement or WB uncompute.
fn stopped(i: Instr) -> [u64; KINDS] {
    let mut w = [0; KINDS];
    w[8] = i.operands().len() as u64;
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
    /// `main`'s worst case forward alone, and backward alone.
    dirs: [Worst<KINDS>; 2],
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
        let all = worst::targets(&p, &c.module, &weigh, &stopped);
        let main = all
            .iter()
            .find(|(t, _)| *t == Target::Main)
            .expect("main")
            .1
            .clone();
        let dirs = [RDir::Forward, RDir::Backward]
            .map(|d| worst::main_in(&p, &c.module, &weigh, &stopped, d));
        for w in &dirs {
            // one direction may be bounded and the other not (step_even)
            assert!(w.is_ok() || main.is_err(), "{}", c.id);
            if let (Ok(w), Ok(m)) = (w, &main) {
                assert!((0..KINDS).all(|k| w[k] <= m[k]), "{}: {w:?} {m:?}", c.id);
            }
        }
        if let ([Ok(f), Ok(b)], Ok(m)) = (&dirs, &main) {
            let both: [u64; KINDS] = std::array::from_fn(|k| f[k].max(b[k]));
            assert_eq!(&both, m, "{}", c.id);
        }
        // no branch: every target one block, and no statement's code skips
        // (a rotation by a run-time amount branches over its stages)
        let branch = |w: &u32| {
            let i = recant_emu::encoding::decode(*w);
            matches!(
                i,
                Instr::Bnz { .. }
                    | Instr::Bgtz { .. }
                    | Instr::Bra { .. }
                    | Instr::Cbnz { .. }
                    | Instr::Cbgtz { .. }
                    | Instr::Cbra { .. }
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
            dirs,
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

    /// Run `m` on the core; check it against the worst case of `main`'s
    /// runs in direction `dir`. The machine it ends with, and its trap.
    fn check(&self, m: Machine, dir: RDir, t: &mut Tally) -> (Machine, Option<Trap>) {
        let own = &self.dirs[usize::from(dir == RDir::Backward)];
        let (n, out) = self.core(m);
        t.runs += 1;
        t.truncated += usize::from(out.trap().is_none());
        if let Ok(w) = own {
            assert!(
                (0..KINDS).all(|k| n[k] <= w[k]),
                "{}: the core counts {n:?} over {w:?} ({:?})",
                self.c.id,
                out.machine().dir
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
        (out.machine().clone(), out.trap())
    }

    /// Run `m` on the core: its counts of each kind, and how it ended.
    fn core(&self, m: Machine) -> ([u64; KINDS], Outcome) {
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
        n[8] = e.id_reads + e.wb_uncomputes;
        (n, core.outcome(0))
    }

    /// Check a run forward from `start`, backward from where it ends, and
    /// backward from `seeded`.
    /// A run backward from a forward run that did not halt starts inside
    /// the code and undoes that run: the forward worst case bounds it.
    fn there_and_back(&self, start: &[u32], seeded: &[u32], t: &mut Tally) {
        let (mut end, trap) = self.check(self.p.load(start, Dir::Forward), RDir::Forward, t);
        let halted = trap == Some(Trap::THalt);
        end.dir = Dir::Backward;
        let back = if halted {
            RDir::Backward
        } else {
            RDir::Forward
        };
        self.check(end, back, t);
        let seeded = self.p.load(seeded, Dir::Backward);
        self.check(seeded, RDir::Backward, t);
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
    /// Each bounded program's R-MIR `fanouts` and PISA-T operand reads.
    reads: Vec<(String, u64, u64)>,
}

impl Tally {
    /// Keep `p`'s two read counts.
    fn reads(&mut self, p: &Pisa) {
        if let (Ok(w), Ok(r)) = (&p.main, &p.c.costs.main)
            && !self.reads.iter().any(|x| x.0 == p.c.id)
        {
            self.reads.push((p.c.id.clone(), r.0[2], w[8]));
        }
    }

    /// The reason `fanouts` has no price per fanout (crates/recant-mir/src/cost.rs):
    /// with `zero_too`, some program reads operands at PISA-T with no
    /// R-MIR fanout; and the reads per fanout of the others span more than
    /// `spread` times.
    fn no_price(&self, zero_too: bool, spread: f64) {
        let zero = self.reads.iter().find(|x| x.1 == 0 && x.2 > 0);
        let ratio = |x: &(String, u64, u64)| x.2 as f64 / x.1 as f64;
        let some = self.reads.iter().filter(|x| x.1 > 0);
        let lo = some.clone().min_by(|a, b| ratio(a).total_cmp(&ratio(b)));
        let hi = some.max_by(|a, b| ratio(a).total_cmp(&ratio(b)));
        eprintln!("operand reads per fanout: none {zero:?}, least {lo:?}, most {hi:?}");
        let (true, Some(lo), Some(hi)) = (zero.is_some() || !zero_too, lo, hi) else {
            panic!("{:?}", self.reads);
        };
        assert!(ratio(hi) > spread * ratio(lo), "{lo:?} {hi:?}");
    }
}

fn check_example_core_runs(step: usize) {
    let (mut t, mut programs) = (Tally::default(), 0);
    let mut seed = seeds(1).into_iter().flatten().cycle();
    let mut ids = examples(root()).expect("the examples");
    ids.extend(FIXTURES.map(String::from));
    for (_, id) in ids
        .iter()
        .enumerate()
        .filter(|(i, _)| step <= 1 || *i == 0 || *i + 1 == ids.len() || i % step == 0)
    {
        let Some(c) = native(id, &root().join(id)).expect("readable") else {
            continue;
        };
        let src = &c.source.as_ref().expect("native").0;
        let n = c.module.vars.len();
        let memory = match c.module.uses_memory() {
            true => declared(&root().join(id), src).expect("it checks").1,
            false => 0,
        };
        for run in recant_ast::runs::runs(src).expect("run lines") {
            let run = run.filled(&c.module.vars, memory).expect("every variable");
            let msize = (run.start.len() - n) as u32;
            let Some(p) = Pisa::new(&c, msize) else {
                continue;
            };
            p.agrees();
            t.reads(&p);
            let seeded: Vec<u32> = run.start.iter().map(|_| seed.next().unwrap_or(0)).collect();
            p.there_and_back(&run.start, &seeded, &mut t);
        }
        programs += 1;
    }
    eprintln!(
        "examples on the core: {programs} programs, {} runs, {} exact, {} truncated",
        t.runs, t.exact, t.truncated
    );
    if step <= 1 {
        t.no_price(true, 4.0);
        assert!(
            // truncated: the loops of step_even and step_moving (and the
            // fixtures' runs from a seeded store), which PISA-T, with no
            // iteration budget, never ends, and the backward runs of rec_down,
            // base_heavy and rec_back_heavy from a seeded k, which PISA-T,
            // with no fuel, nests k deep, and the run lines of sha2 and aes,
            // whose blocks and key expansions are longer than LIMIT
            programs >= 33 && t.runs >= 153 && t.exact >= 12 && t.truncated <= 14,
            "{programs} {t:?}"
        );
    } else {
        assert!(programs >= 5 && t.runs >= 10, "{programs} {t:?}");
    }
}

#[test]
fn pisa_worst_cases_cover_the_core_on_example_run_sample() {
    check_example_core_runs(6);
}

#[test]
#[ignore = "tier2"]
fn tier2_pisa_worst_cases_cover_the_core_on_every_example_run() {
    let _budget = recant_meter_budgets::budget!();
    check_example_core_runs(1);
}

#[test]
#[ignore = "tier2"]
fn tier2_pisa_worst_cases_cover_the_core_on_every_lifted_program() {
    let _budget = recant_meter_budgets::budget!();
    let (mut t, mut programs, mut bounded) = (Tally::default(), 0, 0);
    for (source, name) in LIFTED {
        let text = ir(root(), source, name).expect("rustc emits the IR");
        let Ok(gated) = recant_lift::gate(&text) else {
            continue;
        };
        let funcs = functions(&text, name);
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(funcs.len().max(1));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let per: Vec<(Tally, usize, usize)> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    let next = &next;
                    let funcs = &funcs;
                    let gated = &gated;
                    s.spawn(recant_meter::carry(move || {
                        let (mut lt, mut lp, mut lb) = (Tally::default(), 0usize, 0usize);
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(f) = funcs.get(i) else { break };
                            let Ok(l) = recant_lift::lift_gated(gated, f) else {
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
                            lt.reads(&p);
                            let ints =
                                l.inputs.len() - wrapped.as_ref().map_or(0, |w| w.inputs.len());
                            // a loop's trip counts small, so its runs finish
                            let small = f.contains("loop") || f.contains("rounds");
                            let all: Vec<Vec<u32>> = seeds(ints)
                                .into_iter()
                                .map(|sv| {
                                    sv.into_iter()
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
                                    .map(|j| {
                                        other.get(j % other.len().max(1)).copied().unwrap_or(5)
                                    })
                                    .collect();
                                p.there_and_back(&words, &seeded, &mut lt);
                            }
                            lp += 1;
                            lb += usize::from(p.main.is_ok());
                        }
                        (lt, lp, lb)
                    }))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("lifted core thread"))
                .collect()
        });
        for (lt, lp, lb) in per {
            t.runs += lt.runs;
            t.exact += lt.exact;
            t.truncated += lt.truncated;
            for r in lt.reads {
                if !t.reads.iter().any(|x| x.0 == r.0) {
                    t.reads.push(r);
                }
            }
            programs += lp;
            bounded += lb;
        }
    }
    eprintln!(
        "lifted on the core: {programs} programs, {bounded} bounded; {} runs, {} exact, {} truncated",
        t.runs, t.exact, t.truncated
    );
    // every lifted function reads a fanout: no zero here
    t.no_price(false, 4.0);
    assert!(
        programs >= 85 && bounded >= 85 && t.runs >= 2040 && t.exact >= 500 && t.truncated <= 26,
        "{programs} {bounded} {t:?}"
    );
}

/// The PISA-T worst case's chain form against core runs (#424 review):
/// `main`'s worst case of each kind in a direction is
/// `(A − 1) · T + (M + H)` (`M` main's own code), so with `M + H` below
/// `A − 1 = 2^32 − 1` its quotient by `A − 1` is `T` and its rest
/// `M + H`. A run from `k = j` makes at most `j + 1` activations, so it
/// is within `j · T + (M + H)`, forward, backward and stopped (34 runs on
/// 6 programs). base_heavy meets it exactly in adder and logic
/// instructions and memory accesses at every `j`, both ways (122 adds
/// from `k = 9`), which pins `T` and `M + H` of those kinds.
#[test]
fn pisa_recursion_runs_are_within_the_chain_form() {
    let a1 = (1u64 << 32) - 1;
    let (mut runs, mut met) = (0, 0);
    for (name, starts) in [
        ("base_heavy", &[[0, 0, 0], [3, 0, 0], [9, 0, 0]][..]),
        ("arm_heavy", &[[3, 0, 0], [3, 0, 1], [9, 0, 0]][..]),
        ("rec_back_heavy", &[[0, 0, 1], [3, 0, 0], [3, 0, 1]][..]),
        ("rec_down", &[[0, 0, 0], [3, 0, 0], [9, 0, 0]][..]),
        ("loop_rec", &[[1, 0, 0], [3, 0, 0]][..]),
        ("tail_after", &[[0, 0, 0], [3, 0, 0], [9, 0, 0]][..]),
    ] {
        let c = fixture(name);
        let p = Pisa::new(&c, 0).expect("compiles");
        let n = c.module.vars.len();
        for start in starts {
            let j = u64::from(start[0]);
            for (dir, rdir) in [
                (Dir::Forward, RDir::Forward),
                (Dir::Backward, RDir::Backward),
            ] {
                let w = p.dirs[usize::from(rdir == RDir::Backward)]
                    .clone()
                    .expect("bounded");
                let bound: [u64; KINDS] = std::array::from_fn(|k| {
                    assert!(w[k] % a1 < 1 << 31, "{name}: {w:?}");
                    j * (w[k] / a1) + w[k] % a1
                });
                let got = p.core(p.p.load(&start[..n], dir)).0;
                let at = format!("{name} from {start:?} {dir:?}: {got:?}, bound {bound:?}");
                assert!((0..KINDS).all(|k| got[k] <= bound[k]), "{at}");
                if name == "base_heavy" {
                    assert!([0, 1, 6].iter().all(|k| got[*k] == bound[*k]), "{at}");
                    met += 1;
                }
                runs += 1;
            }
        }
    }
    eprintln!("{runs} runs within the chain form, {met} meet it");
    assert_eq!((runs, met), (34, 6));
}
