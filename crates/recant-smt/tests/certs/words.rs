//! The folding of the PISA-T word encoding (`pisa_word`, "Undone steps
//! fold") against the plain terms. Each case builds a word through
//! `Words` from symbolic inputs, and the same word as a plain term, one
//! SMT-LIB operation per step, with no folding. For every rule the fold
//! happens (no solver), and Z3 proves the folded word equal to the plain
//! term for every input. The near misses (operands swapped, `a − b` against
//! `b − a`, the outer `NEG` dropped, another constant or amount) must
//! still equal their plain terms, folded or not. Needs Z3 for the proofs
//! (scripts/smt/setup.sh).

use crate::support::solved;
use recant_smt::pisa_word::{Bin, Val, Words};
use recant_smt::smtlib::{Script, Sort, app, eq, ite, lit, not};

/// A word built two ways: through `Words`, and as a plain term.
struct Built {
    name: &'static str,
    folded: Val,
    plain: String,
    /// The word the rule folds to, for a rule; `None` for a near miss.
    expect: Option<Val>,
}

/// The plain terms, one operation per step.
fn add(a: &str, b: &str) -> String {
    app("bvadd", &[a, b])
}
fn sub(a: &str, b: &str) -> String {
    app("bvsub", &[a, b])
}
fn xor(a: &str, b: &str) -> String {
    app("bvxor", &[a, b])
}
fn neg(a: &str) -> String {
    app("bvneg", &[a])
}
fn rot(a: &str, left: bool, k: u32) -> String {
    let dir = if left { "rotate_left" } else { "rotate_right" };
    format!("((_ {dir} {k}) {a})")
}
fn ltu(a: &str, b: &str) -> String {
    ite(&app("bvult", &[a, b]), &lit(32, 1), &lit(32, 0))
}
fn k(v: u32) -> String {
    lit(32, u64::from(v))
}

/// Every case, built in `s` on the inputs `x`, `y`, `p` (each with its own
/// `Words`, so no fold reaches from one case to the next).
fn cases(s: &mut Script) -> Vec<Built> {
    let [x, y, p] = ["x", "y", "p"].map(|n| s.declare(n, Sort::Bv(32)));
    let (vx, vy, vp) = (Val::T(x.clone()), Val::T(y.clone()), Val::T(p.clone()));
    let mut out = Vec::new();
    let mut case = |name: &'static str,
                    s: &mut Script,
                    f: &dyn Fn(&mut Words) -> (Val, Option<Val>),
                    plain: String| {
        let mut w = Words::new(s);
        let (folded, expect) = f(&mut w);
        out.push(Built {
            name,
            folded,
            plain,
            expect,
        });
    };
    let some = |v: &Val| Some(v.clone());
    // the rules
    case(
        "(x+y)-y",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vy);
            (w.bin(Bin::Sub, &t, &vy), some(&vx))
        },
        sub(&add(&x, &y), &y),
    );
    case(
        "(x+y)-x",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vy);
            (w.bin(Bin::Sub, &t, &vx), some(&vy))
        },
        sub(&add(&x, &y), &x),
    );
    case(
        "(x-y)+y",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vy);
            (w.bin(Bin::Add, &t, &vy), some(&vx))
        },
        add(&sub(&x, &y), &y),
    );
    case(
        "y+(x-y)",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vy);
            (w.bin(Bin::Add, &vy, &t), some(&vx))
        },
        add(&y, &sub(&x, &y)),
    );
    case(
        "(x^y)^y",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &vy);
            (w.bin(Bin::Xor, &t, &vy), some(&vx))
        },
        xor(&xor(&x, &y), &y),
    );
    case(
        "(x^y)^x",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &vy);
            (w.bin(Bin::Xor, &t, &vx), some(&vy))
        },
        xor(&xor(&x, &y), &x),
    );
    case(
        "y^(x^y)",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &vy);
            (w.bin(Bin::Xor, &vy, &t), some(&vx))
        },
        xor(&y, &xor(&x, &y)),
    );
    case(
        "(x^5)^5",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &Val::C(5));
            (w.bin(Bin::Xor, &t, &Val::C(5)), some(&vx))
        },
        xor(&xor(&x, &k(5)), &k(5)),
    );
    case(
        "-(-x)",
        s,
        &|w| {
            let t = w.neg(&vx);
            (w.neg(&t), some(&vx))
        },
        neg(&neg(&x)),
    );
    for (name, left) in [("rotr(rotl(x,7),7)", true), ("rotl(rotr(x,7),7)", false)] {
        case(
            name,
            s,
            &|w| {
                let t = w.rotate(&vx, left, &Val::C(7));
                (w.rotate(&t, !left, &Val::C(7)), some(&vx))
            },
            rot(&rot(&x, left, 7), !left, 7),
        );
    }
    case(
        "-(x+p)+p",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vp);
            let n = w.neg(&t);
            let r = w.bin(Bin::Add, &n, &vp);
            (r, Some(w.neg(&vx)))
        },
        add(&neg(&add(&x, &p)), &p),
    );
    case(
        "p+-(x+p)",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vp);
            let n = w.neg(&t);
            let r = w.bin(Bin::Add, &vp, &n);
            (r, Some(w.neg(&vx)))
        },
        add(&p, &neg(&add(&x, &p))),
    );
    case(
        "-(x-p)-p",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vp);
            let n = w.neg(&t);
            let r = w.bin(Bin::Sub, &n, &vp);
            (r, Some(w.neg(&vx)))
        },
        sub(&neg(&sub(&x, &p)), &p),
    );
    case(
        "(x^9)<1",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &Val::C(9));
            (w.bin(Bin::Ltu, &t, &Val::C(1)), None)
        },
        ltu(&xor(&x, &k(9)), &k(1)),
    );
    case(
        "x<1",
        s,
        &|w| (w.bin(Bin::Ltu, &vx, &Val::C(1)), None),
        ltu(&x, &k(1)),
    );
    case(
        "and twice",
        s,
        &|w| {
            let a = w.bin(Bin::And, &vx, &vy);
            (w.bin(Bin::And, &vx, &vy), Some(a))
        },
        app("bvand", &[&x, &y]),
    );
    // the near misses
    case(
        "x-(x+y)",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vy);
            (w.bin(Bin::Sub, &vx, &t), None)
        },
        sub(&x, &add(&x, &y)),
    );
    case(
        "x-(y+x)",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vy, &vx);
            (w.bin(Bin::Sub, &vx, &t), None)
        },
        sub(&x, &add(&y, &x)),
    );
    case(
        "(x-y)-y",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vy);
            (w.bin(Bin::Sub, &t, &vy), None)
        },
        sub(&sub(&x, &y), &y),
    );
    case(
        "y-(x-y)",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vy);
            (w.bin(Bin::Sub, &vy, &t), None)
        },
        sub(&y, &sub(&x, &y)),
    );
    case(
        "(x+y)-p",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vy);
            (w.bin(Bin::Sub, &t, &vp), None)
        },
        sub(&add(&x, &y), &p),
    );
    case(
        "(x+p)+p",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vp);
            (w.bin(Bin::Add, &t, &vp), None)
        },
        add(&add(&x, &p), &p),
    );
    case(
        "-(x+p)-p",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vp);
            let n = w.neg(&t);
            (w.bin(Bin::Sub, &n, &vp), None)
        },
        sub(&neg(&add(&x, &p)), &p),
    );
    case(
        "-(x-p)+p",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vp);
            let n = w.neg(&t);
            (w.bin(Bin::Add, &n, &vp), None)
        },
        add(&neg(&sub(&x, &p)), &p),
    );
    case(
        "p--(x-p)",
        s,
        &|w| {
            let t = w.bin(Bin::Sub, &vx, &vp);
            let n = w.neg(&t);
            (w.bin(Bin::Sub, &vp, &n), None)
        },
        sub(&p, &neg(&sub(&x, &p))),
    );
    case(
        "-(x+p)+y",
        s,
        &|w| {
            let t = w.bin(Bin::Add, &vx, &vp);
            let n = w.neg(&t);
            (w.bin(Bin::Add, &n, &vy), None)
        },
        add(&neg(&add(&x, &p)), &y),
    );
    case(
        "-x+x",
        s,
        &|w| {
            let n = w.neg(&vx);
            (w.bin(Bin::Add, &n, &vx), None)
        },
        add(&neg(&x), &x),
    );
    case(
        "(x^5)^6",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &Val::C(5));
            (w.bin(Bin::Xor, &t, &Val::C(6)), None)
        },
        xor(&xor(&x, &k(5)), &k(6)),
    );
    case(
        "(x^y)^p",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &vy);
            (w.bin(Bin::Xor, &t, &vp), None)
        },
        xor(&xor(&x, &y), &p),
    );
    case(
        "(x^9)<2",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &Val::C(9));
            (w.bin(Bin::Ltu, &t, &Val::C(2)), None)
        },
        ltu(&xor(&x, &k(9)), &k(2)),
    );
    case(
        "(x^y)<1",
        s,
        &|w| {
            let t = w.bin(Bin::Xor, &vx, &vy);
            (w.bin(Bin::Ltu, &t, &Val::C(1)), None)
        },
        ltu(&xor(&x, &y), &k(1)),
    );
    case(
        "rotl(rotl(x,7),7)",
        s,
        &|w| {
            let t = w.rotate(&vx, true, &Val::C(7));
            (w.rotate(&t, true, &Val::C(7)), None)
        },
        rot(&rot(&x, true, 7), true, 7),
    );
    case(
        "rotr(rotl(x,7),8)",
        s,
        &|w| {
            let t = w.rotate(&vx, true, &Val::C(7));
            (w.rotate(&t, false, &Val::C(8)), None)
        },
        rot(&rot(&x, true, 7), false, 8),
    );
    out
}

/// Every rule folds to the word it names, without the solver.
#[test]
fn every_rule_folds() {
    let mut s = Script::new();
    let all = cases(&mut s);
    let rules: Vec<&Built> = all.iter().filter(|c| c.expect.is_some()).collect();
    for c in &rules {
        assert_eq!(Some(&c.folded), c.expect.as_ref(), "{}", c.name);
    }
    // the compare against 1 of a word exclusive-ored with a constant is
    // written as the equality with the constant
    assert!(s.text().contains(&eq("x", &k(9))), "{}", s.text());
    println!(
        "words: {} rules fold, {} cases in all",
        rules.len(),
        all.len()
    );
    assert!(rules.len() >= 15, "{}", rules.len());
}

/// Every folded word, rules and near misses, equals its plain term for
/// every input.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_fold_equals_the_plain_term() {
    let mut s = Script::new();
    let all = cases(&mut s);
    let mut q = s.text().to_string();
    for c in &all {
        q.push_str(&format!(
            "(push 1)\n(assert {})\n(check-sat)\n(pop 1)\n",
            not(&eq(&c.folded.term(), &c.plain))
        ));
    }
    let ans = solved(&q).unwrap_or_else(|e| panic!("{e}"));
    let got: Vec<&str> = ans.stdout.lines().collect();
    assert_eq!(got.len(), all.len(), "{}", ans.stdout);
    for (c, a) in all.iter().zip(&got) {
        assert_eq!(
            *a, "unsat",
            "{}: the folded word differs from the plain term",
            c.name
        );
    }
    println!("words: {} folded words equal their plain terms", all.len());
}

/// A rotation by a free amount `n` below 32 (#252: the `sh` field of
/// `ROTL`/`ROTR` free in a rule lemma) is, for each amount `k`, the
/// solver's own rotation by `k`: the encoder's term and the R-MIR side
/// share the shape of their formula, so this pins it to SMT-LIB's
/// `rotate_left`/`rotate_right` instead (#252 review).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_rotation_by_a_free_amount_is_each_fixed_rotation() {
    let mut q = String::new();
    for left in [true, false] {
        let mut s = Script::new();
        let (v, n) = (s.declare("v", Sort::Bv(32)), s.declare("n", Sort::Bv(32)));
        let r = Words::new(&mut s).rotate(&Val::T(v.clone()), left, &Val::T(n.clone()));
        let each: Vec<String> = (0..32)
            .map(|c| app("=>", &[&eq(&n, &k(c)), &eq(&r.term(), &rot(&v, left, c))]))
            .collect();
        q += &format!(
            "{}(assert (bvult {n} {}))\n(assert (not (and {})))\n(check-sat)\n(reset)\n",
            s.text(),
            k(32),
            each.join(" ")
        );
    }
    let ans = solved(&q).unwrap_or_else(|e| panic!("{e}"));
    let got: Vec<&str> = ans.stdout.lines().collect();
    assert_eq!(got, ["unsat", "unsat"], "{}", ans.stdout);
}
