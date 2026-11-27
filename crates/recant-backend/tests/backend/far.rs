//! Long branches (crate README, Long branches), on the emulator against
//! R-MIR: each conditional pair (a `BNZ` forward and backward, a `CBNZ`
//! forward and backward) at its field's exact limit stays near; one
//! instruction more takes the far form, which runs as R-MIR both ways,
//! stops a false assertion on the condition register's `CBNZ` (forward)
//! or `BNZ` (backward), and traps when a far offset is wrong.

use recant_backend::exec::Outcome;
use recant_backend::{Compiled, compile};
use recant_emu::encoding::{decode, encode};
use recant_emu::isa::{Instr, Off26};
use recant_emu::machine::{Dir as EmuDir, Trap};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};

/// The step limit of an emulator run.
const LIMIT: u64 = 1_000_000;

/// `n` copies of the statement `s`, separated by `;`.
fn fill(n: usize, s: &str) -> String {
    vec![s; n].join(";\n  ")
}

/// Exactly `n` instructions using dense `y ^= ... * 0` (leaving `y`
/// unchanged) plus trailing `y += 1` (not used on tests requiring `y==0`).
fn dense_noop(n: usize) -> String {
    let big =
        "y ^= ((x ^ 1) + (x ^ 2) + (x ^ 3) + (x ^ 4) + (x ^ 5) + (x ^ 6) + (x ^ 7) + (x ^ 8)) * 0";
    let base = compile(
        &wf::check(
            &lower(&recant_syntax::parse("x y\nprocedure main\n  skip\n").unwrap()).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let one = compile(
        &wf::check(
            &lower(&recant_syntax::parse(&format!("x y\nprocedure main\n  {big}\n")).unwrap())
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let stride = one.program.machine.prog.len() - base.program.machine.prog.len();
    let mut parts = vec![big; n / stride];
    parts.extend(std::iter::repeat_n("y += 1", n % stride));
    if parts.is_empty() {
        "skip".to_string()
    } else {
        parts.join(";\n  ")
    }
}

/// One conditional pair at the end of its reach: the program with `n`
/// filler statements, an edit of its lowered module, the pair's extreme
/// offset in a program, its limit, and stores that run through it.
struct Kind {
    what: &'static str,
    src: fn(usize) -> String,
    edit: fn(&mut Module),
    offset: fn(&Compiled) -> i64,
    limit: i64,
    /// The start stores of the runs through the pair (the first one takes
    /// the label that becomes far).
    starts: fn(usize) -> Vec<Vec<u32>>,
}

/// The offsets of the `BNZ` (`come` false) or `CBNZ` (`come` true)
/// instructions of `c`.
fn offsets(c: &Compiled, come: bool) -> Vec<i64> {
    let words = c.program.machine.prog.iter().map(|w| decode(*w));
    let offs = words.filter_map(|i| match (i, come) {
        (Instr::Bnz { off, .. }, false) | (Instr::Cbnz { off, .. }, true) => {
            Some(i64::from(off as i16))
        }
        _ => None,
    });
    offs.collect()
}

fn max(v: Vec<i64>) -> i64 {
    v.into_iter().max().unwrap_or(0)
}

fn min(v: Vec<i64>) -> i64 {
    v.into_iter().min().unwrap_or(0)
}

/// The four pairs. The forward `BNZ` jumps over a long `then` arm; the
/// backward one is a loop exit with the code after the loop laid out
/// before it (block order is layout only); the forward `CBNZ` is an `if`
/// join reached over a long `else` arm; the backward one is a loop top
/// reached by its back edge over a long body.
fn kinds() -> [Kind; 4] {
    [
        Kind {
            what: "forward BNZ",
            src: |n| {
                format!(
                    "x y\nprocedure main\n  if x == 0 then {} else skip fi y == {n}\n",
                    fill(n, "y += 1")
                )
            },
            edit: |_| {},
            offset: |c| max(offsets(c, false)),
            limit: 32767,
            starts: |_| vec![vec![1, 0], vec![0, 0]],
        },
        Kind {
            what: "backward BNZ",
            src: |n| {
                format!(
                    "i x\nprocedure main\n  from i == 0 do i += 1; {} loop skip until i == 2\n",
                    fill(n, "x += 1")
                )
            },
            edit: |m| {
                let after = m.main.blocks.pop().expect("the block after the loop");
                m.main.blocks.insert(1, after);
            },
            offset: |c| min(offsets(c, false)),
            limit: -32768,
            starts: |_| vec![vec![0, 0]],
        },
        Kind {
            what: "forward CBNZ",
            src: |n| {
                format!(
                    "x y\nprocedure main\n  if x == 0 then skip else skip fi x == 0;\n  if x == 0 then skip else {} fi y == 0\n",
                    fill(n, "y += 1")
                )
            },
            // Move the first `if`'s `then` arm between the second `if`'s fork
            // and `then` arm (block order is layout only) so the second `if`
            // keeps `else` inline before `join` and `then -> join` is a
            // forward `CBNZ` over the `else` fillers (#692).
            edit: |m| {
                let first_then = m.main.blocks.remove(1);
                m.main.blocks.insert(3, first_then);
            },
            offset: |c| max(offsets(c, true)),
            limit: 32767,
            starts: |_| vec![vec![0, 0], vec![1, 0]],
        },
        Kind {
            what: "backward CBNZ",
            src: |n| {
                format!(
                    "i x\nprocedure main\n  from i == 0 do {} loop i += 1 until i == 2\n",
                    fill(n, "x += 1")
                )
            },
            edit: |_| {},
            offset: |c| min(offsets(c, true)),
            limit: -32768,
            starts: |_| vec![vec![0, 0]],
        },
    ]
}

/// The lowered module and compiled program of `k` with `n` fillers.
fn build(k: &Kind, n: usize) -> (Module, Compiled) {
    let p = recant_syntax::parse(&(k.src)(n)).expect("parses");
    let mut m = lower(&p).expect("lowers");
    (k.edit)(&mut m);
    let c = wf::check(&m).expect("checked");
    let compiled = compile(&c).unwrap_or_else(|e| panic!("{} at {n}: {e}", k.what));
    (m, compiled)
}

/// The filler count that puts `k`'s pair exactly at its limit.
fn at_limit(k: &Kind) -> usize {
    let (_, one) = build(k, 1);
    ((k.limit - (k.offset)(&one)) * k.limit.signum() + 1) as usize
}

/// The far labels of `c`: the `L` of every `main_hL` (`L` a number;
/// `main_halt` is the `HALT`).
fn far_labels(c: &Compiled) -> Vec<String> {
    let mut v: Vec<String> = c
        .program
        .labels
        .keys()
        .filter_map(|l| l.strip_prefix("main_h"))
        .filter(|l| l.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string)
        .collect();
    v.sort();
    v
}

/// R-MIR and the emulator agree on `start`, forward and from the end
/// backward.
fn agrees(what: &str, checked: &wf::Checked, c: &Compiled, start: &[u32]) {
    let end = run(checked, Dir::Forward, 64, 64, start).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let fwd = c.run(c.load(start, EmuDir::Forward), LIMIT);
    assert_eq!(
        fwd,
        Outcome::Done(end.clone()),
        "{what}: forward from {start:x?}"
    );
    let bwd = c.run(c.load(&end, EmuDir::Backward), LIMIT);
    assert_eq!(
        bwd,
        Outcome::Done(start.to_vec()),
        "{what}: backward from {end:x?}"
    );
}

/// Each pair at its exact limit is near (no far label, the offset is the
/// limit); with one filler more it is far: one far label, whose near pair
/// spans 2 instructions and whose `BRA`/`CBRA` pair spans more than the
/// limit, and the runs through both of its labels agree with R-MIR both
/// ways.
#[test]
#[ignore = "tier2"]
fn tier2_each_conditional_pair_is_near_at_its_limit_and_far_past_it() {
    let _budget = recant_meter_budgets::budget!();
    let ks = kinds();
    std::thread::scope(|s| {
        let handles: Vec<_> = ks
            .iter()
            .map(|k| {
                s.spawn(recant_meter::carry(move || {
                    let n = at_limit(k);
                    let (m, c) = build(k, n);
                    let checked = wf::check(&m).expect("checked");
                    assert_eq!((k.offset)(&c), k.limit, "{}", k.what);
                    assert!(far_labels(&c).is_empty(), "{}: near at the limit", k.what);
                    for st in (k.starts)(n) {
                        agrees(k.what, &checked, &c, &st);
                    }
                    let (m, c) = build(k, n + 1);
                    let checked = wf::check(&m).expect("checked");
                    let far = far_labels(&c);
                    assert_eq!(far.len(), 1, "{}: far past the limit", k.what);
                    let at =
                        |kind: char| i64::from(c.program.labels[&format!("main_{kind}{}", far[0])]);
                    assert_eq!(at('h') - at('n'), 2, "{}: the near pair", k.what);
                    assert!((at('t') - at('s')).abs() > k.limit.abs(), "{}", k.what);
                    for st in (k.starts)(n + 1) {
                        agrees(k.what, &checked, &c, &st);
                    }
                    println!("{}: near at {n} fillers, far at {}", k.what, n + 1);
                }))
            })
            .collect();
        for h in handles {
            h.join().expect("far kind thread");
        }
    });
}

/// A false assertion in a far form stops where the near form does: the
/// far `CBNZ` of an `if` join, forward, with a `TCome` on the condition
/// register's `CBNZ` (by the far label, and by the label that falls
/// through); the far `BNZ` of an `if` entry, backward, on its `BNZ` (the
/// inverse program's entry assertion, by both labels). R-MIR stops with
/// `SAssert` on the same stores.
fn check_false_assertion_far(dense: bool) {
    let [fwd_bnz, _, fwd_cbnz, _] = kinds();
    let n = at_limit(&fwd_cbnz) + 1;
    let delta = if dense {
        let big = "y ^= ((x ^ 1) + (x ^ 2) + (x ^ 3) + (x ^ 4) + (x ^ 5) + (x ^ 6) + (x ^ 7) + (x ^ 8)) * 0";
        let base = compile(
            &wf::check(
                &lower(&recant_syntax::parse("x y\nprocedure main\n  skip\n").unwrap()).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let one = compile(
            &wf::check(
                &lower(&recant_syntax::parse(&format!("x y\nprocedure main\n  {big}\n")).unwrap())
                    .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        n % (one.program.machine.prog.len() - base.program.machine.prog.len())
    } else {
        n
    };
    let cbnz_kind = Kind {
        what: "forward CBNZ",
        src: |k| {
            format!(
                "x y\nprocedure main\n  if x == 0 then skip else skip fi x == 0;\n  if x == 0 then skip else {} fi y == 0\n",
                dense_noop(k)
            )
        },
        ..fwd_cbnz
    };
    let active_cbnz = if dense { &cbnz_kind } else { &fwd_cbnz };
    let (m, c) = build(active_cbnz, n);
    assert!(!far_labels(&c).is_empty(), "cbnz far");
    let checked = wf::check(&m).expect("checked");
    // then (far, y stays 5: `y == 0` false); else (y wraps to 0: true)
    for s in [vec![0, 5], vec![1, (delta as u32).wrapping_neg()]] {
        let want = run(&checked, Dir::Forward, 64, 64, &s);
        assert_eq!(want, Err(Stop::Assert), "R-MIR from {s:x?}");
        let got = c.run(c.load(&s, EmuDir::Forward), LIMIT);
        assert!(
            matches!(got, Outcome::Assert(_)),
            "far CBNZ from {s:x?}: {got:?}"
        );
    }
    let n = at_limit(&fwd_bnz) + 1;
    let bnz_kind = Kind {
        what: "forward BNZ",
        src: |k| {
            format!(
                "x y\nprocedure main\n  if x == 0 then {} else skip fi y == {k}\n",
                fill(k, "y += 1")
            )
        },
        ..fwd_bnz
    };
    if dense {
        // backward far BNZ check via dense branch
        let d_n = at_limit(&fwd_bnz) + 1;
        let big = "y ^= ((x ^ 1) + (x ^ 2) + (x ^ 3) + (x ^ 4) + (x ^ 5) + (x ^ 6) + (x ^ 7) + (x ^ 8)) * 0";
        let base = compile(
            &wf::check(
                &lower(&recant_syntax::parse("x y\nprocedure main\n  skip\n").unwrap()).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let one = compile(
            &wf::check(
                &lower(&recant_syntax::parse(&format!("x y\nprocedure main\n  {big}\n")).unwrap())
                    .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        let d_rem = d_n % (one.program.machine.prog.len() - base.program.machine.prog.len());
        let d_src = format!(
            "x y\nprocedure main\n  if x == 0 then {} else skip fi y == {d_rem}\n",
            dense_noop(d_n)
        );
        let dm = lower(&recant_syntax::parse(&d_src).unwrap()).unwrap();
        let dchecked = wf::check(&dm).unwrap();
        let dc = compile(&dchecked).unwrap();
        assert!(!far_labels(&dc).is_empty(), "bnz far");
        for s in [vec![0, 0], vec![1, d_rem as u32]] {
            let want = run(&dchecked, Dir::Backward, 64, 64, &s);
            assert_eq!(want, Err(Stop::Assert), "R-MIR back from {s:x?}");
            let got = dc.run(dc.load(&s, EmuDir::Backward), LIMIT);
            assert!(
                matches!(got, Outcome::Assert(_)),
                "far BNZ back from {s:x?}: {got:?}"
            );
        }
        return;
    }
    let (m, c) = build(&bnz_kind, n);
    let checked = wf::check(&m).expect("checked");
    // back by else (far: `x == 0` true but the else arm); back by then
    for s in [vec![0, 0], vec![1, n as u32]] {
        let want = run(&checked, Dir::Backward, 64, 64, &s);
        assert_eq!(want, Err(Stop::Assert), "R-MIR back from {s:x?}");
        let got = c.run(c.load(&s, EmuDir::Backward), LIMIT);
        assert!(
            matches!(got, Outcome::Assert(_)),
            "far BNZ back from {s:x?}: {got:?}"
        );
    }
}

#[test]
fn a_false_assertion_in_a_far_form_stops_on_the_condition_register_dense() {
    check_false_assertion_far(true);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_false_assertion_in_a_far_form_stops_on_the_condition_register() {
    let _budget = recant_meter_budgets::budget!();
    check_false_assertion_far(false);
}

/// The program `c` with the offset of its instruction at asm label `at`
/// moved by `by` (a `BRA`/`CBRA` offset, or a `BNZ`/`CBNZ` one).
fn moved(c: &Compiled, at: &str, by: i32) -> Compiled {
    let mut c = c.clone();
    let k = c.program.labels[at] as usize;
    let w = &mut c.program.machine.prog[k];
    let off26 = |o: Off26| Off26::from_bits(o.bits().wrapping_add_signed(by));
    let off16 = |o: u16| o.wrapping_add_signed(by as i16);
    *w = encode(match decode(*w) {
        Instr::Bra { off } => Instr::Bra { off: off26(off) },
        Instr::Cbra { off } => Instr::Cbra { off: off26(off) },
        Instr::Bnz { s, off } => Instr::Bnz { s, off: off16(off) },
        Instr::Cbnz { s, off } => Instr::Cbnz { s, off: off16(off) },
        i => panic!("{at}: {i:?} is no branch"),
    });
    c
}

/// An `if` laid out as entry, join, else, then (block order is layout
/// only), with one statement in `then` and `e` in `else`. The entry's
/// `BNZ` to `then` spans the join and `else`; the join's `CBNZ`, reached
/// from the end of `then`, spans the join, `else` and `then`, so it is
/// longer. The join's code lies inside the entry's span.
fn overlapping(e: usize, make_fill: fn(usize) -> String) -> (Module, Compiled) {
    let src = format!(
        "x y\nprocedure main\n  if x == 0 then x += 1 else {} fi x == 1\n",
        make_fill(e)
    );
    let mut m = lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
    let b = std::mem::take(&mut m.main.blocks);
    let [entry, then, other, join] = <[_; 4]>::try_from(b).expect("four blocks");
    m.main.blocks = vec![entry, join, other, then];
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    (m, c)
}

/// A far label can push another pair out of reach, and the fixpoint takes
/// it far in a second round. The entry's `BNZ` offset grows by one per
/// `else` statement; at `e` statements it is 32766 while every pair is
/// near, and the join's `CBNZ` is then already far. The join's far form
/// is 2 instructions longer and lies inside the entry's span: at `e` - 1
/// the entry reaches 32767 and stays near (one far label); at `e` it
/// would be 32768, so the second round makes it far too (two far labels;
/// with one round the assembler would refuse it). Both arms run as R-MIR
/// both ways.
fn check_far_label_cascade(make_fill: fn(usize) -> String) {
    let entry = |c: &Compiled| max(offsets(c, false));
    let (_, one) = overlapping(1, make_fill);
    assert!(far_labels(&one).is_empty());
    let e = (32766 - entry(&one) + 1) as usize;
    let (_, below) = overlapping(e - 1, make_fill);
    assert_eq!(far_labels(&below).len(), 1, "the join only");
    assert_eq!(entry(&below), 32767, "the entry, past the join's far form");
    let (m, c) = overlapping(e, make_fill);
    assert_eq!(far_labels(&c).len(), 2, "the join, then the entry");
    let checked = wf::check(&m).expect("checked");
    for s in [vec![0, 0], vec![2, 0]] {
        agrees("overlapping", &checked, &c, &s);
    }
}

#[test]
fn a_far_label_can_push_another_pair_out_of_reach_dense() {
    check_far_label_cascade(dense_noop);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_far_label_can_push_another_pair_out_of_reach() {
    let _budget = recant_meter_budgets::budget!();
    check_far_label_cascade(|e| fill(e, "y += 1"));
}

/// An `if` laid out so that no label falls through (block order is
/// layout only): entry, join, the long else arm, then. The entry's `BNZ`
/// to `then` jumps over the else arm, with a `BRA` to `else` after it; the
/// join's `CBNZ` is reached from the end of `then` backward over the else
/// arm, with a `CBRA` stub for `else`. Both are far.
const BOTH: usize = 32768;

/// The program of [`BOTH`]: its module and compiled program.
fn both() -> (Module, Compiled) {
    let src = format!(
        "x y\nprocedure main\n  if x == 0 then skip else {} fi y == 0\n",
        fill(BOTH, "y += 1")
    );
    let mut m = lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
    let b = std::mem::take(&mut m.main.blocks);
    assert_eq!(b.len(), 4, "entry, then, else, join");
    let [entry, then, other, join] = <[_; 4]>::try_from(b).expect("four blocks");
    m.main.blocks = vec![entry, join, other, then];
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    (m, c)
}

/// The far forms with a stub: both far labels of [`both`] run as R-MIR
/// both ways by either arm, and a false assertion stops on the condition
/// register's `CBNZ` forward and its `BNZ` backward, by either arm.
fn both_with(make_fill: fn(usize) -> String) -> (Module, Compiled, usize) {
    let src = format!(
        "x y\nprocedure main\n  if x == 0 then skip else {} fi y == 0\n",
        make_fill(BOTH)
    );
    let mut m = lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
    let b = std::mem::take(&mut m.main.blocks);
    assert_eq!(b.len(), 4, "entry, then, else, join");
    let [entry, then, other, join] = <[_; 4]>::try_from(b).expect("four blocks");
    m.main.blocks = vec![entry, join, other, then];
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    let end = run(
        &wf::check(&m).expect("checked"),
        Dir::Forward,
        64,
        64,
        &[1, 0],
    )
    .expect("runs");
    (m, c, end[1] as usize)
}

fn check_both_stub(dense: bool) {
    let (m, c, delta) = if dense {
        both_with(dense_noop)
    } else {
        let (m, c) = both();
        (m, c, BOTH)
    };
    let checked = wf::check(&m).expect("checked");
    assert_eq!(far_labels(&c).len(), 2);
    for s in [vec![0, 0], vec![1, 0]] {
        agrees("both", &checked, &c, &s);
    }
    let wrap = (delta as u32).wrapping_neg();
    let asserts = [
        (Dir::Forward, EmuDir::Forward, vec![0, 5]),
        (Dir::Forward, EmuDir::Forward, vec![1, wrap]),
        (Dir::Backward, EmuDir::Backward, vec![1, 0]),
        (Dir::Backward, EmuDir::Backward, vec![0, 7]),
    ];
    for (dir, emu, s) in asserts {
        assert_eq!(run(&checked, dir, 64, 64, &s), Err(Stop::Assert), "{s:x?}");
        let got = c.run(c.load(&s, emu), LIMIT);
        assert!(matches!(got, Outcome::Assert(_)), "{emu:?} {s:x?}: {got:?}");
    }
}

#[test]
fn far_labels_beside_a_stub_dense_run_and_assert_as_r_mir() {
    check_both_stub(true);
}

#[test]
#[ignore = "tier2"]
fn tier2_far_labels_beside_a_stub_run_and_assert_as_r_mir() {
    let _budget = recant_meter_budgets::budget!();
    check_both_stub(false);
}

/// Near misses: in every far form (the four pairs one filler past their
/// limits, and both labels of [`both`]), each instruction of the far
/// label (the far pair, the near pair, the skip pair) with its offset
/// moved by one, either way, is caught. On every start, forward and from
/// the end backward, the run gives the right outcome or stops with
/// `TCome` (a wrong `CBNZ` offset reads as an assertion, as it traps on
/// the condition register's `CBNZ`) or off the program (`TPc`); it never
/// finishes with another store, and some run stops.
#[test]
#[ignore = "tier2"]
fn tier2_a_wrong_far_branch_offset_is_caught() {
    let _budget = recant_meter_budgets::budget!();
    let mut programs: Vec<(String, Module, Compiled, Vec<Vec<u32>>)> = kinds()
        .iter()
        .map(|k| {
            let n = at_limit(k) + 1;
            let (m, c) = build(k, n);
            (k.what.to_string(), m, c, (k.starts)(n))
        })
        .collect();
    let (m, c) = both();
    programs.push(("both".into(), m, c, vec![vec![0, 0], vec![1, 0]]));
    let mut caught = 0;
    for (what, m, c, starts) in &programs {
        let checked = wf::check(m).expect("checked");
        let runs: Vec<(EmuDir, Vec<u32>)> = starts
            .iter()
            .flat_map(|s| {
                let end = run(&checked, Dir::Forward, 64, 64, s).expect("runs");
                [(EmuDir::Forward, s.clone()), (EmuDir::Backward, end)]
            })
            .collect();
        for l in far_labels(c) {
            for kind in ['s', 't', 'n', 'h', 'k', 'f'] {
                let at = format!("main_{kind}{l}");
                if !c.program.labels.contains_key(&at) {
                    continue;
                }
                for by in [-1, 1] {
                    let bad = moved(c, &at, by);
                    let mut stops = 0;
                    for (dir, s) in &runs {
                        let good = c.run(c.load(s, *dir), LIMIT);
                        let got = bad.run(bad.load(s, *dir), LIMIT);
                        let trap = match &got {
                            Outcome::Trap(Trap::TCome | Trap::TPc, _) | Outcome::Assert(_) => true,
                            Outcome::Unclean(m) => m.br != 0,
                            _ => false,
                        };
                        assert!(got == good || trap, "{what}: {at} by {by}: {got:?}");
                        stops += usize::from(got != good);
                    }
                    assert!(stops > 0, "{what}: {at} moved by {by} is not caught");
                    caught += 1;
                }
            }
        }
    }
    println!("{caught} moved offsets caught");
    assert_eq!(caught, 2 * (4 * 6 + 2 * 4));
}
