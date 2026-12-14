use recant_mir::cost::{Events, class, infer, worst_in};
use recant_mir::interp::{Ran, State, Stop, run_seen};
use recant_mir::ir::{BinOp, Dir, Expr, Link, Module, Region};
use recant_mir::{lower, wf};
use std::sync::Arc;

const SOURCE: &str = include_str!("../../../../spec/lang/examples/scoped/loop_inductive.rc");
const XOR: &str = "xor_prefix__buf_xn_xacc";
const BAND: &str = "band_count__band_buf_bn_bbelow_binside";

fn module(source: &str) -> Module {
    lower::lower(&recant_syntax::parse::parse(source).unwrap()).unwrap()
}

fn standalone(source: &str, name: &str) -> Module {
    let mut m = module(source);
    m.main = m.procs.iter().find(|p| p.name == name).unwrap().clone();
    m
}

fn start(m: &Module, slot: &str, n: u32, capacity: usize) -> Vec<u32> {
    let mut words = vec![0; m.vars.len() + capacity];
    words[m.vars.iter().position(|v| v == slot).unwrap()] = n;
    words
}

fn measure(m: &Module, dir: Dir, words: &[u32]) -> (Result<Vec<u32>, Stop>, Events, u64) {
    let checked = wf::check(m).unwrap();
    let state = State::flat(m.vars.len(), words).unwrap();
    let mut events = Events::default();
    let mut tests = 0;
    let result = run_seen(&checked, dir, 32, 32, state, |s| {
        events = events.plus(match s.ran {
            Ran::Instr(i) => Events::of(i),
            Ran::End(link) => {
                if matches!(link, Link::Fork(f) if f.region == Region::Loop) {
                    tests += 1;
                }
                Events::end()
            }
        });
    });
    (result.map(|s| s.words()), events, tests)
}

#[test]
fn array_loop_bounds_count_at_most_nine_top_passes_in_each_direction() {
    for (proc, slot, accesses) in [(XOR, "xn", 1), (BAND, "bn", 2)] {
        let m = standalone(SOURCE, proc);
        let costs = infer(&m);
        for n in [0, 8, 9, u32::MAX] {
            let input = start(&m, slot, n, 16);
            let (outcome, events, tests) = measure(&m, Dir::Forward, &input);
            let bound = worst_in(&m, &costs, None, Dir::Forward).unwrap();
            assert!(events.within(bound), "{proc} {n}: {events:?} {bound:?}");
            assert_eq!(bound.0[4], accesses * 9, "{proc} forward");
            assert_eq!(events.0[4], accesses * u64::from(n.min(8)));
            assert_eq!(tests, u64::from(n.min(8)) + 1);
            let back = outcome.unwrap_or_else(|stop| {
                assert_eq!(stop, Stop::Assert);
                assert!(n > 8);
                input.clone()
            });
            let (outcome, events, tests) = measure(&m, Dir::Backward, &back);
            let bound = worst_in(&m, &costs, None, Dir::Backward).unwrap();
            assert!(events.within(bound), "{proc} {n}: {events:?} {bound:?}");
            assert_eq!(bound.0[4], accesses * 9, "{proc} backward");
            if n <= 8 {
                assert_eq!(outcome.unwrap(), input);
                assert_eq!(events.0[4], accesses * u64::from(n));
                assert_eq!(tests, u64::from(n) + 1);
            } else {
                assert_eq!(outcome, Err(Stop::Assert));
                assert_eq!(events.0[4], 0);
            }
        }
    }
}

fn named(counts: &[(&str, u64)]) -> Events {
    let mut e = Events::default();
    for (c, n) in counts {
        e.0[class(c).unwrap()] = *n;
    }
    e
}

#[test]
fn inferred_event_counts_for_loop_inductive() {
    let m = module(SOURCE);
    let costs = infer(&m);
    for (name, expected) in [
        (
            XOR,
            named(&[
                ("data", 11),
                ("fanouts", 10),
                ("memory", 9),
                ("control", 60),
            ]),
        ),
        (
            BAND,
            named(&[
                ("data", 38),
                ("fanouts", 19),
                ("memory", 18),
                ("control", 150),
            ]),
        ),
    ] {
        let idx = m.procs.iter().position(|proc| proc.name == name).unwrap();
        assert_eq!(costs.of(Some(idx)), &Ok(expected));
    }
    assert_eq!(
        costs.main,
        Ok(named(&[
            ("data", 55_834_574_900),
            ("fanouts", 8_589_934_624),
            ("memory", 27),
            ("control", 77_309_411_561),
        ]))
    );
}

fn assert_exceeds_window(m: &Module, words: &[u32], expected_accesses: u64) {
    let costs = infer(m);
    let mut input = words.to_vec();
    for dir in [Dir::Forward, Dir::Backward] {
        let (outcome, events, tests) = measure(m, dir, &input);
        assert_eq!(events.0[class("memory").unwrap()], expected_accesses);
        assert_eq!(tests, 11);
        let bound = worst_in(m, &costs, None, dir).unwrap();
        assert!(events.within(bound), "{dir:?}: {events:?} {bound:?}");
        input = outcome.unwrap();
    }
    assert_eq!(input, words);
}

#[test]
fn only_checks_on_every_return_can_cap_the_loop() {
    let body = "if j < 8 then acc ^= a[j] else skip fi j < 8";
    let src = SOURCE.replacen("acc ^= a[j]", body, 1);
    let m = standalone(&src, XOR);
    let input = start(&m, "xn", 10, 16);
    assert_exceeds_window(&m, &input, 8);
}

#[test]
fn alternate_labels_and_non_affine_or_stationary_slots_do_not_cap_the_loop() {
    for check_slot in [None, Some("tn"), Some("xacc")] {
        let mut m = standalone(SOURCE, XOR);
        let mut changed = Vec::new();
        for (idx, block) in m.main.blocks.iter_mut().enumerate() {
            let Link::Fork(f) = &mut Arc::make_mut(block).head else {
                continue;
            };
            let Expr::Bin(BinOp::Lt, left, right) = &mut f.cond else {
                continue;
            };
            assert_eq!(right.as_ref(), &Expr::Lit(8));
            changed.push(idx);
            match check_slot {
                None => {
                    **right = Expr::Lit(0);
                }
                Some(name) => {
                    let to_check = m.vars.iter().position(|v| v == name).unwrap();
                    **left = Expr::Val(f.values.at(to_check));
                    **right = Expr::Lit(1);
                }
            }
        }
        assert_eq!(changed.len(), 2);
        if check_slot.is_none() {
            for idx in changed {
                let Link::Fork(f) = &mut Arc::make_mut(&mut m.main.blocks[idx - 3]).tail else {
                    panic!("the bounds check's entry fork");
                };
                assert_eq!(f.cond, Expr::Lit(1));
                f.cond = Expr::Lit(0);
            }
        }
        let input = start(&m, "xn", 10, 16);
        assert_exceeds_window(&m, &input, 10);
    }
}
