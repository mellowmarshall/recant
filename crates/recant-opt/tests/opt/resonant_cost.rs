use crate::pebble_fixtures::lowered;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Link, Module};
use recant_mir::wf;
use recant_opt::resonant_cost::{predicate_branches, score_branch};
use std::sync::Arc;

fn program(body: &str) -> Module {
    lowered(&format!("x y z g\nprocedure main\n {body}\n"))
}

fn parity(a: &Module, b: &Module) {
    let (a, b) = (wf::check(a).unwrap(), wf::check(b).unwrap());
    for g in [0, 1, 2, 31, 0x8000_0000, u32::MAX] {
        for x in [0, 1, 17, 0x8000_0000, u32::MAX] {
            let store = vec![x, x.wrapping_mul(9), !x, g];
            let out = run(&a, Dir::Forward, 100, 100, &store).unwrap();
            assert_eq!(run(&b, Dir::Forward, 100, 100, &store), Ok(out.clone()));
            for c in [&a, &b] {
                assert_eq!(run(c, Dir::Backward, 100, 100, &out), Ok(store.clone()));
            }
            assert_eq!(
                run(&a, Dir::Backward, 100, 100, &store),
                run(&b, Dir::Backward, 100, 100, &store)
            );
        }
    }
}

#[test]
fn predicates_reversible_diamonds_and_preserves_non_boolean_guards() {
    for (body, count) in [
        ("if g then x ^= y else skip fi g", 1),
        ("if g then skip else x -= z fi g", 1),
        ("if y < z then x += y + z else x += 7 fi y < z", 1),
        (
            "y += z; if g then x += y else skip fi g; if g then z ^= x else skip fi g; y -= z",
            2,
        ),
    ] {
        let m = program(body);
        let (out, log) = predicate_branches(&m, 0.25).unwrap();
        assert_eq!(log.len(), count, "{body}");
        assert!(
            out.main
                .blocks
                .iter()
                .all(|b| !matches!(b.tail, Link::Fork(_)))
        );
        assert!(
            !out.main
                .blocks
                .iter()
                .flat_map(|b| &b.body)
                .any(|i| matches!(i, Instr::Flag { .. }))
        );
        for r in log {
            assert!(r.before.modulation_depth > 0.0);
            assert_eq!(r.after.modulation_depth, 0.0);
            assert!(r.after.improves(&r.before));
        }
        parity(&m, &out);
    }
}

#[test]
fn resonant_region_price_prefers_matched_loads() {
    let m = program("x ^= y; z ^= g");
    let code = &m.main.blocks[0].body;
    let same = score_branch(&code[..1], &code[1..]).unwrap();
    let uneven = score_branch(&code[..1], &[]).unwrap();
    assert_eq!(same.modulation_depth, 0.0);
    assert_eq!(uneven.modulation_depth, 1.0);
    assert!(same.penalized_cost < uneven.penalized_cost);
    assert!(same.improves(&uneven));
    assert!(predicate_branches(&m, f64::NAN).is_err());
    assert!(predicate_branches(&m, -0.01).is_err());
}

fn refused(m: &Module) {
    let (out, log) = predicate_branches(m, 0.0).unwrap();
    assert!(log.is_empty());
    assert_eq!(&out, m);
}

#[test]
fn park_barriers_exclude_predication() {
    let m = program("park z; if g then x ^= y else skip fi g; wake z");
    refused(&m);
    for op in [
        "park z; wake z",
        "parkz z; wakez z",
        "burn z",
        "out_commit z",
        "in_exch z",
        "z <=> m[0]",
    ] {
        let m = program(&format!("if g then {op} else x ^= y fi g"));
        assert!(score_branch(&m.main.blocks[1].body, &m.main.blocks[2].body).is_none());
        refused(&m);
    }
}

#[test]
fn preserves_assertions_partial_operands_and_slot_order() {
    for src in [
        "if g then x ^= y else skip fi z",
        "if x then x ^= y else skip fi x",
        "if g then x += y else z += y fi g",
        "if g then x += y else x -= y fi g",
        "if g then x ^= y; x ^= z else skip fi g",
        "if g then x ^= y else x ^= z fi g",
    ] {
        refused(&program(src));
    }
    let mut m = program("if g then x ^= y else skip fi g");
    let Instr::Update { e, .. } = &mut Arc::make_mut(&mut m.main.blocks[1]).body[0] else {
        unreachable!()
    };
    *e = Expr::Bin(BinOp::Div, Box::new(Expr::Lit(1)), Box::new(e.clone()));
    refused(&m);
    let c = wf::check(&m).unwrap();
    assert_eq!(
        run(&c, Dir::Forward, 100, 100, &[1, 0, 2, 1]),
        Err(Stop::Assert)
    );
    assert_eq!(
        run(&c, Dir::Forward, 100, 100, &[1, 0, 2, 0]),
        Ok(vec![1, 0, 2, 0])
    );
    let mut swapped = program("if g then x ^= y else skip fi g");
    let b = Arc::make_mut(&mut swapped.main.blocks[1]);
    let values = b.tail.values().clone();
    let Link::Jump(_, link) = &mut b.tail else {
        unreachable!()
    };
    link.rename(|v| {
        if v == values.at(0) {
            values.at(1)
        } else if v == values.at(1) {
            values.at(0)
        } else {
            v
        }
    });
    refused(&swapped);
}
