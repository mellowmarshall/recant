//! The bits of LLVM's integer operators on `w`-bit vectors, and the
//! conditions under which their flags make them poison (LLVM Language
//! Reference, "Binary Operations", "icmp", the bit-manipulation and
//! min/max intrinsics, `llvm.abs`). `crate::llvm_bv` adds operand poison
//! and `llvm.abs`'s flag; `crate::llvm_walk` states division by zero.

use crate::smtlib::{app, eq, extract, ite, lit, mul, not, or, sext, zext};

/// `a op b` with `flags`: the bits, and when the flags or the shift
/// amount make the result poison.
pub(crate) fn bin(
    op: &str,
    flags: &[String],
    a: &str,
    b: &str,
    w: u32,
) -> Result<(String, String), String> {
    let has = |f: &str| flags.iter().any(|x| x == f);
    let op_w = |f: &str, n: u32, x: &str, y: &str| match f {
        "mul" => mul(n, x, y),
        _ => app(f, &[x, y]),
    };
    let wide = |ext: fn(u32, &str) -> String, k: u32, f: &str| {
        // the operator on operands widened by k bits, against the narrow
        // result widened the same way
        let full = op_w(f, w + k, &ext(k, a), &ext(k, b));
        let narrow = ext(k, &op_w(f, w, a, b));
        not(&eq(&full, &narrow))
    };
    let over = lit(w, u64::from(w));
    let oversized = app("bvuge", &[b, &over]);
    let mut fail = Vec::new();
    let bits = match op {
        "add" | "sub" | "mul" => {
            let f = match op {
                "add" => "bvadd",
                "sub" => "bvsub",
                _ => "mul",
            };
            // one extra bit holds any carry of add and sub; mul needs w
            let k = if op == "mul" { w } else { 1 };
            if has("nuw") {
                fail.push(match op {
                    "sub" => app("bvult", &[a, b]),
                    _ => wide(zext, k, f),
                });
            }
            if has("nsw") {
                fail.push(wide(sext, k, f));
            }
            op_w(f, w, a, b)
        }
        "and" | "or" | "xor" => {
            if has("disjoint") {
                fail.push(not(&eq(&app("bvand", &[a, b]), &lit(w, 0))));
            }
            app(&format!("bv{op}"), &[a, b])
        }
        "shl" => {
            let r = app("bvshl", &[a, b]);
            fail.push(oversized);
            if has("nuw") {
                fail.push(not(&eq(&app("bvlshr", &[&r, b]), a)));
            }
            if has("nsw") {
                fail.push(not(&eq(&app("bvashr", &[&r, b]), a)));
            }
            r
        }
        "udiv" | "urem" => {
            // a zero (or poison) divisor is undefined behaviour, which the
            // walk states as a precondition (`crate::llvm_walk`)
            let (q, r) = (app("bvudiv", &[a, b]), app("bvurem", &[a, b]));
            return Ok(division(op, flags, &q, &r, w));
        }
        "lshr" | "ashr" => {
            let r = app(&format!("bv{op}"), &[a, b]);
            fail.push(oversized);
            if has("exact") {
                fail.push(not(&eq(&app("bvshl", &[&r, b]), a)));
            }
            r
        }
        _ => return Err(format!("operator `{op}`")),
    };
    Ok((bits, or(&fail)))
}

/// `udiv` or `urem` (`op`) with `flags`, of quotient `q` and remainder
/// `r`: the bits, and when `exact` makes the result poison. The one
/// statement of the division's flags, for either reading of `q` and `r`
/// (`crate::llvm_bv::euclid`).
pub(crate) fn division(op: &str, flags: &[String], q: &str, r: &str, w: u32) -> (String, String) {
    let bits = match op {
        "udiv" => q.to_string(),
        _ => r.to_string(),
    };
    let exact = flags.iter().any(|f| f == "exact");
    let fail = match exact {
        true => not(&eq(r, &lit(w, 0))),
        false => "false".into(),
    };
    (bits, fail)
}

/// The `Bool` of `icmp pred a, b`.
pub(crate) fn icmp(pred: &str, a: &str, b: &str) -> Result<String, String> {
    Ok(match pred {
        "eq" => eq(a, b),
        "ne" => not(&eq(a, b)),
        "ugt" | "uge" | "ult" | "ule" | "sgt" | "sge" | "slt" | "sle" => {
            app(&format!("bv{pred}"), &[a, b])
        }
        _ => return Err(format!("predicate `{pred}`")),
    })
}

/// The bits of `llvm.<name>.iw(args)`.
pub(crate) fn intrinsic(name: &str, args: &[&str], w: u32) -> Result<String, String> {
    let pick = |cmp: &str, a: &str, b: &str| ite(&app(cmp, &[a, b]), a, b);
    Ok(match (name, args) {
        ("umin", [a, b]) => pick("bvule", a, b),
        ("umax", [a, b]) => pick("bvuge", a, b),
        ("smin", [a, b]) => pick("bvsle", a, b),
        ("smax", [a, b]) => pick("bvsge", a, b),
        ("usub.sat", [a, b]) => ite(&app("bvult", &[a, b]), &lit(w, 0), &app("bvsub", &[a, b])),
        // the flag decides only poison (`crate::llvm_bv`)
        ("abs", [a, _]) => ite(&app("bvslt", &[a, &lit(w, 0)]), &app("bvneg", &[a]), a),
        // count leading zero bits from MSB down to LSB (returns w when a == 0);
        // the flag decides only poison (`crate::llvm_bv`)
        ("ctlz", [a, _]) => (0..w).fold(lit(w, u64::from(w)), |acc, i| {
            let bit = extract(i, i, a);
            ite(&eq(&bit, "#b1"), &lit(w, u64::from(w - 1 - i)), &acc)
        }),
        // -1, 0 or 1 by the signed order
        ("scmp", [a, b]) => ite(
            &app("bvslt", &[a, b]),
            &lit(w, u64::MAX >> (64 - w)),
            &ite(&eq(a, b), &lit(w, 0), &lit(w, 1)),
        ),
        // the sum of the w bits, each widened to w
        ("ctpop", [a]) => (0..w)
            .map(|i| zext(w - 1, &extract(i, i, a)))
            .reduce(|x, y| app("bvadd", &[&x, &y]))
            .unwrap_or_default(),
        // bit i of the result is bit w - 1 - i of a
        ("bitreverse", [a]) => {
            let bits: Vec<String> = (0..w).map(|i| extract(i, i, a)).collect();
            bits.into_iter()
                .reduce(|hi, lo| app("concat", &[&hi, &lo]))
                .unwrap_or_default()
        }
        // byte k of the result is byte 3 - k of a (`i32` only, #722)
        ("bswap", [a]) if w == 32 => {
            let bytes = (0..4).map(|k| extract(8 * k + 7, 8 * k, a));
            bytes
                .reduce(|hi, lo| app("concat", &[&hi, &lo]))
                .unwrap_or_default()
        }
        // the funnel shifts: a:b shifted by c modulo w, then the high
        // (fshl) or low (fshr) w bits
        ("fshl" | "fshr", [a, b, c]) => {
            let s = zext(w, &app("bvurem", &[c, &lit(w, u64::from(w))]));
            let ab = app("concat", &[a, b]);
            match name {
                "fshl" => extract(2 * w - 1, w, &app("bvshl", &[&ab, &s])),
                _ => extract(w - 1, 0, &app("bvlshr", &[&ab, &s])),
            }
        }
        // signed 32-bit add/sub overflow flag specified independently via 33-bit
        // sign-extended arithmetic: sext33(a +/- b) != sext33(a) +/- sext33(b)
        ("sadd.overflow", [a, b]) if w == 1 => {
            let exact = app("bvadd", &[&sext(1, a), &sext(1, b)]);
            let wrap = sext(1, &app("bvadd", &[a, b]));
            ite(&not(&eq(&wrap, &exact)), &lit(1, 1), &lit(1, 0))
        }
        ("ssub.overflow", [a, b]) if w == 1 => {
            let exact = app("bvsub", &[&sext(1, a), &sext(1, b)]);
            let wrap = sext(1, &app("bvsub", &[a, b]));
            ite(&not(&eq(&wrap, &exact)), &lit(1, 1), &lit(1, 0))
        }
        _ => {
            return Err(format!(
                "intrinsic llvm.{name} with {} arguments",
                args.len()
            ));
        }
    })
}
