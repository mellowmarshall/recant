//! Pass 2, slice 3 (issue #26, `recant_opt::park_opt` + `pebble_with_park`):
//! break-even idle-register `park`/`wake` & `parkz`/`wakez` emission over
//! straight-line blocks and pure callees on real kernels (`step(POLY)`,
//! `two(POLY, POLY)`, `dot_product.rc`, `nested_locals.rc`, `arx_hash.rc`,
//! `MULTI_CALL_PARK`), strict break-even thresholds, cycle-penalty burn/park
//! co-optimization, bad-input `SParked` preservation, existing-park safety,
//! and `--opt` pipeline compatibility.

use super::contract::{samples, want};
use crate::pebble_fixtures::{
    self, ARX_HASH, DOT_PRODUCT, DOT_PRODUCT_ZERO, MULTI_CALL_PARK, MULTI_CALL_PARK_ZERO,
    NESTED_LOCALS, NESTED_LOCALS_ZERO, STEP_ZERO, TWO_ZERO, lowered, two,
};
use recant_backend::regs::MAX_RESIDENT;
use recant_mir::interp::{State, Stop, run, run_state};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::{park, wf};
use recant_opt::park_opt::{ParkPrice, park_idle, park_targets, spans};
use recant_opt::pebble::{PebbleCost, PebblePark, pebble, pebble_with_park};
use recant_opt::pipeline;
use recant_workloads::crc32::{POLY, step};

fn flag_counts(m: &Module) -> (usize, usize, usize, usize, usize) {
    let (mut park_n, mut wake_n, mut parkz_n, mut wakez_n, mut burn_n) = (0, 0, 0, 0, 0);
    for i in m.main.blocks.iter().flat_map(|b| &b.body) {
        if let Instr::Flag { op, .. } = i {
            match op {
                FlagOp::Park { z: false } => park_n += 1,
                FlagOp::Wake { z: false } => wake_n += 1,
                FlagOp::Park { z: true } => parkz_n += 1,
                FlagOp::Wake { z: true } => wakez_n += 1,
                FlagOp::Burn => burn_n += 1,
                FlagOp::Unburn
                | FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {}
            }
        }
    }
    (park_n, wake_n, parkz_n, wakez_n, burn_n)
}

fn assert_clean(m: &Module) {
    let c = wf::check(m).expect("wf");
    park::check(&c).expect("park::check");
}

fn assert_monotone(r: &PebblePark) {
    assert!(r.cost <= r.all_recant.min(r.all_burn), "never worse: {r:?}");
    assert!(r.cost <= r.cost_without_park, "park monotone: {r:?}");
}

fn agree(a: &Module, b: &Module, fuel: u32, starts: &[Vec<u32>]) -> Vec<Result<Vec<u32>, Stop>> {
    let (x, y) = (wf::check(a).expect("wf"), wf::check(b).expect("wf"));
    starts
        .iter()
        .map(|st| {
            let s0 = State::flat(a.vars.len(), st).expect("state");
            let (p, q) = (
                run_state(&x, Dir::Forward, fuel, fuel, s0.clone()),
                run_state(&y, Dir::Forward, fuel, fuel, s0),
            );
            assert_eq!(p, q, "start {st:?}\n{}", recant_mir::print::print(b));
            q.map(|s| s.words())
        })
        .collect()
}

fn step_starts() -> Vec<Vec<u32>> {
    samples()
        .into_iter()
        .map(|[c, w]| {
            let mut s = vec![0; 10];
            (s[0], s[1]) = (c, w & 0xff);
            s
        })
        .collect()
}

#[test]
fn crc_step_emits_peak_park_and_nullzero_parkz_strictly_above_breakeven() {
    let m = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    let starts = step_starts();

    // 1. Default ParkPrice + cheap burn: emits burns, peak park/wake, AND
    // pre-write + post-burn NullZero parkz/wakez.
    let cheap = PebbleCost {
        op: 64,
        bit: 1,
        ..PebbleCost::default()
    };
    let default_park = ParkPrice::default();
    let (out, r) = pebble_with_park(&m, &STEP_ZERO, &cheap, &default_park);
    assert_clean(&out);
    assert_monotone(&r);
    assert_eq!(r.burns, 7, "{r:?}");
    assert!(r.peak_parks > 0, "expected peak park/wake: {r:?}");
    assert!(r.zero_parks > 0, "expected NullZero parkz/wakez: {r:?}");
    assert!(r.cost < r.cost_without_park, "{r:?}");
    assert!(r.cost < r.all_recant.min(r.all_burn), "{r:?}");
    let (pk, wk, pkz, wkz, bn) = flag_counts(&out);
    assert_eq!(
        (pk, wk, pkz, wkz, bn),
        (r.peak_parks, r.peak_parks, r.zero_parks, r.zero_parks, 7)
    );
    for (end, st) in agree(&m, &out, 4, &starts).iter().zip(&starts) {
        let end = end.as_ref().expect("ok");
        assert_eq!(end[2], want(st[0], st[1]));
        assert_eq!(&end[3..], &[0; 7]);
    }

    // 2. Idempotence: running park_idle again emits nothing further.
    let (idem, ir) = park_idle(&out, &STEP_ZERO, &default_park);
    assert_eq!((ir.peak_parks, ir.zero_parks), (0, 0), "{ir:?}");
    assert_eq!(ir.cost_after, ir.cost_before);
    assert_eq!(idem, out);

    // 3. Exact break-even boundary: max span in unburned `step` is 9 steps (`crc`).
    let all_spans = spans(&m, &STEP_ZERO);
    let max_steps = all_spans.iter().map(|s| s.steps).max().expect("spans");
    assert_eq!(max_steps, 9);
    // Tie (`9 * 1 == 9`) MUST NOT emit any park/parkz.
    let at_tie = ParkPrice {
        idle_step: 1,
        park_cost: 5,
        wake_cost: 4,
        parkz_cost: 5,
        wakez_cost: 4,
    };
    let (tie_out, tr) = park_idle(&m, &STEP_ZERO, &at_tie);
    assert_eq!((tr.peak_parks, tr.zero_parks), (0, 0), "{tr:?}");
    assert_eq!(tie_out, m);
    // Disabled (`idle_step == 0`) emits nothing.
    let (dis_out, dr) = park_idle(&m, &STEP_ZERO, &ParkPrice::disabled());
    assert_eq!((dr.peak_parks, dr.zero_parks), (0, 0), "{dr:?}");
    assert_eq!(dis_out, m);
    // One step below tie (`pair_cost == 8 < 9`) parks strictly above break-even
    // and keeps backward invertibility when burns == 0.
    let (rev_park, rr) = park_idle(&m, &STEP_ZERO, &ParkPrice::uniform(1, 4));
    assert_clean(&rev_park);
    assert!(
        rr.peak_parks > 0 && rr.cost_after < rr.cost_before,
        "{rr:?}"
    );
    let ends = agree(&m, &rev_park, 4, &starts);
    let c_rev = wf::check(&rev_park).expect("wf");
    for (end, st) in ends.iter().zip(&starts) {
        let back = run(&c_rev, Dir::Backward, 4, 4, end.as_ref().expect("ok")).expect("back");
        assert_eq!(&back, st, "backward parity preserved without burns");
    }

    // 4. `--opt` pipeline runs cleanly on combined burn + park/parkz output.
    let (opt_out, rep) = pipeline::optimize_under(&out, &STEP_ZERO);
    assert_clean(&opt_out);
    assert!(!rep.updates.is_empty());
    let _ = agree(&m, &opt_out, 4, &starts);
}

#[test]
fn two_crc_steps_parks_safely_and_never_emits_unsound_parkz() {
    let m = recant_mir::parse::parse(&two(POLY, POLY)).expect("parses");
    let starts: Vec<Vec<u32>> = [(0, 0), (u32::MAX, 7), (1, u32::MAX), (0x8000_0000, 1)]
        .into_iter()
        .chain(samples().into_iter().map(|[c, w]| (c, w)))
        .map(|(crc, w)| vec![crc, 0, 0, 0, w])
        .collect();

    for (price, park_price) in [
        (
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
            ParkPrice::default(),
        ),
        (PebbleCost::default(), ParkPrice::default()),
        (
            PebbleCost {
                op: 64,
                bit: 1,
                ..PebbleCost::default()
            },
            ParkPrice::uniform(1, 2),
        ),
    ] {
        let (out, r) = pebble_with_park(&m, &TWO_ZERO, &price, &park_price);
        assert_clean(&out);
        assert_monotone(&r);
        assert!(r.peak_parks + r.zero_parks > 0, "{r:?}");
        assert!(r.cost < r.cost_without_park, "{r:?}");
        for (end, st) in agree(&m, &out, 4, &starts).iter().zip(&starts) {
            let crc = st[0];
            let expected = step(step(crc, false), false) ^ step(crc, false);
            assert_eq!(
                end.as_ref().expect("ok"),
                &vec![crc, expected, 0, 0, st[4].wrapping_add(6)]
            );
        }
    }
}

#[test]
fn call_kernels_park_across_pure_callees_and_preserve_sassert_and_sfuel() {
    // 1. `dot_product.rc`: `x7` is idle across `call dot` (5 steps) and `uncall dot`.
    let dot = lowered(DOT_PRODUCT);
    let dot_starts = vec![
        vec![1, 2, 3, 4, 5, 6, 0, 0],
        vec![1, 2, 3, 4, 5, 6, 0, 99],
        vec![u32::MAX, 1, 7, 3, u32::MAX, 0x8000_0000, 0, 0xdead_beef],
    ];
    let (dot_out, rd) = pebble_with_park(
        &dot,
        &DOT_PRODUCT_ZERO,
        &PebbleCost::burn_ratio(2),
        &ParkPrice::uniform(1, 2),
    );
    assert_clean(&dot_out);
    assert_monotone(&rd);
    assert_eq!(rd.burns, 1, "{rd:?}");
    // `x7` is unconstrained live in `DOT_PRODUCT_ZERO`, so MUST use peak `park`, NEVER `parkz`!
    assert_eq!((rd.peak_parks, rd.zero_parks), (1, 0), "{rd:?}");
    assert!(rd.cost < rd.cost_without_park, "{rd:?}");
    let dot_ends = agree(&dot, &dot_out, 4, &dot_starts);
    assert_eq!(dot_ends[0], Ok(vec![1, 2, 3, 4, 5, 6, 0, 32]));
    assert_eq!(dot_ends[1], Ok(vec![1, 2, 3, 4, 5, 6, 0, 32 ^ 99]));

    // 2. `nested_locals.rc`: `z` is idle across `call sq` (> 8 steps -> default ParkPrice!).
    let nested = lowered(NESTED_LOCALS);
    let nested_starts = vec![
        vec![3, 4, 0, 0, 0, 0],
        vec![3, 4, 0, 1, 0, 0],
        vec![0xffff_ffff, 0x8000_0001, 0, 7, 0, 0],
        // Non-zero local slots trigger SAssert inside `call sq` and MUST stay SAssert.
        vec![3, 4, 0, 0, 0, 5],
        vec![3, 4, 0, 0, 9, 0],
    ];
    let (nested_out, rn) = pebble_with_park(
        &nested,
        &NESTED_LOCALS_ZERO,
        &PebbleCost::burn_ratio(4),
        &ParkPrice::default(),
    );
    assert_clean(&nested_out);
    assert_monotone(&rn);
    assert_eq!(rn.burns, 1, "{rn:?}");
    assert_eq!((rn.peak_parks, rn.zero_parks), (1, 0), "{rn:?}");
    assert!(rn.cost < rn.cost_without_park, "{rn:?}");
    let nested_ends = agree(&nested, &nested_out, 4, &nested_starts);
    assert_eq!(nested_ends[0], Ok(vec![3, 4, 0, 25, 0, 0]));
    assert_eq!(nested_ends[3], Err(Stop::Assert));
    assert_eq!(nested_ends[4], Err(Stop::Assert));

    // 3. `arx_hash.rc`: `out` is idle across `call mix` and `uncall mix` (> 60 steps).
    let arx = lowered(ARX_HASH);
    // Live `h, k, out` (only `r` zero): 0 burns, 2 peak parks (`out` across call + uncall).
    let (arx_live, rl) = pebble_with_park(
        &arx,
        &[0, 0, 0, u32::MAX],
        &PebbleCost::default(),
        &ParkPrice::default(),
    );
    assert_clean(&arx_live);
    assert_monotone(&rl);
    assert_eq!(
        (rl.burns, rl.peak_parks, rl.zero_parks),
        (0, 2, 0),
        "{rl:?}"
    );
    assert!(rl.cost < rl.all_recant, "{rl:?}");
    let _ = agree(
        &arx,
        &arx_live,
        8,
        &[vec![1, 2, 0, 0], vec![1, 2, 77, 0], vec![7, 9, 5, 0]],
    );
    assert_eq!(
        agree(&arx, &arx_live, 7, &[vec![1, 2, 0, 0]])[0],
        Err(Stop::Fuel)
    );

    // Clean `h, k, out, r`: burns `uncall mix` (2 burns) AND emits `parkz out` across `call mix`!
    let (arx_zero, rz) = pebble_with_park(
        &arx,
        &[u32::MAX; 4],
        &PebbleCost::burn_ratio(10),
        &ParkPrice::default(),
    );
    assert_clean(&arx_zero);
    assert_monotone(&rz);
    assert_eq!((rz.burns, rz.zero_parks), (2, 1), "{rz:?}");
    assert!(rz.cost < rz.cost_without_park, "{rz:?}");
    let ok = agree(&arx, &arx_zero, 8, &[vec![0, 0, 0, 0]]);
    assert_eq!(ok[0], Ok(vec![0, 0, 2_046_664_826, 0]));
    assert_eq!(
        agree(&arx, &arx_zero, 7, &[vec![0, 0, 0, 0]])[0],
        Err(Stop::Fuel)
    );
}

#[test]
fn multi_call_kernel_combines_burn_peak_park_and_nullzero_parkz() {
    let m = lowered(MULTI_CALL_PARK);
    let starts = vec![
        vec![0, 0, 0, 0, 0],
        vec![5, 19, 0, 0, 0],
        vec![0xdead_beef, 0x1234_5678, 0, 0, 0],
        vec![u32::MAX, 1, 0, 0, 0],
    ];
    let (out, r) = pebble_with_park(
        &m,
        &MULTI_CALL_PARK_ZERO,
        &PebbleCost::burn_ratio(4),
        &ParkPrice::default(),
    );
    assert_clean(&out);
    assert_monotone(&r);
    assert_eq!(r.burns, 2, "{r:?}");
    assert!(r.peak_parks >= 2, "expected peak parks on tag & x: {r:?}");
    assert!(r.zero_parks >= 2, "expected parkz on out & scratch: {r:?}");
    assert!(r.cost < r.cost_without_park, "{r:?}");
    assert!(r.cost < r.all_recant.min(r.all_burn), "{r:?}");
    let _ = agree(&m, &out, 4, &starts);
}

#[test]
fn cycle_penalty_guides_hybrid_burn_to_beat_pebble_only_and_both_baselines() {
    // Region `big` (`call`/`uncall`, 11 work steps) saves 10 work steps when
    // burned; inline update-chain `b` (`b ^= x + 1; out ^= b; b ^= x + 1`, 1
    // work step tail) saves 0 work steps when replaced by 1 `burn`. At
    // `op=1, bit=1` (burn=32 > 9), plain `pebble` burns neither; with
    // `idle_step=5` across 6 slots, cycle penalty burns ONLY `big` and keeps
    // `b`'s 1-op uncompute reversible, strictly beating all-recant, all-burn,
    // AND plain `pebble`.
    let prog = lowered(
        "x a b c d out
         procedure big
           a += x + 1; a += x + 2; a += x + 3;
           a += x + 4; a += x + 5; a += x + 6;
           a += x + 7; a += x + 8; a += x + 9
         procedure main
           call big;
           out ^= a;
           uncall big;
           b ^= x + 1;
           out ^= b;
           b ^= x + 1;
           c += d",
    );
    let zero = [0, u32::MAX, u32::MAX, 0, 0, 0];
    let price = PebbleCost::default();
    let park_price = ParkPrice {
        idle_step: 5,
        park_cost: 200,
        wake_cost: 200,
        parkz_cost: 200,
        wakez_cost: 200,
    };
    let (_, r_plain) = pebble(&prog, &zero, &price);
    assert_eq!(r_plain.burns, 0, "plain pebble ignores cycle penalty");
    let (out, r) = pebble_with_park(&prog, &zero, &price, &park_price);
    assert_clean(&out);
    assert_monotone(&r);
    assert_eq!(r.burns, 1, "cycle penalty burns big only: {r:?}");
    assert!(r.cost < r.all_recant && r.cost < r.all_burn, "{r:?}");
    let _ = agree(
        &prog,
        &out,
        4,
        &[vec![0, 0, 0, 3, 4, 0], vec![7, 0, 0, 9, 2, 5]],
    );
}

#[test]
fn bad_inputs_keep_sparked_and_existing_parks_are_never_double_parked() {
    // 1. `park_stops.rc` fails `park::check` -> returned unchanged, Stop::Parked kept.
    const PARK_STOPS: &str = include_str!("../../../../spec/lang/examples/memory/park_stops.rc");
    let bad = lowered(PARK_STOPS);
    let (o1, r1) = park_idle(&bad, &[0, u32::MAX], &ParkPrice::uniform(1, 0));
    assert_eq!(o1, bad);
    assert_eq!((r1.peak_parks, r1.zero_parks), (0, 0));
    let c1 = wf::check(&o1).expect("wf");
    assert_eq!(run(&c1, Dir::Forward, 4, 4, &[1, 0]), Err(Stop::Parked));

    let (o2, r2) = pebble_with_park(
        &bad,
        &[0, u32::MAX],
        &PebbleCost {
            op: 64,
            bit: 1,
            ..PebbleCost::default()
        },
        &ParkPrice::uniform(1, 0),
    );
    assert_eq!(o2, bad);
    assert_eq!((r2.burns, r2.peak_parks, r2.zero_parks), (0, 0, 0));

    // 2. Existing `park` held across an `if` branch: `b` is already parked inside
    // both arms (must NOT be double-parked!), while `cond` and `c` are live and
    // idle across the 5 updates in `then` (both use peak `park` in a non-entry block).
    let parked_if = lowered(
        "cond a b c
         procedure main
           park b;
           if cond then
             a += 1; a += 2; a += 3; a += 4; a += 5
           else
             a += 6
           fi cond;
           wake b",
    );
    let (o3, r3) = park_idle(&parked_if, &[0, 0, 0, u32::MAX], &ParkPrice::uniform(1, 2));
    assert_clean(&o3);
    assert_eq!((r3.peak_parks, r3.zero_parks), (2, 0), "{r3:?}");
    assert!(r3.cost_after < r3.cost_before, "{r3:?}");
    let _ = agree(&parked_if, &o3, 4, &[vec![1, 10, 7, 0], vec![0, 10, 7, 0]]);

    // 3. `swap(a, z)` swaps `known_zero` between `a` and `z`, and custom pricing
    // where `parkz` is costlier than peak `park` picks the cheaper peak mode.
    let swapped = lowered(
        "a z w
         procedure main
           a <=> z;
           w += 1; w += 2; w += 3; w += 4; w += 5",
    );
    let (os, rs) = park_idle(&swapped, &[0, u32::MAX, 0], &ParkPrice::uniform(1, 2));
    assert_clean(&os);
    // After `a <=> z`: `a` is known-zero (`parkz`), `z` is non-zero live (`park`).
    assert_eq!((rs.peak_parks, rs.zero_parks), (1, 1), "{rs:?}");
    let _ = agree(&swapped, &os, 4, &[vec![42, 0, 9], vec![0, 0, 0]]);
    let dear_parkz = ParkPrice {
        idle_step: 1,
        park_cost: 1,
        wake_cost: 1,
        parkz_cost: 50,
        wakez_cost: 50,
    };
    let (op, rp) = park_idle(&swapped, &[0, u32::MAX, 0], &dear_parkz);
    assert_clean(&op);
    assert_eq!((rp.peak_parks, rp.zero_parks), (2, 0), "{rp:?}");
    let _ = agree(&swapped, &op, 4, &[vec![42, 0, 9]]);
}

#[test]
fn shared_zero_track_handles_swap_park_wake_in_pebble_and_extreme_prices() {
    let cheap = PebbleCost {
        op: 64,
        bit: 1,
        ..PebbleCost::default()
    };

    // 1. `swap(a, z)` transfers `known_zero` to `a`, so `pebble` burns `a`'s clean tail.
    let swap_chain = lowered(
        "a z out
         procedure main
           a <=> z;
           a ^= z + 7;
           out ^= a;
           a ^= z + 7",
    );
    let (os, rs) = pebble(&swap_chain, &[0, u32::MAX, 0], &cheap);
    assert_clean(&os);
    assert_eq!((rs.regions, rs.burns), (1, 1), "{rs:?}");
    let _ = agree(
        &swap_chain,
        &os,
        4,
        &[vec![0, 0, 0], vec![42, 0, 9], vec![u32::MAX, 0, 1]],
    );

    // 2. Peak `park`/`wake` preserves `known_zero`, so `pebble` burns the following tail.
    let parked_chain = lowered(
        "x a out
         procedure main
           park a;
           out += x;
           wake a;
           a ^= x + 3;
           out ^= a;
           a ^= x + 3",
    );
    let (op, rp) = pebble(&parked_chain, &[0, u32::MAX, 0], &cheap);
    assert_clean(&op);
    assert_eq!((rp.regions, rp.burns), (1, 1), "{rp:?}");
    let _ = agree(
        &parked_chain,
        &op,
        4,
        &[vec![0, 0, 0], vec![13, 0, 5], vec![u32::MAX, 0, 7]],
    );

    // 3. Extreme `u64::MAX` prices must never overflow `i128` or violate invariants.
    let max_park = ParkPrice {
        idle_step: u64::MAX,
        park_cost: u64::MAX,
        wake_cost: u64::MAX,
        parkz_cost: u64::MAX,
        wakez_cost: u64::MAX,
    };
    let max_pebble = PebbleCost {
        op: u64::MAX,
        bit: u64::MAX,
        memory: u64::MAX,
        control: u64::MAX,
    };
    let (om, rm) = pebble_with_park(
        &lowered(DOT_PRODUCT),
        &DOT_PRODUCT_ZERO,
        &max_pebble,
        &max_park,
    );
    assert_clean(&om);
    assert_monotone(&rm);
}

fn join_items(items: impl IntoIterator<Item = String>, sep: &str) -> String {
    items.into_iter().collect::<Vec<_>>().join(sep)
}

#[test]
fn park_idle_caps_to_max_resident_by_savings_and_counts_preexisting_targets() {
    let vars = join_items((0..25).map(|i| format!("v{i}")), " ");
    let step5 = join_items((1..=5).map(|k| format!("v0 += {k}")), "; ");
    let src = format!("{vars}\nprocedure main\n  {step5}; v1 += 1; v2 += 1; {step5}");
    let m = lowered(&src);
    let price = ParkPrice::uniform(1, 2);
    let (out, rep) = park_idle(&m, &[], &price);
    assert_clean(&out);
    assert_eq!(rep.peak_parks, MAX_RESIDENT);
    assert_eq!(park_targets(&out), (3..=23).collect::<Vec<_>>());
    assert!(recant_backend::compile(&wf::check(&out).expect("wf")).is_ok());
    let start: Vec<u32> = (0..25).map(|i| i + 10).collect();
    let ends = agree(&m, &out, 4, std::slice::from_ref(&start));
    let c_out = wf::check(&out).expect("wf");
    assert_eq!(
        run(&c_out, Dir::Backward, 4, 4, ends[0].as_ref().expect("ok")),
        Ok(start)
    );
    let (idem, irep) = park_idle(&out, &[], &price);
    assert_eq!((irep.peak_parks, irep.zero_parks), (0, 0));
    assert_eq!(idem, out);

    let pre_src = format!(
        "{vars}\nprocedure helper\n  park v2; v0 += 1; wake v2\n\
         procedure main\n  park v1; {step5}; {step5}; wake v1; call helper"
    );
    let pre = lowered(&pre_src);
    let (pout, prep) = park_idle(&pre, &[], &price);
    assert_clean(&pout);
    assert_eq!(prep.peak_parks, MAX_RESIDENT - 1);
    assert_eq!(park_targets(&pout), (1..=21).collect::<Vec<_>>());
    assert!(recant_backend::compile(&wf::check(&pout).expect("wf")).is_ok());

    for k in [MAX_RESIDENT, MAX_RESIDENT + 1] {
        let pk = join_items((1..=k).map(|i| format!("park v{i}")), "; ");
        let wk = join_items((1..=k).rev().map(|i| format!("wake v{i}")), "; ");
        let full = lowered(&format!(
            "{vars}\nprocedure main\n  {pk}; {step5}; {step5}; {wk}"
        ));
        let (fout, frep) = park_idle(&full, &[], &price);
        assert_eq!((frep.peak_parks, frep.zero_parks), (0, 0));
        assert_eq!(fout, full);
    }
}
