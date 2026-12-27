//! The structural check's own logic, pinned (#170 review): the normal-form
//! terms of `backend_terms` (trusted code: the check's composition rests on
//! them) against R-MIR's evaluation, and near misses that change a
//! program's code and its recorded steps together, so that the
//! composition, not the word match, must refuse them.

use crate::support::{Built, LIMIT, compiled_examples, compiled_lifted, words};
use recant_backend::Compiled;
use recant_backend::rules::Inst;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::eval::{apply, eval};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use recant_mir::wf;
use recant_smt::backend_rules::words as inst_words;
use recant_smt::backend_struct::check_steps;
use recant_smt::backend_terms::{T, bin, expr, not, op_code, shift, term_range, update, xor};

/// The word of `t`, atom i read as `x[i]`, by R-MIR's own evaluation.
fn value(t: &T, x: &[u32]) -> u32 {
    let lit = |w: u32| Box::new(Expr::Lit(w));
    let op = |c: u8| {
        [BinOp::And, BinOp::Or, BinOp::Lt, BinOp::Mul]
            .into_iter()
            .find(|o| op_code(*o) == c)
            .expect("an operator of T::Bin")
    };
    let e = |e: Expr| eval(&e, &|_| None).expect("literals");
    match t {
        T::Const(k) => *k,
        T::Atom(i) => x[*i as usize],
        T::Sum(k, v) => v
            .iter()
            .fold(*k, |s, (t, c)| s.wrapping_add(c.wrapping_mul(value(t, x)))),
        T::Xor(k, v) => v.iter().fold(*k, |s, t| s ^ value(t, x)),
        T::Bin(c, a, b) => e(Expr::Bin(op(*c), lit(value(a, x)), lit(value(b, x)))),
        T::Not(a) => e(Expr::Not(lit(value(a, x)))),
        T::Shift(left, a, k) => {
            let o = if *left { ShiftOp::Left } else { ShiftOp::Right };
            e(Expr::Shift(o, lit(value(a, x)), *k))
        }
        T::Rot(left, a, k) => {
            let o = if *left {
                UpdateOp::Rotl
            } else {
                UpdateOp::Rotr
            };
            apply(o, value(a, x), value(k, x))
        }
        T::Mux(c, t, e) => {
            if value(c, x) != 0 {
                value(t, x)
            } else {
                value(e, x)
            }
        }
    }
}

/// A deterministic expression over values 0..3 and a few literals.
fn random_expr(r: &mut impl Iterator<Item = u32>, depth: u32) -> Expr {
    let mut n = || r.next().expect("words");
    let pick = n();
    if depth == 0 || pick % 5 == 0 {
        return match n() % 4 {
            0 => Expr::Lit([0, 1, 31, 32, 33, u32::MAX][(n() % 6) as usize]),
            _ => Expr::Val(Value(n() % 3)),
        };
    }
    let ops = [
        BinOp::Add,
        BinOp::Sub,
        BinOp::Xor,
        BinOp::And,
        BinOp::Or,
        BinOp::Eq,
        BinOp::Lt,
        BinOp::Mul,
    ];
    match pick % 4 {
        0 => Expr::Not(Box::new(random_expr(r, depth - 1))),
        1 => {
            let k = [0, 1, 5, 31, 32, 40][(n() % 6) as usize];
            let o = if n() % 2 == 0 {
                ShiftOp::Left
            } else {
                ShiftOp::Right
            };
            Expr::Shift(o, Box::new(random_expr(r, depth - 1)), k)
        }
        _ => {
            let o = ops[(n() % 8) as usize];
            Expr::Bin(
                o,
                Box::new(random_expr(r, depth - 1)),
                Box::new(random_expr(r, depth - 1)),
            )
        }
    }
}

/// Every normal form has R-MIR's word: 2,000 expressions, each updated
/// into an atom by every update operator, on 8 stores each (words that
/// make `<` and `==` go both ways included).
#[test]
fn normal_forms_have_r_mir_words() {
    let mut r = words(400_000, 170).into_iter();
    let ups = [
        UpdateOp::Add,
        UpdateOp::Sub,
        UpdateOp::Xor,
        UpdateOp::Rotl,
        UpdateOp::Rotr,
    ];
    for _ in 0..2000 {
        let e = random_expr(&mut r, 4);
        let t = expr(&e, &|v| Some(T::Atom(v.0))).expect("every value is an atom");
        let op = ups[(r.next().expect("words") % 5) as usize];
        let u = update(op, &T::Atom(3), &t);
        for s in 0..8u32 {
            let mut x: Vec<u32> = (0..4).map(|_| r.next().expect("words")).collect();
            if s % 2 == 0 {
                x[1] = x[0]; // equal words: `==` true, `<` false
            }
            let want = eval(&e, &|v| Some(x[v.0 as usize])).expect("evaluates");
            let (lo, hi) = term_range(&t);
            assert!(
                (lo..=hi).contains(&want),
                "{e:?} at {x:x?}: {want} not in {lo}..={hi} ({t:?})"
            );
            assert_eq!(value(&t, &x), want, "{e:?} at {x:x?}: {t:?}");
            assert_eq!(
                value(&u, &x),
                apply(op, x[3], want),
                "{op:?} {e:?} at {x:x?}"
            );
        }
    }
}

/// The normal form's laws, one by one: `<` and `-` do not commute, a shift
/// by 32 or more is 0, a rotation turns by its amount mod 32, `a == b` is
/// `!(a ^ b)` and so commutes.
#[test]
fn normal_form_laws() {
    let (a, b) = (T::Atom(0), T::Atom(1));
    assert_ne!(bin(BinOp::Lt, &a, &b), bin(BinOp::Lt, &b, &a));
    assert_ne!(bin(BinOp::Sub, &a, &b), bin(BinOp::Sub, &b, &a));
    assert_eq!(bin(BinOp::Sub, &a, &a), T::Const(0));
    assert_eq!(bin(BinOp::Mul, &a, &b), bin(BinOp::Mul, &b, &a));
    for k in [32, 33, 1000] {
        assert_eq!(shift(ShiftOp::Left, &a, k), T::Const(0));
        assert_eq!(shift(ShiftOp::Right, &a, k), T::Const(0));
    }
    assert_eq!(shift(ShiftOp::Left, &a, 0), a);
    let rot = |k| update(UpdateOp::Rotl, &a, &T::Const(k));
    assert_eq!(rot(33), rot(1));
    assert_eq!(rot(32), a);
    assert_ne!(rot(1), update(UpdateOp::Rotr, &a, &T::Const(1)));
    assert_eq!(bin(BinOp::Eq, &a, &b), bin(BinOp::Eq, &b, &a));
    let xab = bin(BinOp::Xor, &a, &b);
    assert_eq!(bin(BinOp::Eq, &a, &b), bin(BinOp::Eq, &xab, &T::Const(0)));
    assert_eq!(bin(BinOp::Lt, &T::Const(0), &a), {
        let z = bin(BinOp::Eq, &a, &T::Const(0));
        bin(BinOp::Eq, &z, &T::Const(0))
    });
    // Boolean normal-form laws (#355): !!c == c and (0 - c) & x == c * x iff c <= 1
    let flag = bin(BinOp::Lt, &a, &b);
    let flag2 = bin(BinOp::Eq, &a, &T::Const(7));
    assert_eq!(not(&not(&flag)), flag);
    assert_ne!(not(&not(&a)), a);
    let neg_flag = bin(BinOp::Sub, &T::Const(0), &flag);
    assert_eq!(bin(BinOp::And, &neg_flag, &b), bin(BinOp::Mul, &flag, &b));
    let neg_a = bin(BinOp::Sub, &T::Const(0), &a);
    assert_ne!(bin(BinOp::And, &neg_a, &b), bin(BinOp::Mul, &a, &b));

    // Rotation canonicalization, composition, cancellation, and zero-test stripping (#669).
    let rotl = |t: &T, k: u32| update(UpdateOp::Rotl, t, &T::Const(k));
    let rotr = |t: &T, k: u32| update(UpdateOp::Rotr, t, &T::Const(k));
    assert_eq!(rotr(&a, 1), rotl(&a, 31));
    assert_eq!(rotl(&rotl(&a, 16), 16), a);
    assert_eq!(rotr(&rotl(&a, 16), 16), a);
    assert_eq!(rotl(&rotr(&a, 5), 12), rotl(&a, 7));
    assert_eq!(not(&rotl(&a, 16)), not(&a));
    assert_eq!(not(&update(UpdateOp::Rotr, &a, &b)), not(&a));
    let hi_rot = xor(&T::Const(0x1234), &rotl(&xor(&a, &T::Const(0x5678)), 16));
    assert_eq!(not(&hi_rot), not(&xor(&a, &T::Const(0x1234_5678))));
    let var_rot_hi = xor(&T::Const(0x1234), &update(UpdateOp::Rotl, &a, &b));
    assert_ne!(not(&var_rot_hi), not(&xor(&a, &T::Const(0x1234))));

    // `a <u bool` -> `(!a) & bool`, `norm_bool_and`, and constant identities (#669).
    assert_eq!(bin(BinOp::Lt, &a, &flag), bin(BinOp::And, &not(&a), &flag));
    assert_eq!(bin(BinOp::Lt, &T::Const(0), &flag), flag);
    assert_eq!(bin(BinOp::Lt, &a, &T::Const(1)), not(&a));
    assert_eq!(bin(BinOp::Lt, &a, &T::Const(0)), T::Const(0));
    let inv_flag = xor(&T::Const(1), &flag);
    assert_eq!(
        bin(BinOp::And, &inv_flag, &flag2),
        bin(BinOp::And, &not(&flag), &flag2)
    );
    assert_eq!(
        bin(BinOp::And, &not(&inv_flag), &flag2),
        bin(BinOp::And, &flag, &flag2)
    );
    assert_ne!(
        bin(BinOp::And, &xor(&T::Const(1), &a), &flag2),
        bin(BinOp::And, &not(&a), &flag2)
    );
    assert_eq!(bin(BinOp::Mul, &T::Const(0), &a), T::Const(0));
    assert_eq!(bin(BinOp::Mul, &T::Const(1), &a), a);
    assert_eq!(bin(BinOp::Mul, &T::Const(u32::MAX), &a), neg_a);
    assert_eq!(bin(BinOp::Or, &T::Const(0), &a), a);
    assert_eq!(bin(BinOp::Or, &T::Const(u32::MAX), &a), T::Const(u32::MAX));
    assert_eq!(bin(BinOp::And, &T::Const(0), &a), T::Const(0));
    assert_eq!(bin(BinOp::And, &T::Const(u32::MAX), &a), a);
    assert_eq!(bin(BinOp::And, &T::Const(1), &flag), flag);
    assert_ne!(bin(BinOp::And, &T::Const(1), &a), a);
}

/// Unnormalized reference tree with nested rotations for fuzzing `backend_terms`.
enum RefTerm {
    Const(u32),
    Atom(u32),
    Not(Box<RefTerm>),
    Shift(ShiftOp, Box<RefTerm>, u32),
    Bin(BinOp, Box<RefTerm>, Box<RefTerm>),
    Rot(UpdateOp, Box<RefTerm>, Box<RefTerm>),
}

impl RefTerm {
    fn build(&self) -> T {
        match self {
            RefTerm::Const(k) => T::Const(*k),
            RefTerm::Atom(i) => T::Atom(*i),
            RefTerm::Not(a) => not(&a.build()),
            RefTerm::Shift(op, a, k) => shift(*op, &a.build(), *k),
            RefTerm::Bin(op, a, b) => bin(*op, &a.build(), &b.build()),
            RefTerm::Rot(op, a, k) => update(*op, &a.build(), &k.build()),
        }
    }

    fn eval(&self, x: &[u32]) -> u32 {
        let lit = |w: u32| Box::new(Expr::Lit(w));
        let e = |ex: Expr| eval(&ex, &|_| None).expect("literals");
        match self {
            RefTerm::Const(k) => *k,
            RefTerm::Atom(i) => x[*i as usize],
            RefTerm::Not(a) => e(Expr::Not(lit(a.eval(x)))),
            RefTerm::Shift(op, a, k) => e(Expr::Shift(*op, lit(a.eval(x)), *k)),
            RefTerm::Bin(op, a, b) => e(Expr::Bin(*op, lit(a.eval(x)), lit(b.eval(x)))),
            RefTerm::Rot(op, a, k) => apply(*op, a.eval(x), k.eval(x)),
        }
    }
}

fn random_ref_term(r: &mut impl Iterator<Item = u32>, depth: u32) -> RefTerm {
    let mut n = || r.next().expect("words");
    let pick = n();
    if depth == 0 || pick % 6 == 0 {
        return match n() % 4 {
            0 => RefTerm::Const(
                [0, 1, 16, 31, 32, 0x8000_0000, 0x1234_5678, u32::MAX][(n() % 8) as usize],
            ),
            _ => RefTerm::Atom(n() % 3),
        };
    }
    let ops = [
        BinOp::Add,
        BinOp::Sub,
        BinOp::Xor,
        BinOp::And,
        BinOp::Or,
        BinOp::Eq,
        BinOp::Lt,
        BinOp::Mul,
    ];
    match pick % 5 {
        0 => RefTerm::Not(Box::new(random_ref_term(r, depth - 1))),
        1 => {
            let k = [0, 1, 16, 31, 32][(n() % 5) as usize];
            let op = if n() % 2 == 0 {
                ShiftOp::Left
            } else {
                ShiftOp::Right
            };
            RefTerm::Shift(op, Box::new(random_ref_term(r, depth - 1)), k)
        }
        2 => {
            let op = if n() % 2 == 0 {
                UpdateOp::Rotl
            } else {
                UpdateOp::Rotr
            };
            let amt = match n() % 3 {
                0 => RefTerm::Const([0, 1, 15, 16, 17, 31, 32, 48][(n() % 8) as usize]),
                _ => random_ref_term(r, depth - 1),
            };
            RefTerm::Rot(op, Box::new(random_ref_term(r, depth - 1)), Box::new(amt))
        }
        _ => RefTerm::Bin(
            ops[(n() % 8) as usize],
            Box::new(random_ref_term(r, depth - 1)),
            Box::new(random_ref_term(r, depth - 1)),
        ),
    }
}

/// Nested constant/variable rotations, `unrot_zero`, `a <u bool`, `norm_bool_and`,
/// and constant identities match R-MIR semantics and `term_range` across 4,000 trees.
#[test]
fn nested_rotations_and_bool_terms_have_r_mir_words() {
    let mut r = words(900_000, 669).into_iter();
    let edge_stores: [[u32; 3]; 4] = [
        [0, 0, 1],
        [1, 0, u32::MAX],
        [0x8000_0000, 0x1234_5678, 16],
        [u32::MAX, u32::MAX, 0],
    ];
    for _ in 0..4_000 {
        let rt = random_ref_term(&mut r, 4);
        let t = rt.build();
        let (lo, hi) = term_range(&t);
        for s in 0..8u32 {
            let x = if (s as usize) < edge_stores.len() {
                edge_stores[s as usize]
            } else {
                let mut v = [
                    r.next().expect("words"),
                    r.next().expect("words"),
                    r.next().expect("words"),
                ];
                if s % 2 == 0 {
                    v[1] = v[0];
                }
                v
            };
            let want = rt.eval(&x);
            assert!(
                (lo..=hi).contains(&want),
                "at {x:x?}: {want} not in {lo}..={hi} ({t:?})"
            );
            assert_eq!(value(&t, &x), want, "at {x:x?}: {t:?}");
        }
    }
}

/// Every compiled program.
fn all() -> Vec<Built> {
    let mut all = compiled_examples();
    all.extend(compiled_lifted());
    all
}

/// The first instance of rule `name` in a program, and its program index.
fn find(b: &Built, name: &str) -> Option<(usize, usize, usize)> {
    let p = &b.compiled;
    for (s, st) in p.steps.iter().enumerate() {
        let label = st.target.step(st.block, st.at);
        let mut pc = *p.program.labels.get(&label)? as usize;
        for (i, inst) in st.insts.iter().enumerate() {
            if inst.rule == name {
                return Some((s, i, pc));
            }
            pc += inst_words(inst).ok()?.len();
        }
    }
    None
}

/// `b` with instance `(s, i)` at `pc` changed by `f`, in its recorded
/// step and in its program words together.
fn both(b: &Built, (s, i, pc): (usize, usize, usize), f: &dyn Fn(&mut Inst)) -> Compiled {
    let mut p = b.compiled.clone();
    let inst = &mut p.steps[s].insts[i];
    let old = inst_words(inst).expect("words").len();
    f(inst);
    let new = inst_words(inst).expect("words");
    assert_eq!(new.len(), old, "the same length");
    p.program.machine.prog[pc..pc + old].copy_from_slice(&new);
    p
}

/// The check's error on `p`, which must be refused.
fn refused(b: &Built, p: &Compiled) -> String {
    let c = wf::check(&b.module).expect("checked");
    match check_steps(&c, p, &p.steps) {
        Ok(_) => panic!("{}: passed", b.name),
        Err(e) => e,
    }
}

/// A change of an instance: what, the rule it applies to, the change.
type Change<'a> = (&'a str, &'a str, &'a dyn Fn(&mut Inst));

/// Code and steps changed together, each a consistent but wrong instance:
/// the composition refuses it.
#[test]
fn wrong_instances_recorded_with_their_code_are_refused() {
    let all = all();
    let cases: [Change; 4] = [
        ("sltux operands swapped", "sltux", &|i| i.regs.swap(1, 2)),
        ("sub in place of add", "add", &|i| i.rule = "sub".into()),
        ("srlx in place of sllx", "sllx", &|i| i.rule = "srlx".into()),
        ("rotrv in place of rotlv", "rotlv", &|i| {
            i.rule = "rotrv".into()
        }),
    ];
    for (what, name, f) in cases {
        // a change can keep the meaning (`rotlv` by an amount that is 0
        // mod 32 is `rotrv` by it): it must be refused somewhere, and
        // where it passes the emulator must agree (the test prints them)
        let (mut no, mut yes) = (0, 0);
        for b in &all {
            let Some(at) = find(b, name) else { continue };
            let p = both(b, at, f);
            let c = wf::check(&b.module).expect("checked");
            match check_steps(&c, &p, &p.steps) {
                Ok(_) => {
                    // the emulator agrees: the changed program runs as the
                    // backend's own on every start
                    for st in &b.starts {
                        let run = |q: &Compiled| q.run(q.load(st, EmuDir::Forward), LIMIT);
                        assert_eq!(
                            run(&p),
                            run(&b.compiled),
                            "{what} ({}) from {st:x?}",
                            b.name
                        );
                    }
                    yes += 1;
                    println!("passed: {what} ({}), the same meaning", b.name);
                }
                Err(e) => {
                    assert!(
                        e.contains("do not compose") || e.contains("condition"),
                        "{what}: {e}"
                    );
                    no += 1;
                }
            }
        }
        assert!(no > 0, "{what}: never refused");
        println!("refused: {what} in {no} programs, passed in {yes}");
    }
}

/// A spill move to a data word outside `msize + 1 ..= msize + frame` is
/// refused on every spilled real program (`msize + frame + 1` past the
/// frame, and `msize` below it, when `msize == 0`); since #608 stepped
/// variable funnel shifts, no real program in `all()` spills temporary
/// slots (`slots == 0`).
#[test]
fn an_exch_past_the_frame_is_refused() {
    let all = all();
    let mut seen = 0;
    for b in &all {
        let l = b.compiled.layout;
        if !l.is_spilled() {
            continue;
        }
        assert_eq!(l.temp_slots(), 0, "{}: unexpected temporary slots", b.name);
        let Some(at) = (|| {
            let p = &b.compiled;
            for (s, st) in p.steps.iter().enumerate() {
                let label = st.target.step(st.block, st.at);
                let mut pc = *p.program.labels.get(&label)? as usize;
                for (i, inst) in st.insts.iter().enumerate() {
                    if inst.rule == "xori" && inst.regs.as_slice() == [l.addr()] {
                        return Some((s, i, pc));
                    }
                    pc += inst_words(inst).ok()?.len();
                }
            }
            None
        })() else {
            // A spilled layout whose used variables all fit in the 21
            // resident registers (e.g. `spill_call.rc`, #624) emits no spill
            // moves into r29.
            continue;
        };
        let past = both(b, at, &|i| i.k = l.msize() + l.frame() + 1);
        let e = refused(b, &past);
        assert!(e.contains("exch: address"), "{}: {e}", b.name);
        if l.msize() == 0 {
            let zero = both(b, at, &|i| i.k = 0);
            let e0 = refused(b, &zero);
            assert!(e0.contains("exch: address"), "{}: {e0}", b.name);
        }
        seen += 1;
    }
    assert_eq!(
        seen, 2,
        "every spilled real program with spill moves checked"
    );
}

/// Multi-wrap constant folding in `T::Sum` (`+2^32` and `-2 * 2^32`) and the
/// `0` lower bound of `T::Bin(And)` under subtraction agree between
/// `recant-backend` and `backend_struct::check` (#490 review).
#[test]
fn term_range_bounds_folded_sums_and_non_monotonic_and() {
    for (expr_src, safe_msize, small_msize) in [
        ("(a & 8) | 1", 10, 9),
        ("(a & 8) ^ 1", 10, 9),
        ("((!!(1 - (a & 1))) * (b & 8)) | 1", 10, 9),
        ("5 - ((1 + (a & 1)) & (1 + (b & 1)))", 6, 5),
        (
            "(3000000005 - (((a & 1) + 1500000000) << 1)) + (3000000005 - (((b & 1) + 1500000000) << 1))",
            11,
            10,
        ),
        (
            "((((a & 1) + 1500000000) << 1) - 2999999995) + ((((b & 1) + 1500000000) << 1) - 2999999995)",
            15,
            14,
        ),
    ] {
        let src = format!("a b x\nprocedure main\n  x ^= m[{expr_src}]");
        let m = crate::backend_memory_sim_near::parsed(&src);
        let c = wf::check(&m).expect("checked");
        let p_safe = recant_backend::compile_mem(&c, safe_msize).expect("safe");
        let p_small = recant_backend::compile_mem(&c, small_msize).expect("small");
        assert!(
            p_safe.stubs().is_empty(),
            "{expr_src} unguarded at {safe_msize}"
        );
        assert!(
            !p_small.stubs().is_empty(),
            "{expr_src} guarded at {small_msize}"
        );
        recant_smt::backend_struct::check(&c, &p_safe).expect("safe passes backend_struct");
        let stripped = Compiled {
            layout: p_small.layout,
            ..p_safe
        };
        let err = recant_smt::backend_struct::check(&c, &stripped)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("not proven below msize"),
            "{expr_src} at {small_msize}: {err}"
        );
    }

    // Deep alternating And/Mul tree stays linear-time in single-pass term_bounds.
    let mut deep = T::Atom(0);
    for i in 1..=20u32 {
        let b = T::Atom(i);
        let c = T::Atom(100 + i);
        deep = bin(BinOp::And, &deep, &b);
        deep = bin(BinOp::Mul, &deep, &c);
    }
    let (lo, hi) = term_range(&deep);
    assert!(lo <= hi);
}
