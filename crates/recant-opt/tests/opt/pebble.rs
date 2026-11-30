//! Pass 2, slice 1 (issue #26, `recant_opt::pebble`) on real programs:
//! the lifted CRC-32 step (`crate::pebble_fixtures::step`, compute, copy out,
//! uncompute, as the lifter prints it) and two lifted CRC bit steps
//! through chained clean ancillas (`crate::pebble_fixtures::two`), under the
//! lifter's entry contracts; and the passes of `--opt`
//! (`recant_opt::pipeline`) on programs that burn and park.

use super::contract::{samples, want};
use crate::pebble_fixtures::{self, STEP_ZERO, TWO_ZERO, lowered, two};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::wf;
use recant_opt::pebble::{PebbleCost, Pebbled, pebble};
use recant_opt::pipeline;
use recant_workloads::crc32::{POLY, step};

/// The burn written into `m`'s `main`.
fn burns(m: &Module) -> usize {
    let flag = |i: &Instr| {
        matches!(
            i,
            Instr::Flag {
                op: FlagOp::Burn,
                ..
            }
        )
    };
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter(|i| flag(i))
        .count()
}

/// Forward runs of `a` and `b` from each of `starts` end the same way
/// (the same store, word for word, or the same stop); the runs of `b`.
fn agree(a: &Module, b: &Module, starts: &[Vec<u32>]) -> Vec<Result<Vec<u32>, Stop>> {
    let (x, y) = (wf::check(a).expect("wf"), wf::check(b).expect("wf"));
    starts
        .iter()
        .map(|st| {
            let (p, q) = (
                run(&x, Dir::Forward, 4, 4, st),
                run(&y, Dir::Forward, 4, 4, st),
            );
            assert_eq!(p, q, "start {st:?}\n{}", recant_mir::print::print(b));
            q
        })
        .collect()
}

/// [`agree`], where every run of `a` ends: the end stores.
fn same(a: &Module, b: &Module, starts: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let runs = agree(a, b, starts).into_iter();
    runs.map(|r| r.expect("runs")).collect()
}

/// The CRC step's starts that meet its contract: `crc` any, `byte` below
/// 256, the rest 0.
fn step_starts() -> Vec<Vec<u32>> {
    let start = |crc, w: u32| {
        let mut s = vec![0; 10];
        (s[0], s[1]) = (crc, w & 0xff);
        s
    };
    samples().into_iter().map(|[c, w]| start(c, w)).collect()
}

/// The never-worse law: at most the better baseline.
fn never_worse(r: &Pebbled) {
    assert!(r.cost <= r.all_recant.min(r.all_burn), "{r:?}");
}

#[test]
fn a_cheap_burn_replaces_every_uncompute_of_the_lifted_crc_step() {
    let m = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    // an update at 64, a burn at 32: each ancilla's tail (one update,
    // after the copy out) is dearer than its burn
    let price = PebbleCost {
        op: 64,
        bit: 1,
        ..PebbleCost::default()
    };
    let (o, r) = pebble(&m, &STEP_ZERO, &price);
    never_worse(&r);
    assert_eq!(r.regions, 7, "{r:?}");
    assert_eq!((r.burns, burns(&o), r.removed), (7, 7, 7), "{r:?}");
    assert!(r.cost < r.all_recant, "{r:?}");
    assert_eq!(r.cost, r.all_burn, "{r:?}");
    for (end, st) in same(&m, &o, &step_starts()).iter().zip(step_starts()) {
        assert_eq!(end[2], want(st[0], st[1]));
        assert_eq!(&end[3..], &[0; 7], "the ancillas end 0");
    }
}

#[test]
fn a_dear_burn_keeps_every_uncompute_of_the_lifted_crc_step() {
    let m = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    for price in [PebbleCost::default(), PebbleCost::burn_ratio(2)] {
        let (o, r) = pebble(&m, &STEP_ZERO, &price);
        never_worse(&r);
        assert_eq!((r.regions, r.burns, burns(&o)), (7, 0, 0), "{r:?}");
        assert!(r.cost < r.all_burn, "{r:?}");
        assert_eq!(r.cost, r.all_recant);
        assert_eq!(o, m, "nothing burned, nothing changed");
    }
}

#[test]
fn off_the_contract_no_ancilla_is_clean() {
    let m = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    let (o, r) = pebble(
        &m,
        &[],
        &PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
    );
    assert_eq!((r.regions, r.burns), (0, 0), "{r:?}");
    assert_eq!(o, m);
}

/// [`two`]: `t` has four clean-ancilla regions in sequence (each region's end
/// is the next one's base; `u`'s compute and uncompute read different SSA values).
#[test]
fn chained_clean_ancillas_of_two_crc_bit_steps_burn_by_price() {
    let src = two(POLY, POLY);
    let m = recant_mir::parse::parse(&src).expect("parses");
    let starts: Vec<Vec<u32>> = [(0, 0), (u32::MAX, 7), (1, u32::MAX), (0x8000_0000, 1)]
        .into_iter()
        .chain(samples().into_iter().map(|[c, w]| (c, w)))
        .map(|(crc, w)| vec![crc, 0, 0, 0, w])
        .collect();
    let cheap = pebble(
        &m,
        &TWO_ZERO,
        &PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
    );
    let dear = pebble(&m, &TWO_ZERO, &PebbleCost::default());
    for (o, r) in [&cheap, &dear] {
        never_worse(r);
        assert_eq!(r.regions, 4, "{r:?}");
        for (end, st) in same(&m, o, &starts).iter().zip(&starts) {
            let crc = st[0];
            let want = step(step(crc, false), false) ^ step(crc, false);
            assert_eq!(end, &vec![crc, want, 0, 0, st[4].wrapping_add(6)]);
        }
    }
    let (r, d) = (&cheap.1, &dear.1);
    assert!(r.burns > 0 && r.cost < r.all_recant, "{r:?}");
    assert!(d.burns == 0 && d.cost < d.all_burn, "{d:?}");
}

/// Every pair of the edge words, for the two- and three-variable examples.
fn starts(n: usize) -> Vec<Vec<u32>> {
    let words = [0, 1, 3, 7, 0x8000_0000, u32::MAX];
    (0..n).fold(vec![Vec::new()], |acc, _| {
        let more = acc.iter().flat_map(|s| {
            words.iter().map(move |w| {
                let mut s = s.clone();
                s.push(*w);
                s
            })
        });
        more.collect()
    })
}

/// The programs that burn or park (`spec/lang/examples/memory`, the park
/// check's `call_chain_park.rc`) and the pebbled CRC programs are clean
/// under the park-flag check: the passes of `--opt` now run on them
/// (before #26 they gave back any module with a flag, with an empty
/// report: the pebbled CRC step's report now has its updates), keep
/// every flag, and every forward run ends as before.
#[test]
fn the_passes_run_on_programs_that_burn_or_park_and_keep_their_runs() {
    let ex = |f: &str| {
        format!(
            "{}/../../spec/lang/examples/memory/{f}",
            env!("CARGO_MANIFEST_DIR")
        )
    };
    let park = format!(
        "{}/../recant-mir/tests/park/call_chain_park.rc",
        env!("CARGO_MANIFEST_DIR")
    );
    let files = [ex("burn.rc"), ex("park_wake.rc"), ex("call_park.rc"), park];
    for f in &files {
        let m = lowered(&std::fs::read_to_string(f).expect("reads"));
        assert!(pipeline::has_flags(&m), "{f}");
        let (o, _) = pipeline::optimize(&m);
        assert_eq!(flags(&o), flags(&m), "{f}");
        let ends = agree(&m, &o, &starts(m.vars.len()));
        assert!(ends.iter().any(Result::is_ok), "{f}");
    }
    let m = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    let (p, _) = pebble(
        &m,
        &STEP_ZERO,
        &PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
    );
    for (o, rep) in [
        pipeline::optimize_under(&p, &STEP_ZERO),
        pipeline::optimize(&p),
    ] {
        assert!(!rep.updates.is_empty(), "the e-graph pass ran");
        assert_eq!(burns(&o), 7, "the burns stay");
        for (end, st) in same(&m, &o, &step_starts()).iter().zip(step_starts()) {
            assert_eq!(end[2], want(st[0], st[1]));
        }
    }
}

/// The flag instructions of every procedure, in order.
fn flags(m: &Module) -> Vec<FlagOp> {
    let all = m.procs.iter().chain([&m.main]).flat_map(|p| &p.blocks);
    let f = |i: &Instr| match i {
        Instr::Flag { op, .. } => Some(*op),
        _ => None,
    };
    all.flat_map(|b| &b.body).filter_map(f).collect()
}

/// `park_stops.rc` reads a parked value (`parkz b; a += b`, R-CHG-001):
/// the park-flag check refuses it, so the passes give it back as it is,
/// with its `SParked` stop.
#[test]
fn a_program_the_park_check_refuses_is_given_back() {
    const STOPS: &str = include_str!("../../../../spec/lang/examples/memory/park_stops.rc");
    let m = lowered(STOPS);
    let (o, rep) = pipeline::optimize(&m);
    assert_eq!(o, m);
    assert!(rep.updates.is_empty() && rep.regions.is_empty());
    let c = wf::check(&o).expect("wf");
    assert_eq!(run(&c, Dir::Forward, 4, 4, &[1, 0]), Err(Stop::Parked));
}

/// Regression test: a parked read inside an ancilla uncompute tail must not be
/// erased by burning the tail (input fails `park::check` -> returned unchanged,
/// preserving `Stop::Parked`).
#[test]
fn pebble_keeps_sparked_stop_when_input_fails_park_check() {
    const PARKED_TAIL: &str = "vars t out p
proc main
begin(%0, %1, %2)
  %3 := %0 ^= 5
  %4 := %1 += %3
  %5 := park %2
  %6 := %3 += %5
  %7 := %6 -= %5
  %8 := %7 ^= 5
  %9 := wake %5
  end(%8, %4, %9)
";
    let m = recant_mir::parse::parse(PARKED_TAIL).expect("parses");
    let c = wf::check(&m).expect("wf");
    assert!(recant_mir::park::check(&c).is_err());
    assert_eq!(run(&c, Dir::Forward, 4, 4, &[0, 7, 9]), Err(Stop::Parked));
    let (o, r) = pebble(
        &m,
        &[u32::MAX, 0, 0],
        &PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
    );
    assert_eq!(o, m);
    assert_eq!((r.regions, r.burns), (0, 0), "{r:?}");
    let c_out = wf::check(&o).expect("wf");
    assert_eq!(
        run(&c_out, Dir::Forward, 4, 4, &[0, 7, 9]),
        Err(Stop::Parked)
    );
}

/// Coupled ancilla tails (where ancilla `u` is read only inside ancilla `t`'s
/// uncompute tail) and the greedy fallback (> 12 regions in one block) preserve
/// forward bit-parity and never-worse monotonicity across price points.
#[test]
fn coupled_tails_and_greedy_fallback_preserve_parity() {
    const COUPLED: &str = "vars t u out x
proc main
begin(%0, %1, %2, %3)
  %4 := %1 ^= %3
  %5 := %0 ^= 5
  %6 := %2 += %5
  %7 := %5 += %4
  %8 := %7 -= %4
  %9 := %8 ^= 5
  %10 := %4 ^= %3
  end(%9, %10, %6, %3)
";
    let words = [0u32, 1, 7, 0x8000_0000, u32::MAX, 0xdead_beef];
    let st4: Vec<Vec<u32>> = words
        .iter()
        .flat_map(|&o| words.iter().map(move |&x| vec![0, 0, o, x]))
        .collect();
    let m = recant_mir::parse::parse(COUPLED).expect("parses");
    for price in [
        PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
        PebbleCost {
            op: 20,
            bit: 1,
            ..PebbleCost::default()
        },
        PebbleCost::default(),
    ] {
        let (o, r) = pebble(&m, &[u32::MAX, u32::MAX, 0, 0], &price);
        never_worse(&r);
        assert_eq!(r.regions, 2, "{r:?}");
        let _ = same(&m, &o, &st4);
    }

    // 13 sequential ancilla regions (> 12 -> exercises the greedy selector).
    let mut src = String::from("vars t out x\nproc main\nbegin(%0, %1, %2)\n");
    let (mut t, mut o, mut n) = (0u32, 1u32, 3u32);
    for k in 0..13u32 {
        let (t1, o1, t2, t3, t4) = (n, n + 1, n + 2, n + 3, n + 4);
        src += &format!("  %{t1} := %{t} ^= (%2 + {k})\n");
        src += &format!("  %{o1} := %{o} += %{t1}\n");
        src += &format!("  %{t2} := %{t1} += 9\n");
        src += &format!("  %{t3} := %{t2} -= 9\n");
        src += &format!("  %{t4} := %{t3} ^= (%2 + {k})\n");
        (t, o, n) = (t4, o1, n + 5);
    }
    src += &format!("  end(%{t}, %{o}, %2)\n");
    let st3: Vec<Vec<u32>> = words
        .iter()
        .flat_map(|&o| words.iter().map(move |&x| vec![0, o, x]))
        .collect();
    let mg = recant_mir::parse::parse(&src).expect("parses");
    for (price, expect_burns) in [
        (
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
            true,
        ),
        (PebbleCost::default(), false),
    ] {
        let (out, r) = pebble(&mg, &[u32::MAX, 0, 0], &price);
        never_worse(&r);
        assert_eq!(r.regions, 13, "{r:?}");
        assert_eq!(r.burns > 0, expect_burns, "{r:?}");
        let _ = same(&mg, &out, &st3);
    }
}
