//! The real programs of the two-word `i64` form (#496) and its near misses:
//! the workloads crate's `fir` and `iir` modules compiled alone as the
//! crate `workloads` (their IR is the workloads crate's for
//! `fir::round_sat_q15` and `iir::round_sat_q14`), and `round_sat_q15`'s
//! IR with one line changed (a few lines for the `phi`, the return and the
//! array, which one line cannot make); and the kernels fixture's
//! `quant::saturating_rounding_doubling_high_mul` with one line changed
//! ([`mul_near_misses`]). recant-lift's `tests/two64.rs` and
//! `tests/two64_mul.rs` and recant-smt's `tests/certs/two64.rs` and
//! `tests/certs/two64_mul.rs` read them.

/// The two real programs: the path of each in the crate `workloads`.
pub const PATHS: [&str; 2] = [
    "workloads::fir::round_sat_q15",
    "workloads::iir::round_sat_q14",
];

/// The root of the crate `workloads`: the workloads crate's own `fir.rs`
/// and `iir.rs` by `#[path]` (one source), `manifest` a crate directory
/// beside `recant-workloads`.
pub fn root(manifest: &str) -> String {
    let src = |m: &str| {
        std::path::Path::new(manifest)
            .join(format!("../recant-workloads/src/{m}.rs"))
            .canonicalize()
            .expect("the workloads source")
    };
    format!(
        "extern crate alloc;\n#[path = {:?}]\npub mod fir;\n#[path = {:?}]\npub mod iir;\n",
        src("fir"),
        src("iir")
    )
}

/// `text` with `old` changed to `new` in the one line that holds it in
/// the function whose `define` line holds `at`.
fn edited(text: &str, at: &str, old: &str, new: &str) -> String {
    let (mut inside, mut hits, mut out) = (false, 0, String::new());
    for line in text.lines() {
        if line.starts_with("define ") {
            inside = line.contains(at);
        }
        let hit = inside && line.contains(old);
        hits += usize::from(hit);
        out.push_str(&if hit {
            line.replace(old, new)
        } else {
            line.to_string()
        });
        out.push('\n');
        if line == "}" {
            inside = false;
        }
    }
    assert_eq!(hits, 1, "`{old}` in the function of `{at}`");
    out
}

const AT: &str = "round_sat_q15";

/// A near miss: what it is, its IR, the lifter's two-word refusal and the
/// checker's (each a part of the refusal's text).
pub struct NearMiss {
    /// What changed.
    pub what: &'static str,
    /// The IR.
    pub ir: String,
    /// In the lifter's refusal (`recant_lift::two64::read`).
    pub lifter: &'static str,
    /// In the checker's refusal (`recant_smt::llvm_two64::read`).
    pub checker: &'static str,
}

/// Every near miss of `round_sat_q15` in `ir` (the crate `workloads`).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let add = "%_4 = add i64 %acc, 16384";
    let ashr = "%_3 = ashr i64 %_4, 15";
    let trunc = "%_0 = trunc nsw i64 %_0.sroa.0.0.i to i16";
    let one = |what, old, new, lifter, checker| NearMiss {
        what,
        ir: edited(ir, AT, old, new),
        lifter,
        checker,
    };
    let phi = "%s = ashr i64 %_4, 15\n  br label %pj\npj:\n  %_3 = phi i64 [ %s, %start ]";
    let ret = edited(
        &edited(
            ir,
            AT,
            "define noundef i16 @",
            "define noundef range(i64 0, 100) i64 @",
        ),
        AT,
        "ret i16 %_0",
        "ret i64 %_0.sroa.0.0.i",
    );
    let array = {
        let def = ir
            .lines()
            .find(|l| l.starts_with("define ") && l.contains(AT))
            .expect("round_sat_q15 define");
        let grp = def
            .rsplit(')')
            .next()
            .and_then(|t| t.split_whitespace().find(|w| w.starts_with('#')))
            .expect("round_sat_q15 attr group");
        let attr_head = format!("attributes {grp} = ");
        let with_mem: String = ir
            .lines()
            .map(|l| {
                if l.starts_with(&attr_head) {
                    l.replacen("memory(none)", "memory(argmem: read)", 1)
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        edited(
            &edited(
                &with_mem,
                AT,
                "(i64 noundef %acc)",
                "(i64 noundef %acc, ptr noalias noundef readonly align 4 captures(none) dereferenceable(8) %t, i32 noundef %i)",
            ),
            AT,
            trunc,
            &format!(
                "%im = and i32 %i, 1\n  %iz = zext nneg i32 %im to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %iz\n  %k = load i32, ptr %p, align 4\n  {trunc}"
            ),
        )
    };
    vec![
        // `sub` is in the form since #536 (RV32IM's split of `srem`)
        one(
            "xor",
            add,
            "%_4 = xor i64 %acc, 16384",
            "type `i64`",
            "64-bit instruction `%_4` outside the two-word form",
        ),
        // `poison` is no value token of `add` (#509): the gate refuses it
        one(
            "a poison operand",
            add,
            "%_4 = add i64 %acc, poison",
            "a line of no allowed shape: `%_4 = add i64 %acc, poison`",
            "a line of no allowed shape: `%_4 = add i64 %acc, poison`",
        ),
        // `%""` is no name of the alphabet: the gate refuses it (#509)
        one(
            "an unnamed add",
            add,
            "%\"\" = add i64 %acc, 16384",
            "a `%` with no name",
            "a `%` with no name",
        ),
        one(
            "ashr by 32",
            ashr,
            "%_3 = ashr i64 %_4, 32",
            "64-bit `ashr` `%_3` outside the two-word form",
            "64-bit instruction `%_3` outside the two-word form",
        ),
        one(
            "lshr by 32",
            ashr,
            "%_3 = lshr i64 %_4, 32",
            "64-bit `lshr` `%_3` outside the two-word form",
            "64-bit instruction `%_3` outside the two-word form",
        ),
        one(
            "xor",
            add,
            "%_4 = xor i64 %acc, 16384",
            "type `i64`",
            "64-bit instruction `%_4` outside the two-word form",
        ),
        one(
            "umax",
            "@llvm.smax.i64(",
            "@llvm.umax.i64(",
            "type `i64`",
            "64-bit instruction `%0` outside the two-word form",
        ),
        // a 64-bit value read by a 16-bit `xor` is IR that LLVM rejects:
        // since #566 the gates' name tables refuse it first
        one(
            "a 64-bit value read by a 16-bit xor",
            trunc,
            "%_0 = xor i16 %_0.sroa.0.0.i, -1",
            "a local name used at another type than its definition's: `%_0.sroa.0.0.i` is `i64`, used as `i16`",
            "a local name used at another type than its definition's: `%_0.sroa.0.0.i` is `i64`, used as `i16`",
        ),
        one(
            "a parameter without noundef",
            "(i64 noundef %acc)",
            "(i64 %acc)",
            "64-bit parameter `i64 %acc` other than `i64 noundef %name`",
            "64-bit parameter `%acc` other than `i64 noundef %acc`",
        ),
        one(
            "a parameter with a range",
            "(i64 noundef %acc)",
            "(i64 noundef range(i64 0, 100) %acc)",
            "64-bit parameter `i64 noundef range(i64 0, 100) %acc` other than",
            "64-bit parameter `%acc` other than `i64 noundef %acc`",
        ),
        one(
            "a group's name taken",
            trunc,
            "%_4.lo = trunc nsw i64 %_0.sroa.0.0.i to i16\n  %_0 = trunc nsw i64 %_0.sroa.0.0.i to i16",
            "the two-word name `%_4.lo` is taken",
            "the two-word name `%_4.lo` is taken",
        ),
        NearMiss {
            what: "a 64-bit phi",
            ir: edited(ir, AT, ashr, phi),
            lifter: "type `i64`",
            checker: "64-bit phi `%_3`",
        },
        NearMiss {
            what: "a 64-bit return word with range",
            ir: ret,
            // `define` refuses `range(i64 ...)` on an `i64` return (#1603): the gate refuses it
            lifter: "a line of no allowed shape: `define noundef range(i64 0, 100) i64 @",
            checker: "a line of no allowed shape: `define noundef range(i64 0, 100) i64 @",
        },
        NearMiss {
            what: "a run-time indexed array",
            ir: array,
            lifter: "a two-word `i64` value in a function with run-time indexed arrays",
            checker: "a two-word `i64` value in a function with run-time indexed arrays",
        },
    ]
}

/// Every near miss of the kernels fixture's
/// `quant::saturating_rounding_doubling_high_mul` in `ir` (the fixture's
/// IR): the product, the compare, the `select`, the `sdiv` and the `sext`
/// with one line changed.
pub fn mul_near_misses(ir: &str) -> Vec<NearMiss> {
    let at = "saturating_rounding_doubling_high_mul";
    let one = |what, old, new, lifter, checker| NearMiss {
        what,
        ir: edited(ir, at, old, new),
        lifter,
        checker,
    };
    let sdiv = "%_8 = sdiv i64 %_9, 2147483648";
    let sext = "%_0.i1 = sext i32 %a to i64";
    vec![
        one(
            "sdiv by -3",
            sdiv,
            "%_8 = sdiv i64 %_9, -3",
            "64-bit `sdiv` `%_8` outside the two-word form",
            "64-bit instruction `%_8` outside the two-word form",
        ),
        one(
            "sdiv by 2^32",
            sdiv,
            "%_8 = sdiv i64 %_9, 4294967296",
            "64-bit `sdiv` `%_8` outside the two-word form",
            "64-bit instruction `%_8` outside the two-word form",
        ),
        one(
            "srem",
            sdiv,
            "%_8 = srem i64 %_9, 2147483648",
            "64-bit `srem` `%_8` outside the two-word form",
            "64-bit instruction `%_8` outside the two-word form",
        ),
        one(
            "icmp sge",
            "%_7 = icmp sgt i64 %ab, -1",
            "%_7 = icmp sge i64 %ab, -1",
            "64-bit `icmp` `%_7` outside the two-word form",
            "64-bit instruction `%_7` outside the two-word form",
        ),
        one(
            "zext from i1",
            sext,
            "%a1 = trunc i32 %a to i1\n  %_0.i1 = zext i1 %a1 to i64",
            "64-bit `zext` `%_0.i1` outside the two-word form",
            "64-bit instruction `%_0.i1` outside the two-word form",
        ),
        one(
            "sext from i1",
            sext,
            "%a1 = trunc i32 %a to i1\n  %_0.i1 = sext i1 %a1 to i64",
            "64-bit `sext` `%_0.i1` outside the two-word form",
            "64-bit instruction `%_0.i1` outside the two-word form",
        ),
        // `poison` is no value token of `select` (#509): the gate refuses it
        one(
            "a poison arm",
            "%. = select i1 %_7, i64 1073741824, i64 -1073741823",
            "%. = select i1 %_7, i64 poison, i64 -1073741823",
            "a line of no allowed shape: `%. = select i1 %_7, i64 poison, i64 -1073741823`",
            "a line of no allowed shape: `%. = select i1 %_7, i64 poison, i64 -1073741823`",
        ),
        one(
            "shl by 32",
            sdiv,
            "%_8 = shl i64 %_9, 32",
            "64-bit `shl` `%_8` outside the two-word form",
            "64-bit instruction `%_8` outside the two-word form",
        ),
        one(
            "a poison factor",
            "%ab = mul nsw i64 %_0.i, %_0.i1",
            "%ab = mul nsw i64 %_0.i, poison",
            // `poison` is no value token of `mul` (#509): the gate refuses it
            "a line of no allowed shape: `%ab = mul nsw i64 %_0.i, poison`",
            "a line of no allowed shape: `%ab = mul nsw i64 %_0.i, poison`",
        ),
    ]
}
