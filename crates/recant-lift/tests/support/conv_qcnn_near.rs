//! Comprehensive real-IR near misses for `Conv2dParams::output_size`,
//! `qcnn::weight`, and `qcnn::bias`, refused by name in BOTH `recant-lift`
//! and `recant-smt`.

use crate::conv_qcnn_ir::{
    bias_sym, edit_line, inspect_output_size, output_size_sym, strip_tail, unique, weight_sym,
};
use crate::key_gen_ir;

/// A real-IR near miss refused by both lifter and independent checker.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub sym: String,
    pub ir: String,
    pub lifter: &'static str,
    pub checker: &'static str,
}

fn same(what: &'static str, sym: &str, ir: String, why: &'static str) -> NearMiss {
    NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        lifter: why,
        checker: why,
    }
}

fn split(
    what: &'static str,
    sym: &str,
    ir: String,
    lifter: &'static str,
    checker: &'static str,
) -> NearMiss {
    NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        lifter,
        checker,
    }
}

fn output_size_near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = output_size_sym(ir);
    let base = key_gen_ir::slice(ir, &[sym.as_str()]);
    let body = key_gen_ir::body(&base, &sym);
    let info = inspect_output_size(&base, &sym);
    let head = body.lines().next().expect("define line");

    let gep_sw = unique(body, "stride_w gep", |l| {
        l.contains(&format!(
            "ptr %{}, i32 {}",
            info.self_param, info.stride_w_off
        ))
    });
    let udiv_h = unique(body, "udiv height", |l| {
        l.contains(&format!("%{} = udiv i32 ", info.udiv_h_ssa))
    });
    let sret_gep = unique(body, "sret +4 gep", |l| {
        l.contains(&format!("ptr %{}, i32 4", info.sret_param))
    });
    let sret_st0 = unique(body, "sret +0 store", |l| {
        l.contains(&format!(", ptr %{}, align 4", info.sret_param))
    });
    let br_sw = unique(body, "stride_w branch", |l| {
        l.trim_start().starts_with("br i1 ") && l.contains(", label %bb10")
    });
    let br_first = unique(body, "first panic branch", |l| {
        l.trim_start().starts_with("br i1 ") && l.contains(", label %bb3")
    });
    let prof_id = br_first
        .split_once("!prof ")
        .expect("!prof")
        .1
        .split([',', ' '])
        .next()
        .expect("prof id");
    let br_sw_parts: Vec<&str> = strip_tail(br_sw)
        .strip_prefix("br ")
        .expect("br")
        .split(", ")
        .collect();
    let sw_panic_lbl = br_sw_parts[1]; // "label %bb7"
    let first_panic_lbl = strip_tail(br_first)
        .strip_prefix("br ")
        .expect("br")
        .split(", ")
        .nth(2)
        .expect("bb3 label");

    let panic_calls: Vec<&str> = body
        .lines()
        .filter(|l| l.contains("tail call void @"))
        .collect();
    assert_eq!(panic_calls.len(), 2, "two panic calls (bb3 and bb7)");
    let call_bb7 = panic_calls[1];
    let unreach_lines: Vec<usize> = body
        .lines()
        .enumerate()
        .filter_map(|(i, l)| l.trim_start().starts_with("unreachable").then_some(i))
        .collect();
    assert_eq!(unreach_lines.len(), 2, "two unreachable terminators");

    let missing_unreach = {
        let mut lines: Vec<String> = body.lines().map(ToOwned::to_owned).collect();
        lines[unreach_lines[1]] = "  br label %bb10".to_string();
        let new_body = lines.join("\n");
        let patched = base.replacen(body, &new_body, 1);
        key_gen_ir::slice(&patched, &[sym.as_str()])
    };

    let non_noreturn_panic = {
        let patched = format!(
            "{}\ndeclare void @non_noreturn_helper(ptr, ptr, ptr)\n",
            base.replacen(
                call_bb7,
                "  tail call void @non_noreturn_helper(ptr noundef nonnull @alloc_60128c1bad2d3d66da98c843fec6ea6c, ptr noundef nonnull inttoptr (i32 23 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_9b8c1681ef377a2614bcdde5452820de)",
                1
            )
        );
        patched
    };

    let bad_prof = format!(
        "{}!99991 = !{{!\"bogus_weights\", i32 1, i32 2}}\n",
        edit_line(
            &base,
            &sym,
            br_first,
            (&format!("!prof {prof_id}"), "!prof !99991")
        )
    );

    let prof_on_uncond_br = edit_line(
        &base,
        &sym,
        br_sw,
        (strip_tail(br_sw), &format!("br {sw_panic_lbl}")),
    );

    let unguarded_br = edit_line(&base, &sym, br_sw, (br_sw, &format!("  br {sw_panic_lbl}")));

    let store_readonly = edit_line(
        &base,
        &sym,
        sret_st0,
        (
            sret_st0,
            &format!(
                "  store i32 0, ptr %{}, align 4\n{sret_st0}",
                info.self_param
            ),
        ),
    );

    let sret_gap = {
        let s1 = key_gen_ir::edit_whole(&base, &sym, head, |l| {
            l.replacen("sret([8 x i8])", "sret([12 x i8])", 1).replacen(
                "dereferenceable(8)",
                "dereferenceable(12)",
                1,
            )
        });
        let s2 =
            key_gen_ir::edit_whole(&s1, &sym, sret_gep, |l| l.replacen(", i32 4", ", i32 8", 1));
        key_gen_ir::slice(&s2, &[sym.as_str()])
    };

    let sw_off = format!(", i32 {}", info.stride_w_off);
    let sh_off = format!(", i32 {}", info.stride_h_off);

    vec![
        same(
            "output_size: udiv exact",
            &sym,
            edit_line(&base, &sym, udiv_h, ("udiv i32", "udiv exact i32")),
            "udiv exact",
        ),
        same(
            "output_size: udiv nuw",
            &sym,
            edit_line(&base, &sym, udiv_h, ("udiv i32", "udiv nuw i32")),
            "udiv nuw",
        ),
        same(
            "output_size: udiv by poison",
            &sym,
            edit_line(
                &base,
                &sym,
                udiv_h,
                (&format!(", %{}", info.stride_h_ssa), ", poison"),
            ),
            "poison",
        ),
        split(
            "output_size: out-of-bounds readonly load at offset 24 (past dereferenceable(24))",
            &sym,
            edit_line(&base, &sym, gep_sw, (&sw_off, ", i32 24")),
            "past the array",
            "access at byte 24 of `%self` (24 bytes)",
        ),
        split(
            "output_size: shrunk dereferenceable(20) puts offset 20 load out of bounds",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("dereferenceable(24)", "dereferenceable(20)"),
            ),
            "past the array",
            "access at byte 20 of `%self` (20 bytes)",
        ),
        same(
            "output_size: missing noalias on readonly %self",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                (
                    "ptr noalias nofree noundef readonly",
                    "ptr nofree noundef readonly",
                ),
            ),
            "not `noalias`",
        ),
        same(
            "output_size: missing dereferenceable(24) on readonly %self",
            &sym,
            edit_line(&base, &sym, head, (" dereferenceable(24)", "")),
            "dereferenceable",
        ),
        same(
            "output_size: duplicate load at offset 16",
            &sym,
            edit_line(&base, &sym, gep_sw, (&sw_off, &sh_off)),
            "loaded twice",
        ),
        split(
            "output_size: misaligned readonly load at offset 18",
            &sym,
            edit_line(&base, &sym, gep_sw, (&sw_off, ", i32 18")),
            "misaligned",
            "access at byte 18 of `%self` (24 bytes)",
        ),
        split(
            "output_size: undersized sret([4 x i8])",
            &sym,
            edit_line(&base, &sym, head, ("sret([8 x i8])", "sret([4 x i8])")),
            "return slot of 4 bytes with 8 written",
            "return slot is not covered: 4 bytes, 8 written",
        ),
        split(
            "output_size: oversized sret([12 x i8])",
            &sym,
            edit_line(&base, &sym, head, ("sret([8 x i8])", "sret([12 x i8])")),
            "return slot of 12 bytes with 8 written",
            "return slot is not covered: 12 bytes, 8 written",
        ),
        split(
            "output_size: overlapping sret stores at offset 0",
            &sym,
            edit_line(&base, &sym, sret_gep, (", i32 4", ", i32 0")),
            "gap, padding or an overlap",
            "overlap at byte 0",
        ),
        split(
            "output_size: gap in sret stores (0 and 8 in 12-byte slot)",
            &sym,
            sret_gap,
            "gap, padding or an overlap",
            "gap at bytes 4..8",
        ),
        same(
            "output_size: missing unreachable in panic block bb7",
            &sym,
            missing_unreach,
            "unreachable",
        ),
        same(
            "output_size: panic block calling non-noreturn symbol",
            &sym,
            non_noreturn_panic,
            "call",
        ),
        split(
            "output_size: unguarded branch directly to panic block bb7",
            &sym,
            unguarded_br,
            "unguarded call",
            "jumps to a panic with no guard",
        ),
        same(
            "output_size: !prof attached to unconditional br",
            &sym,
            prof_on_uncond_br,
            "!prof",
        ),
        same(
            "output_size: branch whose both targets panic (bb7 and bb3)",
            &sym,
            edit_line(&base, &sym, br_sw, ("label %bb10", first_panic_lbl)),
            "both targets",
        ),
        same(
            "output_size: bad !prof tag (bogus_weights)",
            &sym,
            bad_prof,
            "!prof",
        ),
        same(
            "output_size: store into readonly %self",
            &sym,
            store_readonly,
            "readonly",
        ),
    ]
}

fn weight_near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = weight_sym(ir);
    let base = key_gen_ir::slice(ir, &[sym.as_str()]);
    let body = key_gen_ir::body(&base, &sym);
    let head = body.lines().next().expect("define line");
    let urem = unique(body, "weight urem", |l| l.contains(" = urem i32 "));
    let trunc = unique(body, "weight trunc", |l| l.contains(" = trunc nuw i32 "));

    vec![
        same(
            "weight: urem exact",
            &sym,
            edit_line(&base, &sym, urem, ("urem i32", "urem exact i32")),
            "urem exact",
        ),
        same(
            "weight: urem nuw",
            &sym,
            edit_line(&base, &sym, urem, ("urem i32", "urem nuw i32")),
            "urem nuw",
        ),
        same(
            "weight: trunc invalid flag exact",
            &sym,
            edit_line(&base, &sym, trunc, ("trunc nuw", "trunc exact")),
            "trunc exact",
        ),
        same(
            "weight: trunc flags reversed (nsw nuw)",
            &sym,
            edit_line(&base, &sym, trunc, ("trunc nuw", "trunc nsw nuw")),
            "trunc nsw nuw",
        ),
        same(
            "weight: trunc to same width i32",
            &sym,
            edit_line(&base, &sym, trunc, ("to i8", "to i32")),
            "trunc",
        ),
        same(
            "weight: negative return range lower bound below i8::MIN (-129)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i8 -125, 126)", "range(i8 -129, 126)"),
            ),
            "range",
        ),
        same(
            "weight: return range upper bound past i8::MAX (128)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i8 -125, 126)", "range(i8 -125, 128)"),
            ),
            "range",
        ),
        same(
            "weight: empty/degenerate return range (-125, -125)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i8 -125, 126)", "range(i8 -125, -125)"),
            ),
            "range",
        ),
        same(
            "weight: return range width mismatch (i16 on i8)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i8 -125, 126)", "range(i16 -125, 126)"),
            ),
            "range",
        ),
        same(
            "weight: negative zero in return range (-0)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i8 -125, 126)", "range(i8 -0, 126)"),
            ),
            "range",
        ),
    ]
}

fn bias_near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = bias_sym(ir);
    let base = key_gen_ir::slice(ir, &[sym.as_str()]);
    let body = key_gen_ir::body(&base, &sym);
    let head = body.lines().next().expect("define line");
    let urem = unique(body, "bias urem", |l| l.contains(" = urem i32 "));
    let mul = unique(body, "bias mul nuw nsw", |l| {
        l.contains(" = mul nuw nsw i32 ")
    });
    let add = unique(body, "bias add nsw", |l| l.contains(" = add nsw i32 "));

    vec![
        same(
            "bias: urem exact",
            &sym,
            edit_line(&base, &sym, urem, ("urem i32", "urem exact i32")),
            "urem exact",
        ),
        same(
            "bias: mul flags reversed (nsw nuw)",
            &sym,
            edit_line(&base, &sym, mul, ("mul nuw nsw", "mul nsw nuw")),
            "mul nsw nuw",
        ),
        same(
            "bias: add invalid flag exact",
            &sym,
            edit_line(&base, &sym, add, ("add nsw", "add exact")),
            "add exact",
        ),
        same(
            "bias: negative return range lower bound below i32::MIN (-2147483649)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i32 -2000, 2001)", "range(i32 -2147483649, 2001)"),
            ),
            "range",
        ),
        same(
            "bias: return range upper bound past i32::MAX (2147483648)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i32 -2000, 2001)", "range(i32 -2000, 2147483648)"),
            ),
            "range",
        ),
        same(
            "bias: empty/degenerate return range (-2000, -2000)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i32 -2000, 2001)", "range(i32 -2000, -2000)"),
            ),
            "range",
        ),
        same(
            "bias: return range width mismatch (i16 on i32)",
            &sym,
            edit_line(
                &base,
                &sym,
                head,
                ("range(i32 -2000, 2001)", "range(i16 -2000, 2001)"),
            ),
            "range",
        ),
    ]
}

/// All 37 dual-reader near misses across `output_size` (20), `weight` (10), `bias` (7).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let mut out = output_size_near_misses(ir);
    out.extend(weight_near_misses(ir));
    out.extend(bias_near_misses(ir));
    out
}
