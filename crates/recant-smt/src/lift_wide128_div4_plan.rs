//! General decomposed stage and pin lemmas for general four-word restoring
//! `sdiv i128` (`crate::lift_wide128_div4`, #1730): pairs with
//! `crate::lift_wide128_div4_ring` so every 258-bit product identity is proved
//! without bit-blasting a 128×128 `bvmul`.

use crate::cert::Certificate;
use crate::lift_wide128_div_plan::eval;
pub(crate) use crate::lift_wide128_div4_ring::{
    cert, decl_prod, fresh, prod, step_mul258, twice_concat, unique_claim, unique258, z258, zero258,
};
use crate::llvm_bv;
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not, zext};
use std::collections::HashMap;

/// Concatenate four 32-bit words (low to high) into 128 bits.
pub(crate) fn cat4(ws: &[String]) -> String {
    app("concat", &[&ws[3], &ws[2], &ws[1], &ws[0]])
}

/// The 258-bit division invariant `V = prod258(Q, z258(D)) + z258(R)` and `R < D`.
pub(crate) fn inv(d: &str, (v, q, r): (&str, &str, &str)) -> String {
    and(&[
        eq(v, &app("bvadd", &[&prod(q, &z258(d, 128)), &z258(r, 128)])),
        app("bvult", &[r, d]),
    ])
}

/// A stage transition with concat doubling (`v2 = v||b`, `q2 = q||c`).
pub(crate) fn step_concat(
    d: &str,
    from: (&str, &str, &str),
    to: (&str, &str, &str),
    (b, c): (&str, &str),
) -> String {
    let shift = |x: &str, bit: &str| app("concat", &[&extract(256, 0, x), bit]);
    app(
        "=>",
        &[
            &and(&[
                inv(d, from),
                eq(to.0, &shift(from.0, b)),
                eq(to.1, &shift(from.1, c)),
            ]),
            &inv(d, to),
        ],
    )
}

/// A stage transition with additive doubling (`v2 = v + v + b`, `q2 = q + q + c`).
fn step_add(
    d: &str,
    from: (&str, &str, &str),
    to: (&str, &str, &str),
    (b, c): (&str, &str),
) -> String {
    let twice = |x: &str, bit: &str| app("bvadd", &[x, x, &z258(bit, 1)]);
    app(
        "=>",
        &[
            &and(&[
                inv(d, from),
                eq(to.0, &twice(from.0, b)),
                eq(to.1, &twice(from.1, c)),
            ]),
            &inv(d, to),
        ],
    )
}

/// Intermediate and output terms of one 4-word restoring division stage.
pub(crate) struct StageTerms {
    pub(crate) c: String,
    pub(crate) r2: [String; 4],
    pub(crate) ys: [String; 4],
    pub(crate) ds: [String; 4],
    pub(crate) bo: String,
}

/// Evaluate `llvm_wide128_div::stage4_lines` on `(r, e, b)`.
pub(crate) fn template_full(
    s: &mut Script,
    r: &[&str; 4],
    e: &str,
    b: &[&str; 4],
) -> Result<StageTerms, String> {
    let mut env = HashMap::new();
    for j in 0..4 {
        env.insert(format!("xr{j}"), llvm_bv::value(r[j], "false", 32));
        env.insert(format!("xb{j}"), llvm_bv::value(b[j], "false", 32));
    }
    env.insert("xe".into(), llvm_bv::value(e, "false", 32));
    let lines = crate::llvm_wide128_div::stage4_lines(
        "t",
        0,
        &["%xr0", "%xr1", "%xr2", "%xr3"],
        "%xe",
        &["%xb0", "%xb1", "%xb2", "%xb3"],
    );
    eval(s, &mut env, &lines)?;
    let get = |n: &str| {
        env.get(n)
            .map(|v| v.bits.clone())
            .ok_or_else(|| format!("no `{n}`"))
    };
    let c = extract(31, 31, &get("t.m0")?);
    let r2 = [
        get("t.r1.0")?,
        get("t.r1.1")?,
        get("t.r1.2")?,
        get("t.r1.3")?,
    ];
    let ys = [
        get("t.y0.0")?,
        get("t.y0.1")?,
        get("t.y0.2")?,
        get("t.y0.3")?,
    ];
    let ds = [
        get("t.d0.0")?,
        get("t.d0.1")?,
        get("t.d0.2")?,
        get("t.d0.3")?,
    ];
    let bo = eq(&get("t.bo0")?, &lit(1, 1));
    Ok(StageTerms { c, r2, ys, ds, bo })
}

/// Evaluate `stage4_lines` on `(r, e, b)`, returning `(quotient_bit, next_r)`.
pub(crate) fn template(
    s: &mut Script,
    r: &[&str; 4],
    e: &str,
    b: &[&str; 4],
) -> Result<(String, [String; 4]), String> {
    let t = template_full(s, r, e, b)?;
    Ok((t.c, t.r2))
}

/// `sub4`: the 20-line 4-word subtraction computes `Y - B` and borrow `Y < B`.
fn sub4() -> Result<Certificate, String> {
    let names = [
        ("y0", 32),
        ("y1", 32),
        ("y2", 32),
        ("y3", 32),
        ("b0", 32),
        ("b1", 32),
        ("b2", 32),
        ("b3", 32),
    ];
    let (mut s, ns) = fresh(
        "sub4 computes 128-bit difference and unsigned borrow",
        &names,
    );
    let mut env = HashMap::new();
    for j in 0..4 {
        env.insert(
            format!("y{j}"),
            llvm_bv::value(&format!("y{j}"), "false", 32),
        );
        env.insert(
            format!("b{j}"),
            llvm_bv::value(&format!("b{j}"), "false", 32),
        );
    }
    let lines = crate::llvm_wide128_div::sub4_lines(
        "s",
        0,
        &["%y0", "%y1", "%y2", "%y3"],
        &["%b0", "%b1", "%b2", "%b3"],
    );
    eval(&mut s, &mut env, &lines)?;
    let get = |n: &str| {
        env.get(n)
            .map(|v| v.bits.clone())
            .ok_or_else(|| format!("no `{n}`"))
    };
    let ds = [
        get("s.d0.0")?,
        get("s.d0.1")?,
        get("s.d0.2")?,
        get("s.d0.3")?,
    ];
    let bo = eq(&get("s.bo0")?, &lit(1, 1));
    let y = app("concat", &["y3", "y2", "y1", "y0"]);
    let b = app("concat", &["b3", "b2", "b1", "b0"]);
    let claim = and(&[
        eq(&cat4(&ds), &app("bvsub", &[&y, &b])),
        eq(&bo, &app("bvult", &[&y, &b])),
    ]);
    Ok(cert("sub4", s, ns, &claim, Vec::new()))
}

const STAGE_NAMES: [(&str, u32); 13] = [
    ("r0", 32),
    ("r1", 32),
    ("r2", 32),
    ("r3", 32),
    ("b0", 32),
    ("b1", 32),
    ("b2", 32),
    ("b3", 32),
    ("e", 32),
    ("v", 258),
    ("q", 258),
    ("v2", 258),
    ("q2", 258),
];

/// `stage_add`: one 4-word stage preserves `inv` under additive doubling.
fn stage_add() -> Result<Certificate, String> {
    let (mut s, ns) = fresh(
        "stage4 preserves invariant under additive doubling",
        &STAGE_NAMES,
    );
    decl_prod(&mut s);
    let StageTerms { c, r2, ys, ds, bo } = template_full(
        &mut s,
        &["r0", "r1", "r2", "r3"],
        "e",
        &["b0", "b1", "b2", "b3"],
    )?;
    let r = app("concat", &["r3", "r2", "r1", "r0"]);
    let d = app("concat", &["b3", "b2", "b1", "b0"]);
    let zd = z258(&d, 128);
    let y128 = cat4(&ys);
    s.assert_named(
        "plan_sub4",
        &and(&[
            eq(&cat4(&ds), &app("bvsub", &[&y128, &d])),
            eq(&bo, &app("bvult", &[&y128, &d])),
        ]),
    );
    let cd = ite(&eq(&c, &lit(1, 1)), &zd, &lit(258, 0));
    s.assert_named(
        "plan_step_mul258",
        &app(
            "=>",
            &[
                &eq("q2", &app("bvadd", &["q", "q", &z258(&c, 1)])),
                &eq(
                    &prod("q2", &zd),
                    &app("bvadd", &[&prod("q", &zd), &prod("q", &zd), &cd]),
                ),
            ],
        ),
    );
    let claim = step_add(
        &d,
        ("v", "q", &r),
        ("v2", "q2", &cat4(&r2)),
        (&extract(31, 31, "e"), &c),
    );
    Ok(cert(
        "stage_add",
        s,
        ns,
        &claim,
        vec![sub4()?, step_mul258()],
    ))
}

/// `stage`: one 4-word stage preserves `inv` under concat doubling (`v2 = v||bit`, `q2 = q||c`).
pub(crate) fn stage() -> Result<Certificate, String> {
    let (mut s, ns) = fresh(
        "stage4 preserves invariant under concat doubling",
        &STAGE_NAMES,
    );
    decl_prod(&mut s);
    let (c, r2) = template(
        &mut s,
        &["r0", "r1", "r2", "r3"],
        "e",
        &["b0", "b1", "b2", "b3"],
    )?;
    let r = app("concat", &["r3", "r2", "r1", "r0"]);
    let d = app("concat", &["b3", "b2", "b1", "b0"]);
    let bit = extract(31, 31, "e");
    let r2_cat = cat4(&r2);
    s.assert_named(
        "plan_twice_v",
        &eq(
            &app("concat", &[&extract(256, 0, "v"), &bit]),
            &app("bvadd", &["v", "v", &z258(&bit, 1)]),
        ),
    );
    s.assert_named(
        "plan_twice_q",
        &eq(
            &app("concat", &[&extract(256, 0, "q"), &c]),
            &app("bvadd", &["q", "q", &z258(&c, 1)]),
        ),
    );
    s.assert_named(
        "plan_stage_add",
        &step_add(&d, ("v", "q", &r), ("v2", "q2", &r2_cat), (&bit, &c)),
    );
    let claim = step_concat(&d, ("v", "q", &r), ("v2", "q2", &r2_cat), (&bit, &c));
    Ok(cert(
        "stage",
        s,
        ns,
        &claim,
        vec![stage_add()?, twice_concat()],
    ))
}

/// The plan's root general lemmas: `zero258`, `stage` (with `stage_add`,
/// `sub4`, `step_mul258`, `twice_concat`), and `unique258` (with `ring258`,
/// `fit256`, `bound64`, `ring16_s`, `ring16`, `shift_mul258`).
pub fn general_lemmas() -> Result<Vec<Certificate>, String> {
    Ok(vec![zero258(), stage()?, unique258()])
}

/// The signed division reading at `4*w` bits: `|n| = q * |d| + r` with `r < |d|`,
/// negated when `(n < 0) xor (d < 0)`.
pub(crate) fn signed(n: &str, d: &str, bw: u32, q: &str) -> String {
    let neg_n = app("bvslt", &[n, &lit(bw, 0)]);
    let neg_d = app("bvslt", &[d, &lit(bw, 0)]);
    ite(&app("xor", &[&neg_n, &neg_d]), &app("bvneg", &[q]), q)
}

/// Pin the 4-word signed division reading against `bvsdiv` at `w` bits a word
/// (`4*w`-bit dividend and divisor; `w = 2` -> 8-bit `bvsdiv`).
pub fn pin(w: u32) -> Certificate {
    let bw = 4 * w;
    let wide = 2 * bw + 2;
    let (mut s, ns) = fresh("the 4-word sdiv reading is bvsdiv", &[("n", bw), ("d", bw)]);
    s.assert_named("pin_divisor", &not(&eq("d", &lit(bw, 0))));
    let q = s.declare("pin_q", Sort::Bv(bw));
    let r = s.declare("pin_r", Sort::Bv(bw));
    let u = ite(
        &app("bvslt", &["n", &lit(bw, 0)]),
        &app("bvneg", &["n"]),
        "n",
    );
    let b = ite(
        &app("bvslt", &["d", &lit(bw, 0)]),
        &app("bvneg", &["d"]),
        "d",
    );
    let ext = |x: &str| zext(wide - bw, x);
    s.assert_named(
        "pin_eq",
        &eq(
            &ext(&u),
            &app("bvadd", &[&app("bvmul", &[&ext(&q), &ext(&b)]), &ext(&r)]),
        ),
    );
    s.assert_named("pin_rem", &app("bvult", &[&r, &b]));
    let claim = eq(&signed("n", "d", bw, &q), &app("bvsdiv", &["n", "d"]));
    cert(
        &format!("pin at {w} bits a word"),
        s,
        ns,
        &claim,
        Vec::new(),
    )
}
