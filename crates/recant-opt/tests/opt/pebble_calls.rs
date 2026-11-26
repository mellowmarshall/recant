//! Pass 2, slice 2 (issue #26, `recant_opt::pebble` + `call_ancilla`):
//! `call p; ...; uncall p` clean-ancilla uncomputation pairs on real programs
//! (`dot_product.rc`, `nested_locals.rc`, `arx_hash.rc`), negative soundness
//! counterexamples (dirty live variable mutation, intermediate interference,
//! memory/flag callees), hybrid multi-call pricing, and combined update-chain
//! + call-pair blocks.

use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_opt::pebble::{PebbleCost, Pebbled, pebble};

const DOT_PRODUCT: &str = include_str!("../../../../spec/lang/examples/dot_product.rc");
const NESTED_LOCALS: &str = include_str!("../../../../spec/lang/examples/scoped/nested_locals.rc");
const ARX_HASH: &str = include_str!("../../../../spec/lang/examples/scoped/arx_hash.rc");

fn lowered(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

fn burns(m: &Module) -> usize {
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Burn,
                    ..
                }
            )
        })
        .count()
}

fn calls(m: &Module) -> Vec<(Dir, usize)> {
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter_map(|i| match i {
            Instr::Call { dir, proc, .. } => Some((*dir, *proc)),
            _ => None,
        })
        .collect()
}

fn never_worse(r: &Pebbled) {
    assert!(r.cost <= r.all_recant.min(r.all_burn), "{r:?}");
}

fn agree(a: &Module, b: &Module, fuel: u32, starts: &[Vec<u32>]) -> Vec<Result<Vec<u32>, Stop>> {
    let (x, y) = (wf::check(a).expect("wf"), wf::check(b).expect("wf"));
    starts
        .iter()
        .map(|st| {
            let (p, q) = (
                run(&x, Dir::Forward, fuel, fuel, st),
                run(&y, Dir::Forward, fuel, fuel, st),
            );
            assert_eq!(p, q, "start {st:?}\n{}", recant_mir::print::print(b));
            q
        })
        .collect()
}

#[test]
fn dot_product_call_uncall_pair_burns_by_price_and_keeps_parity() {
    let m = lowered(DOT_PRODUCT);
    let zero = [0, 0, 0, 0, 0, 0, u32::MAX, 0];
    let starts = vec![
        vec![1, 2, 3, 4, 5, 6, 0, 0],
        vec![0, 0, 0, 0, 0, 0, 0, 99],
        vec![u32::MAX, 1, 7, 3, u32::MAX, 0x8000_0000, 0, 0xdead_beef],
        vec![10, 20, 30, 40, 50, 60, 0, 0x1234_5678],
    ];

    // dot has 3 MAC updates: burn_ratio(2) (burn = 2 ops < 3 ops) replaces uncall dot with burn x6.
    let (cheap, rc) = pebble(&m, &zero, &PebbleCost::burn_ratio(2));
    never_worse(&rc);
    assert_eq!(
        (rc.regions, rc.burns, burns(&cheap), rc.removed),
        (1, 1, 1, 3),
        "{rc:?}"
    );
    assert!(rc.cost < rc.all_recant && rc.cost == rc.all_burn, "{rc:?}");
    assert_eq!(calls(&cheap), vec![(Dir::Forward, 0)]);
    let ends = agree(&m, &cheap, 4, &starts);
    assert_eq!(ends[0], Ok(vec![1, 2, 3, 4, 5, 6, 0, 32]));

    // Tie at burn_ratio(3) (burn = 3 ops == 3 ops) and default (32 ops) keep uncall dot.
    for price in [PebbleCost::burn_ratio(3), PebbleCost::default()] {
        let (dear, rd) = pebble(&m, &zero, &price);
        never_worse(&rd);
        assert_eq!((rd.regions, rd.burns, burns(&dear)), (1, 0, 0), "{rd:?}");
        assert_eq!(dear, m);
    }

    // Without x6 in the entry contract, dot's uncall cannot be replaced.
    let (off, ro) = pebble(&m, &[], &PebbleCost::burn_ratio(1));
    assert_eq!((ro.regions, ro.burns), (0, 0), "{ro:?}");
    assert_eq!(off, m);
}

#[test]
fn nested_locals_burns_only_acc_and_preserves_local_sassert() {
    let m = lowered(NESTED_LOCALS);
    // Only `acc` (slot 2) is in the contract; `t` (4) and `u` (5) are zero-bracketed inside `sq`.
    let zero = [0, 0, u32::MAX, 0, 0, 0];
    let starts = vec![
        vec![3, 4, 0, 0, 0, 0],
        vec![3, 4, 0, 1, 0, 0],
        vec![0, 0, 0, 0xabcd_ef01, 0, 0],
        vec![0xffff_ffff, 0x8000_0001, 0, 7, 0, 0],
        // Non-zero local slots: `call sq` stops with SAssert and must still stop after pebbling.
        vec![3, 4, 0, 0, 0, 5],
        vec![3, 4, 0, 0, 9, 0],
    ];

    // sq has 5 updates: burn_ratio(4) replaces uncall sq with a single `burn acc`.
    let (cheap, rc) = pebble(&m, &zero, &PebbleCost::burn_ratio(4));
    never_worse(&rc);
    assert_eq!(
        (rc.regions, rc.burns, burns(&cheap), rc.removed),
        (1, 1, 1, 5),
        "{rc:?}"
    );
    assert!(rc.cost < rc.all_recant && rc.cost == rc.all_burn, "{rc:?}");
    assert_eq!(calls(&cheap), vec![(Dir::Forward, 0)]);
    let ends = agree(&m, &cheap, 4, &starts);
    assert_eq!(ends[0], Ok(vec![3, 4, 0, 25, 0, 0]));
    assert_eq!(ends[4], Err(Stop::Assert));
    assert_eq!(ends[5], Err(Stop::Assert));

    // At tie (5 ops) or dearer, reversible uncall sq stays.
    for price in [PebbleCost::burn_ratio(5), PebbleCost::default()] {
        let (dear, rd) = pebble(&m, &zero, &price);
        never_worse(&rd);
        assert_eq!((rd.regions, rd.burns), (1, 0), "{rd:?}");
        assert_eq!(dear, m);
    }
}

#[test]
fn arx_hash_refuses_live_inputs_and_burns_when_h_k_are_clean_ancillas() {
    let m = lowered(ARX_HASH);
    // Live h, k (only loop index r is zero): MUST NOT replace uncall mix with burn!
    let live_zero = [0, 0, 0, u32::MAX];
    let (kept, rk) = pebble(&m, &live_zero, &PebbleCost { op: 64, bit: 1 });
    assert_eq!((rk.regions, rk.burns), (0, 0), "{rk:?}");
    assert_eq!(kept, m);
    let _ = agree(
        &m,
        &kept,
        8,
        &[vec![1, 2, 0, 0], vec![0, 0, 0, 0], vec![7, 9, 5, 0]],
    );

    // Clean ancilla h, k: mix modifies {h, k} (not r), costing 33 data ops vs 2 burns (20 ops).
    let clean_zero = [u32::MAX, u32::MAX, 0, u32::MAX];
    let (burned, rb) = pebble(&m, &clean_zero, &PebbleCost::burn_ratio(10));
    never_worse(&rb);
    assert_eq!(
        (rb.regions, rb.burns, burns(&burned), rb.removed),
        (1, 2, 2, 33),
        "{rb:?}"
    );
    assert!(rb.cost < rb.all_recant && rb.cost == rb.all_burn, "{rb:?}");
    let ends_ok = agree(&m, &burned, 8, &[vec![0, 0, 0, 0], vec![0, 0, 42, 0]]);
    assert_eq!(ends_ok[0], Ok(vec![0, 0, 2_046_664_826, 0]));
    // SFuel at fuel 7 inside call mix is preserved.
    let ends_fuel = agree(&m, &burned, 7, &[vec![0, 0, 0, 0]]);
    assert_eq!(ends_fuel[0], Err(Stop::Fuel));

    // At default price (2 burns = 64 ops > 33 ops), uncall mix stays.
    let (dear, rd) = pebble(&m, &clean_zero, &PebbleCost::default());
    never_worse(&rd);
    assert_eq!((rd.regions, rd.burns), (1, 0), "{rd:?}");
    assert_eq!(dear, m);
}

#[test]
fn unsound_call_pairs_are_never_replaced_with_burn() {
    let cheap = PebbleCost { op: 64, bit: 1 };

    // 1. Callee mutates live variable `x` AND clean ancilla `acc`.
    let dirty_live = lowered(
        "x acc z
         procedure dirty
           x += 1;
           acc += x * x
         procedure main
           call dirty;
           z ^= acc;
           uncall dirty",
    );
    let (o1, r1) = pebble(&dirty_live, &[0, u32::MAX, 0], &cheap);
    assert_eq!((r1.regions, r1.burns), (0, 0), "mutates live x: {r1:?}");
    assert_eq!(o1, dirty_live);
    let _ = agree(&dirty_live, &o1, 4, &[vec![5, 0, 0], vec![0, 0, 9]]);

    // 2. Intermediate instruction mutates an input `x0` read by `dot`.
    let mutates_input = lowered(
        "x0 x1 acc z
         procedure p
           acc += x0 * x1
         procedure main
           call p;
           x0 += 1;
           z ^= acc;
           uncall p",
    );
    let (o2, r2) = pebble(&mutates_input, &[0, 0, u32::MAX, 0], &cheap);
    assert_eq!((r2.regions, r2.burns), (0, 0), "mutates read input: {r2:?}");
    assert_eq!(o2, mutates_input);

    // 3. Intermediate instruction mutates the ancilla `acc` itself.
    let mutates_ancilla = lowered(
        "x0 x1 acc z
         procedure p
           acc += x0 * x1
         procedure main
           call p;
           acc += 1;
           z ^= acc;
           uncall p",
    );
    let (o3, r3) = pebble(&mutates_ancilla, &[0, 0, u32::MAX, 0], &cheap);
    assert_eq!((r3.regions, r3.burns), (0, 0), "mutates ancilla: {r3:?}");
    assert_eq!(o3, mutates_ancilla);

    // 4. Callee writes data memory (`EXCH`).
    let mem_callee = lowered(
        "a acc z
         procedure p
           acc <=> m[a]
         procedure main
           call p;
           z ^= acc;
           uncall p",
    );
    let (o4, r4) = pebble(&mem_callee, &[0, u32::MAX, 0], &cheap);
    assert_eq!((r4.regions, r4.burns), (0, 0), "mem callee: {r4:?}");
    assert_eq!(o4, mem_callee);

    // 5. Callee uses park/wake flags.
    let flag_callee = lowered(
        "x acc z
         procedure p
           park x;
           acc += 7;
           wake x
         procedure main
           call p;
           z ^= acc;
           uncall p",
    );
    let (o5, r5) = pebble(&flag_callee, &[0, u32::MAX, 0], &cheap);
    assert_eq!((r5.regions, r5.burns), (0, 0), "flag callee: {r5:?}");
    assert_eq!(o5, flag_callee);
}

#[test]
fn hybrid_call_pairs_and_mixed_update_chain_beat_both_baselines() {
    // `small` costs 1 op; `big` costs 6 ops. At burn_ratio(3), hybrid burns
    // ONLY `uncall big` and keeps `uncall small`, strictly beating both
    // all-recant and all-burn.
    let hybrid = lowered(
        "x a b out
         procedure small
           a += x
         procedure big
           b += a + 1;
           b += a + 2;
           b += a + 3;
           b += a + 4;
           b += a + 5;
           b += a + 6
         procedure main
           call small;
           call big;
           out ^= b;
           uncall big;
           out ^= a;
           uncall small",
    );
    let zero = [0, u32::MAX, u32::MAX, 0];
    let (o, r) = pebble(&hybrid, &zero, &PebbleCost::burn_ratio(3));
    never_worse(&r);
    assert_eq!(
        (r.regions, r.burns, burns(&o), r.removed),
        (2, 1, 1, 6),
        "{r:?}"
    );
    assert!(r.cost < r.all_recant && r.cost < r.all_burn, "{r:?}");
    let _ = agree(
        &hybrid,
        &o,
        4,
        &[vec![0, 0, 0, 0], vec![5, 0, 0, 9], vec![u32::MAX, 0, 0, 1]],
    );

    // Mixed block: call/uncall pair followed by an update-chain ancilla on the
    // same restored slot `acc` (still known 0 after `uncall p` / `burn acc`).
    let mixed = lowered(
        "x acc out
         procedure p
           acc += x * x;
           acc += x + 3;
           acc += x + 5
         procedure main
           call p;
           out ^= acc;
           uncall p;
           acc ^= x + 1;
           out ^= acc;
           acc ^= x + 1",
    );
    let (om, rm) = pebble(&mixed, &[0, u32::MAX, 0], &PebbleCost::burn_ratio(2));
    never_worse(&rm);
    assert_eq!(rm.regions, 2, "{rm:?}");
    // Call pair saves 3 ops (> 2 ops -> burned); update-chain tail saves 1 op (< 2 ops -> kept).
    assert_eq!((rm.burns, burns(&om), rm.removed), (1, 1, 3), "{rm:?}");
    assert!(rm.cost < rm.all_recant && rm.cost < rm.all_burn, "{rm:?}");
    let _ = agree(
        &mixed,
        &om,
        4,
        &[vec![0, 0, 0], vec![7, 0, 11], vec![0x8000_0001, 0, 3]],
    );

    // Back-to-back nested uncalls both burned: exercises transitive SSA value
    // substitution across adjacent removed calls.
    let nested_both = lowered(
        "x a b out
         procedure outer
           a += x + 1;
           a += x + 2;
           a += x + 3
         procedure inner
           b += a + 4;
           b += a + 5;
           b += a + 6
         procedure main
           call outer;
           call inner;
           out ^= b;
           uncall inner;
           uncall outer",
    );
    let (ob, rb) = pebble(
        &nested_both,
        &[0, u32::MAX, u32::MAX, 0],
        &PebbleCost::burn_ratio(2),
    );
    never_worse(&rb);
    assert_eq!(
        (rb.regions, rb.burns, burns(&ob), rb.removed),
        (2, 2, 2, 6),
        "{rb:?}"
    );
    assert!(rb.cost < rb.all_recant && rb.cost == rb.all_burn, "{rb:?}");
    let _ = agree(
        &nested_both,
        &ob,
        4,
        &[vec![0, 0, 0, 0], vec![5, 0, 0, 9], vec![u32::MAX, 0, 0, 1]],
    );
}
