//! 258-bit product, scaling, distributivity, fitting, and uniqueness lemmas
//! for general four-word restoring `sdiv i128` (`crate::lift_wide128_div4_plan`,
//! #1730): proves every product identity without bit-blasting a 128×128 `bvmul`.

use crate::cert::{Certificate, Claim, two_checks};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not, zext};

const MAX32_SQ: &str = "(_ bv18446744065119617025 258)";
const MAX128_SQ: &str =
    "(_ bv115792089237316195423570985008687907852589419931798687112530834793049593217025 258)";

const POW_COL: [&str; 6] = [
    "(_ bv4294967296 258)",
    "(_ bv18446744073709551616 258)",
    "(_ bv79228162514264337593543950336 258)",
    "(_ bv340282366920938463463374607431768211456 258)",
    "(_ bv1461501637330902918203684832716283019655932542976 258)",
    "(_ bv6277101735386680763835789423207666416102355444464034512896 258)",
];

const PROD_DECL: &str = "(declare-fun prod258 ((_ BitVec 258) (_ BitVec 258)) (_ BitVec 258))";

/// Declare uninterpreted `prod258` in `s`.
pub(crate) fn decl_prod(s: &mut Script) {
    s.declare_fun(PROD_DECL);
}

/// `(prod258 a b)` at 258 bits.
pub(crate) fn prod(a: &str, b: &str) -> String {
    app("prod258", &[a, b])
}

/// `x` (`w` bits) zero-extended to 258 bits.
pub(crate) fn z258(x: &str, w: u32) -> String {
    match w {
        258 => x.to_string(),
        _ => zext(258 - w, x),
    }
}

/// Shift a 258-bit term left by `32 * col` bits using `concat`/`extract`.
fn sh258(t: &str, col: usize) -> String {
    match col {
        0 => t.to_string(),
        _ => {
            let s = 32 * col as u32;
            app("concat", &[&extract(257 - s, 0, t), &lit(s, 0)])
        }
    }
}

/// Package a plan lemma certificate.
pub(crate) fn cert(
    name: &str,
    mut s: Script,
    inputs: Vec<String>,
    claim: &str,
    lemmas: Vec<Certificate>,
) -> Certificate {
    let premises = s.clone();
    s.assert_named("plan_differs", &not(claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 sdiv4 plan {name}"),
        query: two_checks(&premises, &s),
        inputs,
        lemmas,
        refine: None,
    }
}

/// Create a fresh script and declare `names`.
pub(crate) fn fresh(what: &str, names: &[(&str, u32)]) -> (Script, Vec<String>) {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma (sdiv4 plan)\nclaim: {what}"
    ));
    let ns = names
        .iter()
        .map(|(n, w)| s.declare(n, Sort::Bv(*w)))
        .collect();
    (s, ns)
}

/// `zero258`: `0 * d = 0` at 258 bits.
pub(crate) fn zero258() -> Certificate {
    let (s, ns) = fresh("0 * d = 0 in 258 bits", &[("d", 258)]);
    let claim = eq(&app("bvmul", &[&lit(258, 0), "d"]), &lit(258, 0));
    cert("zero258", s, ns, &claim, Vec::new())
}

/// `bound64`: `zext226(w) * zext226(k) <= (2^32 - 1)^2` in 258 bits.
fn bound64() -> Certificate {
    let (s, ns) = fresh(
        "32x32 product <= (2^32 - 1)^2 in 258 bits",
        &[("w", 32), ("k", 32)],
    );
    let claim = app(
        "bvule",
        &[&app("bvmul", &[&z258("w", 32), &z258("k", 32)]), MAX32_SQ],
    );
    cert("bound64", s, ns, &claim, Vec::new())
}

/// `shift_mul258`: multiplying by `2^(32*col)` shifts left by `32*col` bits.
fn shift_mul258() -> Certificate {
    let (s, ns) = fresh(
        "2^(32*col) scaling is word shift in 258 bits",
        &[("u", 258)],
    );
    let eqs: Vec<String> = (1..=6)
        .map(|col| eq(&app("bvmul", &["u", POW_COL[col - 1]]), &sh258("u", col)))
        .collect();
    cert("shift_mul258", s, ns, &and(&eqs), Vec::new())
}

/// `ring16`: 4x4 limb distributivity in 258 bits.
fn ring16() -> Certificate {
    let names = [
        ("x0", 258),
        ("x1", 258),
        ("x2", 258),
        ("x3", 258),
        ("y0", 258),
        ("y1", 258),
        ("y2", 258),
        ("y3", 258),
    ];
    let (s, ns) = fresh("4x4 limb distributivity in 258 bits", &names);
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let x = app(
        "bvadd",
        &[
            "x0",
            &m("x1", POW_COL[0]),
            &m("x2", POW_COL[1]),
            &m("x3", POW_COL[2]),
        ],
    );
    let y = app(
        "bvadd",
        &[
            "y0",
            &m("y1", POW_COL[0]),
            &m("y2", POW_COL[1]),
            &m("y3", POW_COL[2]),
        ],
    );
    let mut terms = Vec::with_capacity(16);
    for i in 0..4 {
        for j in 0..4 {
            let p = m(&format!("x{i}"), &format!("y{j}"));
            terms.push(if i + j == 0 {
                p
            } else {
                m(&p, POW_COL[i + j - 1])
            });
        }
    }
    let refs: Vec<&str> = terms.iter().map(String::as_str).collect();
    let claim = eq(&m(&x, &y), &app("bvadd", &refs));
    cert("ring16", s, ns, &claim, Vec::new())
}

/// `ring16_s`: 4x4 limb distributivity with shift-concat (`prod258`), from `ring16` + `shift_mul258`.
fn ring16_s() -> Certificate {
    let names = [
        ("x0", 258),
        ("x1", 258),
        ("x2", 258),
        ("x3", 258),
        ("y0", 258),
        ("y1", 258),
        ("y2", 258),
        ("y3", 258),
    ];
    let (mut s, ns) = fresh("4x4 limb distributivity with shifts in 258 bits", &names);
    decl_prod(&mut s);
    for i in 1..4 {
        let (xi, yi) = (format!("x{i}"), format!("y{i}"));
        s.assert_named(
            &format!("sx_{i}"),
            &eq(&prod(&xi, POW_COL[i - 1]), &sh258(&xi, i)),
        );
        s.assert_named(
            &format!("sy_{i}"),
            &eq(&prod(&yi, POW_COL[i - 1]), &sh258(&yi, i)),
        );
    }
    let xm = app(
        "bvadd",
        &[
            "x0",
            &prod("x1", POW_COL[0]),
            &prod("x2", POW_COL[1]),
            &prod("x3", POW_COL[2]),
        ],
    );
    let ym = app(
        "bvadd",
        &[
            "y0",
            &prod("y1", POW_COL[0]),
            &prod("y2", POW_COL[1]),
            &prod("y3", POW_COL[2]),
        ],
    );
    let xs = app(
        "bvadd",
        &["x0", &sh258("x1", 1), &sh258("x2", 2), &sh258("x3", 3)],
    );
    let ys = app(
        "bvadd",
        &["y0", &sh258("y1", 1), &sh258("y2", 2), &sh258("y3", 3)],
    );
    let (mut mt, mut st) = (Vec::with_capacity(16), Vec::with_capacity(16));
    for i in 0..4 {
        for j in 0..4 {
            let p = prod(&format!("x{i}"), &format!("y{j}"));
            if i + j == 0 {
                mt.push(p.clone());
                st.push(p);
            } else {
                let pm = prod(&p, POW_COL[i + j - 1]);
                let ps = sh258(&p, i + j);
                s.assert_named(&format!("sp_{i}_{j}"), &eq(&pm, &ps));
                mt.push(pm);
                st.push(ps);
            }
        }
    }
    let mrefs: Vec<&str> = mt.iter().map(String::as_str).collect();
    let srefs: Vec<&str> = st.iter().map(String::as_str).collect();
    s.assert_named("plan_ring16", &eq(&prod(&xm, &ym), &app("bvadd", &mrefs)));
    let claim = eq(&prod(&xs, &ys), &app("bvadd", &srefs));
    cert("ring16_s", s, ns, &claim, vec![ring16(), shift_mul258()])
}

/// `fit256`: `prod258(z258(e), z258(d)) <= (2^128 - 1)^2` for 128-bit `e, d`.
fn fit256() -> Certificate {
    let (mut s, ns) = fresh(
        "128x128 product fits in 256 bits (<= (2^128 - 1)^2)",
        &[("e", 128), ("d", 128)],
    );
    decl_prod(&mut s);
    let xs: Vec<String> = (0..4u32)
        .map(|i| z258(&extract(32 * i + 31, 32 * i, "e"), 32))
        .collect();
    let ys: Vec<String> = (0..4u32)
        .map(|j| z258(&extract(32 * j + 31, 32 * j, "d"), 32))
        .collect();
    let xsum = app(
        "bvadd",
        &[
            &xs[0],
            &sh258(&xs[1], 1),
            &sh258(&xs[2], 2),
            &sh258(&xs[3], 3),
        ],
    );
    let ysum = app(
        "bvadd",
        &[
            &ys[0],
            &sh258(&ys[1], 1),
            &sh258(&ys[2], 2),
            &sh258(&ys[3], 3),
        ],
    );
    let mut terms = Vec::with_capacity(16);
    for (i, xi) in xs.iter().enumerate() {
        for (j, yj) in ys.iter().enumerate() {
            let p = prod(xi, yj);
            s.assert_named(&format!("b64_{i}_{j}"), &app("bvule", &[&p, MAX32_SQ]));
            terms.push(sh258(&p, i + j));
        }
    }
    let refs: Vec<&str> = terms.iter().map(String::as_str).collect();
    s.assert_named(
        "plan_ring16_s",
        &eq(&prod(&xsum, &ysum), &app("bvadd", &refs)),
    );
    let claim = app(
        "bvule",
        &[&prod(&z258("e", 128), &z258("d", 128)), MAX128_SQ],
    );
    cert("fit256", s, ns, &claim, vec![bound64(), ring16_s()])
}

/// `ring258`: `a = b + 1 + e => a * d = b * d + d + e * d` in 258 bits.
fn ring258() -> Certificate {
    let (s, ns) = fresh(
        "a = b + 1 + e => a*d = b*d + d + e*d in 258 bits",
        &[("a", 258), ("b", 258), ("e", 258), ("d", 258)],
    );
    let m = |x: &str| app("bvmul", &[x, "d"]);
    let claim = app(
        "=>",
        &[
            &eq("a", &app("bvadd", &["b", &lit(258, 1), "e"])),
            &eq(&m("a"), &app("bvadd", &[&m("b"), "d", &m("e")])),
        ],
    );
    cert("ring258", s, ns, &claim, Vec::new())
}

/// `step_mul258`: `q2 = q + q + c => q2 * d = q * d + q * d + ite(c=1, d, 0)`.
pub(crate) fn step_mul258() -> Certificate {
    let (s, ns) = fresh(
        "q2 = q + q + c => q2*d = q*d + q*d + c*d in 258 bits",
        &[("q", 258), ("q2", 258), ("d", 258), ("c", 1)],
    );
    let m = |x: &str| app("bvmul", &[x, "d"]);
    let cd = ite(&eq("c", &lit(1, 1)), "d", &lit(258, 0));
    let claim = app(
        "=>",
        &[
            &eq("q2", &app("bvadd", &["q", "q", &z258("c", 1)])),
            &eq(&m("q2"), &app("bvadd", &[&m("q"), &m("q"), &cd])),
        ],
    );
    cert("step_mul258", s, ns, &claim, Vec::new())
}

/// `twice_concat`: `concat(x[256:0], b) = x + x + zext(b)` in 258 bits.
pub(crate) fn twice_concat() -> Certificate {
    let (s, ns) = fresh(
        "concat(x[256:0], b) = x + x + b in 258 bits",
        &[("x", 258), ("b", 1)],
    );
    let claim = eq(
        &app("concat", &[&extract(256, 0, "x"), "b"]),
        &app("bvadd", &["x", "x", &z258("b", 1)]),
    );
    cert("twice_concat", s, ns, &claim, Vec::new())
}

/// Claim of `unique258` for `(g, r1)` and `(q, r2)` modulo `d` (128-bit terms).
pub(crate) fn unique_claim(d: &str, (g, r1): (&str, &str), (q, r2): (&str, &str)) -> String {
    let zd = z258(d, 128);
    let sum = |x: &str, r: &str| app("bvadd", &[&prod(&z258(x, 128), &zd), &z258(r, 128)]);
    app(
        "=>",
        &[
            &and(&[
                eq(&sum(g, r1), &sum(q, r2)),
                app("bvult", &[r1, d]),
                app("bvult", &[r2, d]),
            ]),
            &and(&[eq(g, q), eq(r1, r2)]),
        ],
    )
}

/// `unique258`: 128-bit quotient and remainder are unique for any divisor `d`.
pub(crate) fn unique258() -> Certificate {
    let names = [("g", 128), ("q", 128), ("r1", 128), ("r2", 128), ("d", 128)];
    let (mut s, ns) = fresh("128-bit division quotient and remainder are unique", &names);
    decl_prod(&mut s);
    let zd = z258("d", 128);
    for (k, (a, b)) in [("g", "q"), ("q", "g")].into_iter().enumerate() {
        let e = s.define(
            "e",
            Sort::Bv(128),
            &app("bvsub", &[&app("bvsub", &[a, b]), &lit(128, 1)]),
        );
        let (za, zb, ze) = (z258(a, 128), z258(b, 128), z258(&e, 128));
        let ring = app(
            "=>",
            &[
                &eq(&za, &app("bvadd", &[&zb, &lit(258, 1), &ze])),
                &eq(
                    &prod(&za, &zd),
                    &app("bvadd", &[&prod(&zb, &zd), &zd, &prod(&ze, &zd)]),
                ),
            ],
        );
        let fit = app("bvule", &[&prod(&ze, &zd), MAX128_SQ]);
        s.assert_named(
            &format!("plan_order_{k}"),
            &app("=>", &[&app("bvugt", &[a, b]), &and(&[ring, fit])]),
        );
    }
    let claim = unique_claim("d", ("g", "r1"), ("q", "r2"));
    cert("unique258", s, ns, &claim, vec![ring258(), fit256()])
}
