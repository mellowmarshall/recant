//! Constant-free 128-bit ring-expansion and word-placement sub-lemmas for
//! `lift_wide128_mul` (`mul [nuw] [nsw] i128 %a, C`).

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128_mul_half::general;
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, mul_exact, not, zext};

const B32: &str = "(_ bv4294967296 128)";
const B64: &str = "(_ bv18446744073709551616 128)";
const B96: &str = "(_ bv79228162514264337593543950336 128)";

fn mul128(a: &str, b: &str) -> String {
    app("mul128", &[a, b])
}

pub(crate) fn shift_col(u: &str, col: usize) -> String {
    match col {
        0 => u.to_string(),
        1 => app("concat", &[&extract(95, 0, u), &lit(32, 0)]),
        2 => app("concat", &[&extract(63, 0, u), &lit(64, 0)]),
        _ => app("concat", &[&extract(31, 0, u), &lit(96, 0)]),
    }
}

fn pow_col(col: usize) -> &'static str {
    match col {
        1 => B32,
        2 => B64,
        _ => B96,
    }
}

/// Shift 64-bit partial product `p` into 128 bits at 32-bit word column `col`.
pub(crate) fn place_128(p: &str, col: usize) -> String {
    match col {
        0 => zext(64, p),
        1 => app("concat", &[&lit(32, 0), p, &lit(32, 0)]),
        2 => app("concat", &[p, &lit(64, 0)]),
        _ => app("concat", &[&extract(31, 0, p), &lit(96, 0)]),
    }
}

pub(crate) fn word_col(x: &str, col: usize) -> String {
    match col {
        0 => zext(96, x),
        1 => app("concat", &[&lit(64, 0), x, &lit(32, 0)]),
        2 => app("concat", &[&lit(32, 0), x, &lit(64, 0)]),
        _ => app("concat", &[x, &lit(96, 0)]),
    }
}

fn expand_ring_lemma() -> Certificate {
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let x = app(
        "bvadd",
        &["x0", &m("x1", B32), &m("x2", B64), &m("x3", B96)],
    );
    let y = app(
        "bvadd",
        &["y0", &m("y1", B32), &m("y2", B64), &m("y3", B96)],
    );
    let mut terms = Vec::new();
    for j in 0..4 {
        for i in 0..(4 - j) {
            let p = m(&format!("x{i}"), &format!("y{j}"));
            terms.push(if i + j == 0 { p } else { m(&p, pow_col(i + j)) });
        }
    }
    let refs: Vec<&str> = terms.iter().map(String::as_str).collect();
    let claim = eq(&m(&x, &y), &app("bvadd", &refs));
    general(
        "ring",
        "4-limb 128-bit ring distributivity modulo 2^128",
        &[
            ("x0", 128),
            ("x1", 128),
            ("x2", 128),
            ("x3", 128),
            ("y0", 128),
            ("y1", 128),
            ("y2", 128),
            ("y3", 128),
        ],
        &claim,
    )
}

pub(crate) fn shift_mul_lemma() -> Certificate {
    let claim = and(&[
        eq(&app("bvmul", &["u", B32]), &shift_col("u", 1)),
        eq(&app("bvmul", &["u", B64]), &shift_col("u", 2)),
        eq(&app("bvmul", &["u", B96]), &shift_col("u", 3)),
    ]);
    general(
        "shift_mul",
        "multiplying a 128-bit word by 2^32, 2^64, or 2^96 shifts by whole words",
        &[("u", 128)],
        &claim,
    )
}

pub(crate) fn expand_ring_s_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: ring_s\nclaim: 4-limb 128-bit distributivity with word shifts");
    s.raw(&mul_exact(128));
    let xs: Vec<String> = (0..4)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(128)))
        .collect();
    let ys: Vec<String> = (0..4)
        .map(|i| s.declare(&format!("y{i}"), Sort::Bv(128)))
        .collect();
    for i in 1..4 {
        s.assert_named(
            &format!("plan_sx{i}"),
            &eq(&mul128(&xs[i], pow_col(i)), &shift_col(&xs[i], i)),
        );
        s.assert_named(
            &format!("plan_sy{i}"),
            &eq(&mul128(&ys[i], pow_col(i)), &shift_col(&ys[i], i)),
        );
    }
    let mut mul_terms = Vec::new();
    let mut sh_terms = Vec::new();
    for (j, yj) in ys.iter().enumerate() {
        for (i, xi) in xs.iter().enumerate().take(4 - j) {
            let p = mul128(xi, yj);
            if i + j == 0 {
                mul_terms.push(p.clone());
                sh_terms.push(p);
            } else {
                let col = i + j;
                let pm = mul128(&p, pow_col(col));
                let ps = shift_col(&p, col);
                s.assert_named(&format!("plan_sp_{i}_{j}"), &eq(&pm, &ps));
                mul_terms.push(pm);
                sh_terms.push(ps);
            }
        }
    }
    let xm = app(
        "bvadd",
        &[
            &xs[0],
            &mul128(&xs[1], B32),
            &mul128(&xs[2], B64),
            &mul128(&xs[3], B96),
        ],
    );
    let ym = app(
        "bvadd",
        &[
            &ys[0],
            &mul128(&ys[1], B32),
            &mul128(&ys[2], B64),
            &mul128(&ys[3], B96),
        ],
    );
    let m_refs: Vec<&str> = mul_terms.iter().map(String::as_str).collect();
    s.assert_named("plan_ring", &eq(&mul128(&xm, &ym), &app("bvadd", &m_refs)));
    let xs_s = app(
        "bvadd",
        &[
            &xs[0],
            &shift_col(&xs[1], 1),
            &shift_col(&xs[2], 2),
            &shift_col(&xs[3], 3),
        ],
    );
    let ys_s = app(
        "bvadd",
        &[
            &ys[0],
            &shift_col(&ys[1], 1),
            &shift_col(&ys[2], 2),
            &shift_col(&ys[3], 3),
        ],
    );
    let s_refs: Vec<&str> = sh_terms.iter().map(String::as_str).collect();
    let claim = eq(&mul128(&xs_s, &ys_s), &app("bvadd", &s_refs));
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    let inputs = xs.into_iter().chain(ys).collect();
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan ring_s".into(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: vec![expand_ring_lemma(), shift_mul_lemma()],
        refine: None,
    }
}

pub(crate) fn zext_mul_lemma() -> Certificate {
    let lhs = app("bvmul", &[&zext(96, "w"), &zext(96, "k")]);
    let rhs = zext(64, &app("bvmul", &[&zext(32, "w"), &zext(32, "k")]));
    general(
        "zext_mul",
        "zero-extended 32x32 product in 128 bits equals zero-extended 64-bit product",
        &[("w", 32), ("k", 32)],
        &eq(&lhs, &rhs),
    )
}

fn mul_zero_lemma() -> Certificate {
    general(
        "mul_zero",
        "multiplying any 128-bit word by zero yields zero",
        &[("u", 128)],
        &eq(&app("bvmul", &["u", "(_ bv0 128)"]), "(_ bv0 128)"),
    )
}

pub(crate) fn place_split_lemma() -> Certificate {
    let pair = app("concat", &["hi", "lo"]);
    let claim = and(&[
        eq(
            &place_128(&pair, 0),
            &app("bvadd", &[&word_col("lo", 0), &word_col("hi", 1)]),
        ),
        eq(
            &place_128(&pair, 1),
            &app("bvadd", &[&word_col("lo", 1), &word_col("hi", 2)]),
        ),
        eq(
            &place_128(&pair, 2),
            &app("bvadd", &[&word_col("lo", 2), &word_col("hi", 3)]),
        ),
    ]);
    general(
        "place_split",
        "placing a 64-bit word pair equals summing its placed 32-bit halves",
        &[("hi", 32), ("lo", 32)],
        &claim,
    )
}

pub(crate) fn place_zext_lemma() -> Certificate {
    let z = zext(32, "x");
    let claim = and(&[
        eq(&place_128(&z, 0), &word_col("x", 0)),
        eq(&place_128(&z, 1), &word_col("x", 1)),
        eq(&place_128(&z, 2), &word_col("x", 2)),
        eq(&place_128(&z, 3), &word_col("x", 3)),
    ]);
    general(
        "place_zext",
        "placing a zero-extended 32-bit word equals placing the 32-bit word",
        &[("x", 32)],
        &claim,
    )
}

pub(crate) fn carry_place_lemma() -> Certificate {
    let s = app("bvadd", &["a", "b"]);
    let k = ite(&app("bvult", &[&s, "a"]), &lit(32, 1), &lit(32, 0));
    let claim = and(&[
        eq(
            &app("bvadd", &[&word_col("a", 1), &word_col("b", 1)]),
            &app("bvadd", &[&word_col(&s, 1), &word_col(&k, 2)]),
        ),
        eq(
            &app("bvadd", &[&word_col("a", 2), &word_col("b", 2)]),
            &app("bvadd", &[&word_col(&s, 2), &word_col(&k, 3)]),
        ),
    ]);
    general(
        "carry_place",
        "a 32-bit add with carry preserves its placed 128-bit sum",
        &[("a", 32), ("b", 32)],
        &claim,
    )
}

pub(crate) fn top_add_lemma() -> Certificate {
    let claim = eq(
        &word_col(&app("bvadd", &["a", "b"]), 3),
        &app("bvadd", &[&word_col("a", 3), &word_col("b", 3)]),
    );
    general(
        "top_add",
        "wrapping 32-bit addition in column 3 equals 128-bit addition",
        &[("a", 32), ("b", 32)],
        &claim,
    )
}

pub(crate) fn word_sum_lemma() -> Certificate {
    let lhs = app("concat", &["a3", "a2", "a1", "a0"]);
    let rhs = app(
        "bvadd",
        &[
            &zext(96, "a0"),
            &shift_col(&zext(96, "a1"), 1),
            &shift_col(&zext(96, "a2"), 2),
            &shift_col(&zext(96, "a3"), 3),
        ],
    );
    general(
        "word_sum",
        "concatenation of four 32-bit words equals sum of word-shifted zero-extensions",
        &[("a0", 32), ("a1", 32), ("a2", 32), ("a3", 32)],
        &eq(&lhs, &rhs),
    )
}

/// Abstract 128-bit expansion of `mul128(concat(a3..a0), c)` into placed 64-bit
/// word products, proved via constant-free algebraic sub-lemmas.
pub(crate) fn expand_lemma(c: u128) -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: expand\nclaim: 128-bit constant product equals sum of placed 32x32 word products");
    s.raw(&mul_exact(128));
    let a: Vec<String> = (0..4)
        .map(|i| s.declare(&format!("a{i}"), Sort::Bv(32)))
        .collect();
    let cs = [
        c as u32,
        (c >> 32) as u32,
        (c >> 64) as u32,
        (c >> 96) as u32,
    ];
    let xs: Vec<String> = a.iter().map(|ai| zext(96, ai)).collect();
    let ys: Vec<String> = cs
        .iter()
        .map(|&k| zext(96, &lit(32, u64::from(k))))
        .collect();
    let full = app("concat", &[&a[3], &a[2], &a[1], &a[0]]);
    let xs_sum = app(
        "bvadd",
        &[
            &xs[0],
            &shift_col(&xs[1], 1),
            &shift_col(&xs[2], 2),
            &shift_col(&xs[3], 3),
        ],
    );
    let ys_sum = app(
        "bvadd",
        &[
            &ys[0],
            &shift_col(&ys[1], 1),
            &shift_col(&ys[2], 2),
            &shift_col(&ys[3], 3),
        ],
    );
    s.assert_named("plan_word_sum_a", &eq(&full, &xs_sum));
    s.assert_named("plan_word_sum_c", &eq(&format!("(_ bv{c} 128)"), &ys_sum));
    let mut ring_terms = Vec::new();
    let mut placed = Vec::new();
    let mut need_zero = false;
    let mut need_zext = false;
    for (j, &k) in cs.iter().enumerate() {
        let k32 = lit(32, u64::from(k));
        for i in 0..(4 - j) {
            let p128 = mul128(&xs[i], &ys[j]);
            ring_terms.push(shift_col(&p128, i + j));
            if k == 0 {
                need_zero = true;
                s.assert_named(&format!("plan_zero_{i}_{j}"), &eq(&p128, "(_ bv0 128)"));
            } else {
                need_zext = true;
                let p64 = mul(64, &zext(32, &a[i]), &zext(32, &k32));
                s.assert_named(&format!("plan_zext_{i}_{j}"), &eq(&p128, &zext(64, &p64)));
                placed.push(place_128(&p64, i + j));
            }
        }
    }
    let ring_refs: Vec<&str> = ring_terms.iter().map(String::as_str).collect();
    s.assert_named(
        "plan_ring_s",
        &eq(&mul128(&xs_sum, &ys_sum), &app("bvadd", &ring_refs)),
    );
    let rhs = match placed.as_slice() {
        [] => "(_ bv0 128)".to_string(),
        [only] => only.clone(),
        _ => {
            let refs: Vec<&str> = placed.iter().map(String::as_str).collect();
            app("bvadd", &refs)
        }
    };
    let claim = eq(&mul128(&full, &format!("(_ bv{c} 128)")), &rhs);
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    let mut lemmas = vec![word_sum_lemma(), expand_ring_s_lemma()];
    if need_zext {
        lemmas.push(zext_mul_lemma());
    }
    if need_zero {
        lemmas.push(mul_zero_lemma());
    }
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan expand".into(),
        query: two_checks(&premises, &s),
        inputs: a,
        lemmas,
        refine: None,
    }
}
