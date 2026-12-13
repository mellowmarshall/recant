//! Joint multi-loop pass caps and 0-pass loop pruning in `recant_mir::cost`
//! (#470): forward compute (`guard_vars`) and backward uncompute (`exit_vars`)
//! halves capped independently, `heaviest` and `passes` accounting exact,
//! single-loop caps respected when tighter, 0-pass loops and dead tails
//! pruned, and invalid (shared or nested) counters safely ignored.

use recant_mir::cost::{CLASS_COUNT, Events, Joint, Plan, Step, infer, statement, under, writes};
use recant_mir::interp::{Ran, Site, State, run_seen};
use recant_mir::ir::{Dir, Module};
use recant_mir::lower::lower;
use recant_mir::wf;

fn module(src: &str) -> Module {
    let m = lower(&recant_syntax::parse(src).expect("parses")).expect("lowers");
    wf::check(&m).expect("well formed");
    m
}

fn own_of(m: &Module) -> Vec<[u64; CLASS_COUNT]> {
    let costs = infer(m);
    m.main
        .blocks
        .iter()
        .enumerate()
        .map(|(b, blk)| {
            let mut e = Events::end();
            for (k, i) in blk.body.iter().enumerate() {
                e = e.plus(
                    statement(i, Site::Instr(b, k), &|q| costs.procs.get(q).cloned())
                        .expect("bounded"),
                );
            }
            e.0
        })
        .collect()
}

fn assert_plan_consistent(m: &Module, caps: &[(usize, u64)], joints: &[Joint]) -> Events {
    let w = writes(m);
    let own = own_of(m);
    let plan = Plan::capped_joint(&m.main, Dir::Forward, &w, caps, joints).expect("plan");
    let worst = plan.worst(&own);
    for k in 0..6 {
        let step_sum: u64 = plan
            .heaviest(&own, k)
            .into_iter()
            .map(|s| match s {
                Step::Block(b) => own[b][k],
                Step::Loop { events, .. } => events,
            })
            .sum();
        assert_eq!(step_sum, worst[k], "heaviest sum for class {k}");

        let pass_counts = plan.block_passes(&own, k, m.main.blocks.len());
        let pass_sum: u64 = pass_counts
            .iter()
            .enumerate()
            .map(|(b, &t)| t.saturating_mul(own[b][k]))
            .sum();
        assert_eq!(pass_sum, worst[k], "passes sum for class {k}");
    }
    let u = under(m, &infer(m), caps, joints).expect("under");
    assert_eq!(u, Events(worst));
    u
}

fn measure_run(m: &Module, start: &[u32]) -> Events {
    let c = wf::check(m).expect("checked");
    let st = State::flat(m.vars.len(), start).expect("store");
    let mut total = Events::default();
    let end = run_seen(&c, Dir::Forward, 100_000, u32::MAX, st, |s| {
        total = total.plus(match s.ran {
            Ran::Instr(i) => Events::of(i),
            Ran::End(_) => Events::end(),
        });
    });
    end.expect("run finishes");
    total
}

/// Bennett compute-copy-uncompute `main`: loop 0 (`c0`) and heavier loop 1
/// (`c1`) run forward (`guard_vars`) then mirror backward (`exit_vars`).
const BENNETT_TWO_LOOPS: &str = "
c0 c1 rem0 rem1 acc extra out

procedure main
  from c0 == 0 do
    c0 += 1;
    rem0 -= 1;
    acc += 3
  loop
    skip
  until rem0 == 0;
  from c1 == 0 do
    c1 += 1;
    rem1 -= 1;
    acc += 5;
    extra += 1
  loop
    skip
  until rem1 == 0;
  out ^= acc;
  from rem1 == 0 do
    extra -= 1;
    acc -= 5;
    rem1 += 1;
    c1 -= 1
  loop
    skip
  until c1 == 0;
  from rem0 == 0 do
    acc -= 3;
    rem0 += 1;
    c0 -= 1
  loop
    skip
  until c0 == 0
";

#[test]
fn joint_cap_bounds_compute_and_uncompute_halves_independently_and_tightly() {
    let m = module(BENNETT_TWO_LOOPS);
    let caps = [(0, 10), (1, 10)];
    let joint = [Joint {
        counters: vec![0, 1],
        n: 12,
    }];

    let no_joint = assert_plan_consistent(&m, &caps, &[]);
    let with_joint = assert_plan_consistent(&m, &caps, &joint);
    assert!(with_joint.within(no_joint) && with_joint != no_joint);

    // Worst real run under joint cap 12 with single caps 10: n0 = 2, n1 = 10
    // (12 passes forward + 12 passes backward = 24 loop passes total).
    let ran = measure_run(&m, &[0, 0, 2, 10, 0, 0, 0]);
    assert_eq!(ran, with_joint, "real run attains joint-capped worst case");

    // Single-loop caps tighter than Joint::n still govern: 4 + 5 = 9 < 20.
    let tight_caps = [(0, 4), (1, 5)];
    let loose_joint = [Joint {
        counters: vec![0, 1],
        n: 20,
    }];
    assert_eq!(
        assert_plan_consistent(&m, &tight_caps, &loose_joint),
        assert_plan_consistent(&m, &tight_caps, &[]),
    );
}

#[test]
fn zero_pass_cap_prunes_loop_and_unreachable_downstream_branch() {
    let src = "
flag c n out

procedure main
  if flag == 0 then
    out += 1
  else
    from c == 0 do
      c += 1;
      out += 100
    loop
      skip
    until c == n;
    out += 500
  fi flag == 0
";
    let m = module(src);
    // When `c` has cap 0, no run enters the else-arm's loop or reaches `out += 500`.
    let u0 = assert_plan_consistent(&m, &[(1, 0)], &[]);
    let ran = measure_run(&m, &[0, 0, 5, 0]);
    assert_eq!(u0, ran, "only the then-arm (out += 1) is reachable");

    // Joint cap n = 0 likewise prunes every loop in its group.
    let uj = assert_plan_consistent(
        &m,
        &[(1, 10)],
        &[Joint {
            counters: vec![1],
            n: 0,
        }],
    );
    assert_eq!(uj, ran);
}

#[test]
fn shared_or_nested_counters_ignore_joint_and_keep_single_loop_bounds() {
    // Two sequential forward loops sharing `c0` (resetting `c0` in between):
    // not 1-to-1 per half, so `Joint` must not unsoundly cap both at `n`.
    let shared = module(
        "
c0 n out
procedure main
  from c0 == 0 do
    c0 += 1;
    out += 1
  loop
    skip
  until c0 == n;
  c0 -= n;
  from c0 == 0 do
    c0 += 1;
    out += 1
  loop
    skip
  until c0 == n
",
    );
    let caps = [(0, 5)];
    let bad_joint = [Joint {
        counters: vec![0],
        n: 5,
    }];
    let got = assert_plan_consistent(&shared, &caps, &bad_joint);
    let single = assert_plan_consistent(&shared, &caps, &[]);
    assert_eq!(got, single);
    let ran = measure_run(&shared, &[0, 5, 0]);
    assert!(ran.within(got));

    // Nested loop counter inside an outer loop: must also ignore `Joint`.
    let nested = module(
        "
outer inner n1 n2 out
procedure main
  from outer == 0 do
    outer += 1;
    from inner == 0 do
      inner += 1;
      out += 1
    loop
      skip
    until inner == n2;
    inner -= n2
  loop
    skip
  until outer == n1
",
    );
    let ncaps = [(0, 4), (1, 3)];
    let njoint = [Joint {
        counters: vec![0, 1],
        n: 7,
    }];
    let ngot = assert_plan_consistent(&nested, &ncaps, &njoint);
    assert_eq!(ngot, assert_plan_consistent(&nested, &ncaps, &[]));
    let nran = measure_run(&nested, &[0, 0, 4, 3, 0]);
    assert!(nran.within(ngot));
}

#[test]
fn joint_cap_picks_divergent_allocations_across_event_classes() {
    // Loop 0 (`c0`): 3 `data` ops and 4 `fanouts` per pass (`x` read four times).
    // Loop 1 (`c1`): 5 `data` ops and 0 `fanouts` per pass (literal operands).
    let m = module(
        "
c0 c1 rem0 rem1 x fan a b d
procedure main
  from c0 == 0 do
    c0 += 1;
    rem0 -= 1;
    fan += (x + x) + (x + x)
  loop
    skip
  until rem0 == 0;
  from c1 == 0 do
    c1 += 1;
    rem1 -= 1;
    a += 1;
    b += 1;
    d += 1
  loop
    skip
  until rem1 == 0
",
    );
    let caps = [(0, 6), (1, 6)];
    let joint = [Joint {
        counters: vec![0, 1],
        n: 8,
    }];
    let got = assert_plan_consistent(&m, &caps, &joint);

    let w = writes(&m);
    let own = own_of(&m);
    let plan = Plan::capped_joint(&m.main, Dir::Forward, &w, &caps, &joint).expect("plan");
    let loop_events = |class: usize| -> Vec<u64> {
        plan.heaviest(&own, class)
            .into_iter()
            .filter_map(|s| match s {
                Step::Loop { events, .. } => Some(events),
                Step::Block(_) => None,
            })
            .collect()
    };
    assert_eq!(
        loop_events(0),
        vec![6, 30],
        "data: 2*3 on loop 0, 6*5 on loop 1"
    );
    assert_eq!(
        loop_events(2),
        vec![24, 0],
        "fanouts: 6*4 on loop 0, 2*0 on loop 1"
    );
    let data_passes = plan.block_passes(&own, 0, m.main.blocks.len());
    let fan_passes = plan.block_passes(&own, 2, m.main.blocks.len());
    let l0_blk = (0..m.main.blocks.len())
        .find(|&b| own[b][2] == 4)
        .expect("loop 0 body");
    let l1_blk = (0..m.main.blocks.len())
        .find(|&b| own[b][0] == 5)
        .expect("loop 1 body");
    assert_eq!((data_passes[l0_blk], data_passes[l1_blk]), (2, 6));
    assert_eq!((fan_passes[l0_blk], fan_passes[l1_blk]), (6, 2));
    let ran_data = measure_run(&m, &[0, 0, 2, 6, 7, 0, 0, 0, 0]);
    let ran_fan = measure_run(&m, &[0, 0, 6, 2, 7, 0, 0, 0, 0]);
    assert!(ran_data.within(got) && ran_fan.within(got));
    assert_eq!(got.0[0], ran_data.0[0], "data bound tight on (2, 6)");
    assert!(got.0[0] > ran_fan.0[0], "data strictly larger than (6, 2)");
    assert_eq!(got.0[2], ran_fan.0[2], "fanouts bound tight on (6, 2)");
    assert!(
        got.0[2] > ran_data.0[2],
        "fanouts strictly larger than (2, 6)"
    );
}
