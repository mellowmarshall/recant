//! The read-modify-write form (#432, `recant_smt::lift_rmw`) on shapes
//! that #432's review asked for (its "same pointer" check, and forms the
//! store forms do not reach). The near misses: the reading of a load,
//! an add and a store in a row through two pointers that differ in one
//! field of the access (the index, the array, the element it steps from;
//! the base and the length follow the array and the element), against the
//! form lifted from one pointer, refused by name; and the first form's
//! second exchange one word on, refused by the structural check and
//! refuted by `lift-sim`. The shapes: a form before a loop with no store
//! and one after it (so the claims at the loop's entry and back edge
//! carry a memory a form wrote), two
//! forms on one word in a row, and an `add nsw`, each certified.

use crate::stores::{both_in, moved};
use crate::support::stores_ir::rmw_ir;
use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_struct, sim_lift};

/// The lines of [`pair_ir`]'s pointers, by name, each with its index:
/// `t[i & 7]`, `t[(i >> 3) & 7]`, `u[i & 7]`, `t[i & 3]` and `t[1 + (i &
/// 3)]`.
fn pointer(name: &str) -> Vec<&'static str> {
    let k = ["  %m = and i32 %i, 7\n", "  %k = zext nneg i32 %m to i64\n"];
    let k3 = [
        "  %m3 = and i32 %i, 3\n",
        "  %k3 = zext nneg i32 %m3 to i64\n",
    ];
    match name {
        "p" => [
            &k[..],
            &["  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n"],
        ]
        .concat(),
        "r" => vec!["  %r = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %j\n"],
        "q" => [
            &k[..],
            &["  %q = getelementptr inbounds nuw [4 x i8], ptr %u, i64 %k\n"],
        ]
        .concat(),
        "a" => [
            &k3[..],
            &["  %a = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k3\n"],
        ]
        .concat(),
        "o" => [
            &k3[..],
            &[
                "  %t1 = getelementptr inbounds nuw i8, ptr %t, i64 4\n",
                "  %o = getelementptr inbounds nuw [4 x i8], ptr %t1, i64 %k3\n",
            ],
        ]
        .concat(),
        _ => panic!("no pointer {name}"),
    }
}

/// `@f(t: &mut [u32; 8], u: &mut [u32; 8], i, v)`: every index and both
/// pointers first, then `x = load ld; y = x + v; store y, st` in a row,
/// then `u[(i >> 3) & 7] = v` (so both arrays are written in every form).
fn pair_ir(ld: &str, st: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for l in pointer(ld).into_iter().chain(pointer(st)) {
        if !lines.contains(&l) {
            lines.push(l);
        }
    }
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align 4 dereferenceable(32) %t, ptr noalias noundef align 4 dereferenceable(32) %u, i32 noundef %i, i32 noundef %v) {{\nstart:\n  %h = lshr i32 %i, 3\n  %n = and i32 %h, 7\n  %j = zext nneg i32 %n to i64\n  %w = getelementptr inbounds nuw [4 x i8], ptr %u, i64 %j\n{}  %x = load i32, ptr %{ld}, align 4\n  %y = add i32 %x, %v\n  store i32 %y, ptr %{st}, align 4\n  store i32 %v, ptr %w, align 4\n  ret void\n}}\n",
        lines.concat()
    )
}

/// `t[i & 7] += v`, a loop of `i` passes that touches no memory, then
/// `t[(i >> 3) & 7] += 1`: a read-modify-write before and after a loop.
fn looped_rmw_ir() -> String {
    "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align 4 dereferenceable(32) %t, i32 noundef %i, i32 noundef %v) {\nstart:\n  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %k\n  %x = load i32, ptr %p, align 4\n  %y = add i32 %x, %v\n  store i32 %y, ptr %p, align 4\n  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %l ]\n  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, %i\n  br i1 %c, label %done, label %l\ndone:\n  %h = lshr i32 %i, 3\n  %e = and i32 %h, 7\n  %j = zext nneg i32 %e to i64\n  %r = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %j\n  %x2 = load i32, ptr %r, align 4\n  %y2 = add i32 %x2, 1\n  store i32 %y2, ptr %r, align 4\n  ret void\n}\n".to_string()
}

/// `t[i & 7] += v`, then `t[i & 7] += 1`: two forms on one `w`-bit word in a row.
fn twice_ir(w: u32) -> String {
    let b = w / 8;
    rmw_ir(w, None, false).replace(
        "  ret void\n",
        &format!(
            "  %x2 = load i{w}, ptr %p, align {b}\n  %y2 = add i{w} %x2, 1\n  store i{w} %y2, ptr %p, align {b}\n  ret void\n"
        ),
    )
}

/// The shapes: name, the function, and its number of read-modify-writes.
fn shapes() -> Vec<(&'static str, (Func, Lifted), usize)> {
    vec![
        ("around a loop", both_in(&looped_rmw_ir(), "f"), 2),
        ("two on one word", both_in(&twice_ir(32), "f"), 2),
        ("two on one 16-bit word", both_in(&twice_ir(16), "f"), 2),
        ("two on one 8-bit word", both_in(&twice_ir(8), "f"), 2),
        (
            "add nsw",
            both_in(
                &rmw_ir(32, None, false).replace("add i32 %x", "add nsw i32 %x"),
                "f",
            ),
            1,
        ),
    ]
}

/// The number of read-modify-write instances the structural check of `l`
/// matched, and its lemmas.
fn rmw_lemmas(f: &Func, l: &Lifted, what: &str) -> usize {
    let found = lift_struct::check(f, l).unwrap_or_else(|e| panic!("{what}: {e}"));
    let named = found
        .lemmas
        .iter()
        .filter(|c| c.name == "lift-rule read-modify-write");
    named.count()
}

/// The structural check refuses, by name, the reading of a load and a
/// store in a row through two pointers that differ in one field, against
/// the form lifted from one pointer (the store's): the index (`t[i & 7]`
/// and `t[(i >> 3) & 7]`), the array (`u[i & 7]` and `t[i & 7]`), and the
/// element the pointer steps from (`t[i & 3]` and `t[1 + (i & 3)]`, one
/// index). The lifter's own program for each reading keeps a history word,
/// and the check takes it. And the form's second exchange one word on is
/// refused too.
#[test]
fn near_misses_of_the_same_pointer_are_refused() {
    for (ld, st, field) in [
        ("p", "r", "index"),
        ("q", "p", "array"),
        ("a", "o", "element"),
    ] {
        let (f, own) = both_in(&pair_ir(ld, st), "f");
        // the same lines, the load through the store's pointer: the near
        // miss first
        let from = format!("load i32, ptr %{ld},");
        let one_ir = pair_ir(ld, st).replace(&from, &format!("load i32, ptr %{st},"));
        let (_, one) = both_in(&one_ir, "f");
        let e = match lift_struct::check(&f, &one) {
            Ok(_) => panic!("{field}: the form through another pointer is accepted"),
            Err(e) => e,
        };
        let want = "`%x`: the lifter cites Some(\"rmw\"), the rule is load";
        assert!(e.contains(want), "{field}: {want:?} not in {e:?}");
        assert_eq!(rmw_lemmas(&f, &own, field), 0, "{field}");
        let g = llvm_ir::read(&one_ir, "f").expect("reads");
        assert_eq!(rmw_lemmas(&g, &one, field), 1, "{field}");
    }
    let (f, l) = both_in(&rmw_ir(32, None, false), "f");
    let e = lift_struct::check(&f, &moved(&l)).expect_err("moved");
    assert!(e.contains("not its rule rmw's instance"), "{e}");
}

/// Each shape's structural check matches its forms (one lemma per
/// distinct instance), and `lift-sim` reads it.
#[test]
fn read_modify_write_shapes_are_read() {
    for (name, (f, l), n) in shapes() {
        let lemmas = rmw_lemmas(&f, &l, name);
        assert!((1..=n).contains(&lemmas), "{name}: {lemmas}");
        let text = recant_syntax::print::print(&l.program);
        assert_eq!(text.matches("<=> m[").count(), 2 * (8 + 2 * n), "{name}");
        sim_lift::lift(&f, &l, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// Needs Z3 (scripts/smt/setup.sh): each shape proves by the structural
/// check (every lemma), by `lift-sim`, and, loop-free, by the whole-run
/// `lift`; the first form's second exchange one word on is refuted by
/// `lift-sim`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn read_modify_write_shapes_are_certified() {
    let z3 = z3();
    for (name, (f, l), _) in shapes() {
        let s = lift_struct::certificate(&f, &l, name).unwrap_or_else(|e| panic!("{e}"));
        let mut certs = s.lemmas.clone();
        certs.push(sim_lift::lift(&f, &l, name).unwrap_or_else(|e| panic!("{e}")));
        if l.headers.is_empty() {
            let c = l.checked().expect("checked");
            let io = recant_smt::cert_lift::Io::of(&l);
            certs.push(recant_smt::cert_lift::lift(&f, &c, &io, name).expect("lift"));
        }
        for c in &certs {
            let v = prove(&z3, c).unwrap_or_else(|e| panic!("{name}: {e}"));
            println!(
                "{name} {:?} {}: {:?} rlimit {}",
                c.claim, c.name, v.outcome, v.rlimit
            );
            assert!(matches!(v.outcome, Outcome::Proved), "{name} {}", c.name);
        }
        let wrong = moved(&l);
        let c = sim_lift::lift(&f, &wrong, name).unwrap_or_else(|e| panic!("{e}"));
        let v = prove(&z3, &c).expect("ran");
        let outcome = match &v.outcome {
            Outcome::Refuted(_) => "refuted".to_string(),
            o => format!("{o:?}"),
        };
        println!(
            "{name}, second exchange one word on: {outcome} rlimit {}",
            v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{name}: {outcome}"
        );
    }
}

/// The reading the near misses above use reads: no refusal of the
/// pointers themselves.
#[test]
fn the_pairs_are_read() {
    for (ld, st) in [
        ("p", "r"),
        ("q", "p"),
        ("a", "o"),
        ("r", "r"),
        ("p", "p"),
        ("o", "o"),
    ] {
        llvm_ir::read(&pair_ir(ld, st), "f").unwrap_or_else(|e| panic!("{ld} {st}: {e}"));
    }
}
