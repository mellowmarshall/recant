use super::LIFTED;
use crate::support;
use recant_lift::llvm::{Function, Op, Operand, Term};
use recant_lift_kernels as k;
use std::collections::BTreeSet;
use support::{check, lifted, words};

#[test]
fn signed_operators_match_native() {
    let l = lifted("kernels::ops_signed");
    let w = words(500, 11);
    for i in 0..w.len() {
        let (a, b, s) = (
            w[i],
            w[(i * 5 + 3) % w.len()],
            w[(i * 11 + 1) % w.len()] % 40,
        );
        let want = k::ops_signed(a as i32, b as i32, s) as u32;
        check(&l, "ops_signed", &[a, b, s], want, 1);
    }
}

#[test]
fn unsigned_operators_match_native() {
    let l = lifted("kernels::ops_unsigned");
    let w = words(500, 12);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 3 + 7) % w.len()]);
        for n in [w[(i * 17) % w.len()], i as u32 % 70] {
            check(&l, "ops_unsigned", &[a, b, n], k::ops_unsigned(a, b, n), 1);
        }
    }
    for e in support::EDGES {
        check(&l, "ops_unsigned", &[e, e, e], k::ops_unsigned(e, e, e), 1);
    }
}

#[test]
fn narrow_operators_match_native() {
    let l = lifted("kernels::ops_narrow");
    let w = words(300, 13);
    for (i, x) in w.iter().enumerate() {
        let b = (x >> 8) as u16;
        for a in [*x as u8, i as u8, 0x80, 0xff] {
            let n = w[(i * 7) % w.len()] % 48;
            let want = k::ops_narrow(a, b as i16, n) as u16;
            check(
                &l,
                "ops_narrow",
                &[u32::from(a), u32::from(b), n],
                u32::from(want),
                1,
            );
        }
    }
}

#[test]
fn a_loop_after_a_join_matches_native() {
    let l = lifted("kernels::ops_join_loop");
    let w = words(300, 15);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 5 + 2) % w.len()]);
        for n in [0, 1, 2, 3, 7, 40] {
            let want = k::ops_join_loop(a, b, n);
            check(&l, "ops_join_loop", &[a, b, n], want, n.max(1));
        }
    }
}

#[test]
fn loop_operators_match_native() {
    let l = lifted("kernels::ops_loop");
    let w = words(300, 14);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 3 + 1) % w.len()]);
        for n in [0, 1, 2, 3, 5, 9, 40] {
            check(&l, "ops_loop", &[a, b, n], k::ops_loop(a, b, n), n.max(1));
        }
    }
}

#[test]
fn compare_operators_match_native() {
    let l = lifted("kernels::ops_compare");
    let w = words(300, 15);
    for i in 0..w.len() {
        let (a, x) = (w[i], w[(i * 7 + 2) % w.len()]);
        let (b, y) = match i % 2 {
            0 => (a, x),
            _ => (w[(i * 5 + 1) % w.len()], w[(i * 3 + 4) % w.len()]),
        };
        let want = k::ops_compare(a, b, x as i32, y as i32);
        check(&l, "ops_compare", &[a, b, x, y], want, 1);
    }
}

#[test]
fn shift8_operators_match_native() {
    let l = lifted("kernels::ops_shift8");
    for a in 0..=255u8 {
        for n in [0, 1, 3, 7, 8, 9, 200, a] {
            let want = k::ops_shift8(a, n);
            check(
                &l,
                "ops_shift8",
                &[u32::from(a), u32::from(n)],
                u32::from(want),
                1,
            );
        }
    }
}

#[test]
fn funnel_operators_match_native() {
    let l = lifted("kernels::ops_funnel");
    let w = words(300, 16);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 9 + 5) % w.len()]);
        for n in [0, 1, 31, 32, 33, w[(i * 4) % w.len()]] {
            check(&l, "ops_funnel", &[a, b, n], k::ops_funnel(a, b, n), 1);
        }
    }
}

#[test]
fn in_place_near_misses_keep_their_ancillas() {
    let l = lifted("kernels::ops_inplace");
    let f = recant_lift::parse::function(support::ir::ir_host(), "kernels::ops_inplace")
        .expect("reads");
    let inputs: Vec<&str> = l.program.vars[..2]
        .iter()
        .map(|v| v.text.as_str())
        .collect();
    let mut seen: Vec<&str> = inputs.clone();
    let mut in_place = Vec::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        let Some(x) = l.values.get(&i.name).map(String::as_str) else {
            in_place.push((l.rules[&i.name], false));
            continue;
        };
        in_place.push((l.rules[&i.name], seen.contains(&x)));
        seen.push(x);
    }
    println!("ops_inplace: {in_place:?}");
    for (rule, inp) in &in_place {
        if ["mul", "and", "fshl"].contains(rule) {
            assert!(!inp, "{rule} in place");
        }
    }
    let first_add = in_place.iter().find(|(r, _)| *r == "add");
    assert_eq!(
        first_add,
        Some(&("add", false)),
        "the add of two live words"
    );
    assert!(
        in_place.iter().filter(|(_, p)| *p).count() >= 2,
        "{in_place:?}"
    );
    let w = words(200, 21);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 7 + 3) % w.len()]);
        check(&l, "ops_inplace", &[a, b], k::ops_inplace(a, b), 1);
    }
}

#[test]
fn sext_operators_match_native() {
    let l = lifted("kernels::ops_sext");
    for (i, x) in words(200, 17).into_iter().enumerate() {
        for c in [0u8, 1, 0x7f, 0x80, 0xff, i as u8] {
            for b in [false, true] {
                let want = k::ops_sext(b, c as i8, x as i32) as u32;
                check(&l, "ops_sext", &[u32::from(b), u32::from(c), x], want, 1);
            }
        }
    }
}

#[test]
fn minmax_operators_match_native() {
    let l = lifted("kernels::ops_minmax");
    let w = words(400, 18);
    for i in 0..w.len() {
        let (x, y) = (w[i], w[(i * 11 + 3) % w.len()]);
        let (a, b, c, d) = (
            x as u8,
            (x >> 8) as u8,
            (y & 0xffff) as u16,
            (y >> 16) as u16,
        );
        let b = if i % 4 == 0 { a } else { b };
        let want = k::ops_minmax(a as i8, b as i8, c, d);
        let args = [u32::from(a), u32::from(b), u32::from(c), u32::from(d)];
        check(&l, "ops_minmax", &args, want, 1);
    }
}

#[test]
fn branch_operators_match_native() {
    let l = lifted("kernels::ops_branches");
    let w = words(400, 19);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 3 + 2) % w.len()]);
        for c in [0, 1, 100, 101, w[(i * 7 + 1) % w.len()]] {
            check(&l, "ops_branches", &[a, b, c], k::ops_branches(a, b, c), 1);
        }
    }
}

#[test]
fn nested_loops_match_native() {
    let l = lifted("kernels::ops_loops");
    let w = words(60, 20);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 5 + 1) % w.len()]);
        for n in [0, 1, 2, 3, 7, 8, 9, 15, 16, 17, 33] {
            check(&l, "ops_loops", &[a, b, n], k::ops_loops(a, b, n), n.max(1));
        }
    }
}

const REQUIRED: &[&str] = &[
    "Add.i32",
    "Sub.i32",
    "Mul.i32",
    "Mul.i8",
    "Mul.i16",
    "Xor.i1",
    "And.i1",
    "Or.i1",
    "Shl.i32.var",
    "Lshr.i32.var",
    "Ashr.i32.var",
    "Shl.i8.var",
    "Lshr.i8.var",
    "Ashr.i8.var",
    "Ashr.i32",
    "Ashr.i16",
    "icmp.Eq",
    "icmp.Ne",
    "icmp.Ugt",
    "icmp.Uge",
    "icmp.Ult",
    "icmp.Ule",
    "icmp.Sgt",
    "icmp.Sge",
    "icmp.Slt",
    "icmp.Sle",
    "select",
    "sext.i1",
    "sext.i8",
    "zext.i1",
    "zext.i8",
    "trunc.i32",
    "Fshl.i32.rot",
    "Fshl.i32.rot.var",
    "Fshr.i32.rot.var",
    "Fshl.i32.funnel.var",
    "Fshl.i16.rot.var",
    "Smin.i8",
    "Smax.i8",
    "Umin.i16",
    "Umax.i16",
    "Smin.i32",
    "Smax.i32",
    "Umin.i32",
    "Umax.i32",
    "phi",
    "branch",
    "loop-exits-on-true",
    "loop-continues-on-true",
];

fn features(f: &Function) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for b in &f.blocks {
        if !b.phis.is_empty() {
            out.insert("phi".to_string());
        }
        if let Term::CondBr(_, t, e) = &b.term {
            out.insert(match (*t == b.label, *e == b.label) {
                (true, _) => "loop-continues-on-true".to_string(),
                (_, true) => "loop-exits-on-true".to_string(),
                _ => "branch".to_string(),
            });
        }
        for i in &b.insts {
            let local = |o: &Operand| matches!(o, Operand::Local(_));
            out.insert(match &i.op {
                Op::Bin(op, _, y) => {
                    let var = matches!(
                        op,
                        recant_lift::llvm::Bin::Shl
                            | recant_lift::llvm::Bin::Lshr
                            | recant_lift::llvm::Bin::Ashr
                    ) && local(y);
                    format!("{op:?}.i{}{}", i.width, if var { ".var" } else { "" })
                }
                Op::Icmp(p, ..) => format!("icmp.{p:?}"),
                Op::Select(..) => "select".to_string(),
                Op::Zext(_) => format!("zext.i{}", i.arg_width),
                Op::Sext(_) => format!("sext.i{}", i.arg_width),
                Op::Trunc(_) => format!("trunc.i{}", i.arg_width),
                Op::Freeze(_) => "freeze".to_string(),
                Op::Load(..) => "load".to_string(),
                Op::Store(..) => "store".to_string(),
                Op::Call(..) => "call".to_string(),
                Op::Div(d, _, y) => {
                    format!("{d:?}.i{}{}", i.width, if local(y) { ".var" } else { "" })
                }
                Op::Intrinsic(g, a) => {
                    let shape = match a.len() {
                        3 if a[0] == a[1] => ".rot",
                        3 => ".funnel",
                        _ => "",
                    };
                    let var = if a.len() == 3 && local(&a[2]) {
                        ".var"
                    } else {
                        ""
                    };
                    format!("{g:?}.i{}{shape}{var}", i.width)
                }
            });
        }
    }
    out
}

#[test]
fn the_fixture_reaches_every_operator_family() {
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    let mut got = BTreeSet::new();
    for name in LIFTED {
        let f = recant_lift::parse::function_gated(&gated, name).expect("parses");
        got.extend(features(&f));
    }
    let missing: Vec<&str> = REQUIRED
        .iter()
        .copied()
        .filter(|r| !got.contains(*r))
        .collect();
    assert!(
        missing.is_empty(),
        "the fixture's IR no longer reaches {missing:?}"
    );
}
