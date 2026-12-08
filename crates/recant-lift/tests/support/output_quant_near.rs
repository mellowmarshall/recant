//! Comprehensive real-IR near misses for `OutputQuant::channel` and
//! `OutputQuant::apply` (#1488), refused by BOTH `recant-lift` and
//! `recant-smt` with exact diagnostic parity.

use crate::key_gen_ir;
use crate::output_quant_ir::{
    apply_sym, channel_sym, def_name, edit_line, inspect, multiplier_sym, ptr_src, strip_tail,
    unique,
};

/// A real-IR near miss refused by both lifter and independent checker.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub sym: String,
    pub ir: String,
    pub spec: Option<String>,
    pub cap: u32,
    pub lifter: &'static str,
    pub checker: &'static str,
}

fn same(
    what: &'static str,
    sym: &str,
    ir: String,
    spec: Option<String>,
    cap: u32,
    why: &'static str,
) -> NearMiss {
    NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        spec,
        cap,
        lifter: why,
        checker: why,
    }
}

fn br_parts(l: &str) -> (String, String, String) {
    let ps: Vec<&str> = strip_tail(l)
        .strip_prefix("br ")
        .expect("br")
        .split(", ")
        .collect();
    (ps[0].to_string(), ps[1].to_string(), ps[2].to_string())
}

fn apply_near_misses(ir: &str) -> Vec<NearMiss> {
    let asym = apply_sym(ir);
    let msym = multiplier_sym(ir);
    let air = key_gen_ir::slice(ir, &[asym.as_str(), msym.as_str()]);
    let abody = key_gen_ir::body(&air, &asym);
    let ainfo = inspect(&air, &asym);
    let aspec = Some(ainfo.spec());
    let a_eq1 = unique(abody, "apply eq1", |l| {
        l.contains(&format!(" = icmp eq i32 %{}, 1", ainfo.len_ssa))
    });
    let a_phi_l = unique(abody, "apply phi", |l| l.contains(" = phi ptr "));
    let a_phi = def_name(strip_tail(a_phi_l)).expect("apply phi");
    let a_f0 = unique(abody, "apply +0 load", |l| {
        l.contains(&format!(" = load i32, ptr %{a_phi},"))
    });
    let a_one = abody.lines().find(|l| l.contains(" = load ptr,")).unwrap();
    let a_al = a_one
        .split_once("!align ")
        .unwrap()
        .1
        .split([',', ' '])
        .next()
        .unwrap();
    let a_edit = |line: &str, f: &dyn Fn(&str) -> String| {
        let ed = key_gen_ir::edit_whole(&air, &asym, line, f);
        key_gen_ir::slice(&ed, &[asym.as_str(), msym.as_str()])
    };
    let bad_align = format!(
        "{}!99995 = !{{i64 3}}\n",
        a_edit(a_one, &|l| l.replacen(
            &format!("!align {a_al}"),
            "!align !99995",
            1
        ))
    );
    let inv_eq1 = a_edit(a_eq1, &|l| l.replacen("icmp eq i32", "icmp ne i32", 1));
    let store_ir = a_edit(a_f0, &|l| {
        format!("  store i32 0, ptr %{a_phi}, align 4\n{l}")
    });
    [
        (
            "apply: invalid !align non-pow2 (3)",
            bad_align,
            16,
            "invalid `!align` metadata",
        ),
        (
            "apply: inverted len == 1 pred (ne)",
            inv_eq1,
            16,
            "not guarded by unsigned bounds check",
        ),
        (
            "apply: cap * 8 overflow (1 << 29)",
            air,
            1u32 << 29,
            "reaches 2^32",
        ),
        (
            "apply: store i32 into field slice",
            store_ir,
            16,
            "a `store` in a function with a read-only field slice",
        ),
    ]
    .into_iter()
    .map(|(w, i, c, why)| same(w, &asym, i, aspec.clone(), c, why))
    .collect()
}

/// 44 real-IR near misses covering every new soundness rule on
/// `OutputQuant::channel` (40 cases) and `OutputQuant::apply` (4 cases).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let csym = channel_sym(ir);
    let sl = key_gen_ir::slice(ir, &[csym.as_str()]);
    let body = key_gen_ir::body(&sl, &csym);
    let info = inspect(&sl, &csym);
    let spec = info.spec();
    let (s, j, len_ssa) = (&info.self_param, &info.j_param, &info.len_ssa);

    let def_l = unique(body, "define", |l| l.starts_with("define "));
    let len_l = unique(body, "len load", |l| {
        l.contains(&format!("%{len_ssa} = load i32,"))
    });
    let len_gep = ptr_src(strip_tail(len_l)).expect("len gep");
    let eq1_l = unique(body, "len == 1", |l| {
        l.contains(&format!(" = icmp eq i32 %{len_ssa}, 1"))
    });
    let eq1 = def_name(strip_tail(eq1_l)).expect("eq1");
    let br1_l = unique(body, "br eq1", |l| {
        l.trim_start().starts_with(&format!("br i1 %{eq1},"))
    });
    let ult_l = unique(body, "j < len", |l| {
        l.contains(&format!(" = icmp ult i32 %{j}, %{len_ssa}"))
    });
    let ult = def_name(strip_tail(ult_l)).expect("ult");
    let br2_l = unique(body, "br ult", |l| {
        l.trim_start().starts_with(&format!("br i1 %{ult},"))
    });
    let phi_l = unique(body, "phi ptr", |l| l.contains(" = phi ptr "));
    let phi = def_name(strip_tail(phi_l)).expect("phi");
    let f0_l = unique(body, "+0 load", |l| {
        l.contains(&format!(" = load i32, ptr %{phi},"))
    });
    let f0 = def_name(strip_tail(f0_l)).expect("f0");
    let f4_gep = unique(body, "+4 gep", |l| {
        l.contains(&format!("i8, ptr %{phi}, i32 4"))
    });
    let f4 = def_name(strip_tail(f4_gep)).expect("f4 gep");
    let f4_l = unique(body, "+4 load", |l| {
        l.contains(&format!(" = load i32, ptr %{f4},"))
    });
    let f4_val = def_name(strip_tail(f4_l)).expect("f4 val");
    let elem_l = unique(body, "[8 x i8] gep", |l| {
        l.contains("[8 x i8], ptr %") && l.contains(&format!(", i32 %{j}"))
    });
    let elem = def_name(strip_tail(elem_l)).expect("elem gep");
    let many = ptr_src(strip_tail(elem_l)).expect("many ptr");
    let many_l = unique(body, "many load ptr", |l| {
        l.contains(&format!("%{many} = load ptr,"))
    });
    let one_l = unique(body, "one load ptr", |l| {
        l.contains(" = load ptr,") && !l.contains(&format!("%{many} = "))
    });
    let one = def_name(strip_tail(one_l)).expect("one ptr");
    let nn = one_l
        .split_once("!nonnull ")
        .unwrap()
        .1
        .split([',', ' '])
        .next()
        .unwrap();
    let al = one_l
        .split_once("!align ")
        .unwrap()
        .1
        .split([',', ' '])
        .next()
        .unwrap();

    let (b1c, b1t, b1f) = br_parts(br1_l);
    let (b2c, b2t, b2f) = br_parts(br2_l);
    let bb2 = b1t.strip_prefix("label %").expect("bb2");
    let bb1 = b1f.strip_prefix("label %").expect("bb1");
    let bb3 = b2t.strip_prefix("label %").expect("bb3");
    let pan = b2f.strip_prefix("label %").expect("panic");
    let bb2_hdr = unique(body, "bb2 hdr", |l| l.starts_with(&format!("{bb2}:")));
    let bb1_hdr = unique(body, "bb1 hdr", |l| l.starts_with(&format!("{bb1}:")));
    let pan_hdr = unique(body, "pan hdr", |l| l.starts_with(&format!("{pan}:")));

    let ed = |line: &str, a: &str, b: &str| edit_line(&sl, &csym, line, (a, b));
    let ins =
        |line: &str, extra: String| key_gen_ir::edit(&sl, &csym, line, |l| format!("{l}\n{extra}"));
    let pre =
        |line: &str, extra: String| key_gen_ir::edit(&sl, &csym, line, |l| format!("{extra}\n{l}"));
    let rep = |line: &str, new: String| key_gen_ir::edit(&sl, &csym, line, |_| new);
    let add_md =
        |line: &str, from: &str, to: &str, md: &str| format!("{}{md}\n", ed(line, from, to));

    const GUARD: &str = "not guarded by unsigned bounds check";
    const STORE: &str = "a `store` in a function with a read-only field slice";
    const PTR_USE: &str = "disallowed use of field-slice pointer";
    const BAD_PHI: &str = "invalid `phi ptr`";
    const NO_DOM: &str = "does not dominate predecessor";
    const BAD_AL: &str = "invalid `!align` metadata";
    const ALIGN4: &str = "misaligned or over-aligned load";

    let unguarded = {
        let m = rep(
            br1_l,
            format!(
                "  %up = load ptr, ptr %{s}, align 4\n  %u0 = load i32, ptr %up, align 4\n  %uf = getelementptr inbounds nuw i8, ptr %up, i32 4\n  %u4 = load i32, ptr %uf, align 4\n  %ur0 = insertvalue {{ i32, i32 }} poison, i32 %u0, 0\n  %ur1 = insertvalue {{ i32, i32 }} %ur0, i32 %u4, 1\n  ret {{ i32, i32 }} %ur1"
            ),
        );
        let cut = m.find(bb2_hdr).unwrap().min(m.find(bb1_hdr).unwrap());
        let close = m[cut..].find("\n}\n").unwrap() + cut;
        format!("{}\n}}\n{}", m[..cut].trim_end(), &m[close + 3..])
    };
    let bypass_bb2 = {
        let m = rep(br2_l, format!("  br {b2c}, {b2t}, label %{bb2}"));
        let at = m.find(pan_hdr).expect("pan");
        let close = m[at..].find("\n}\n").expect("end") + at;
        format!("{}\n}}\n{}", m[..at].trim_end(), &m[close + 3..])
    };
    let phi_f4 = {
        let s1 = ins(
            one_l,
            format!("  %one_f4 = getelementptr inbounds nuw i8, ptr %{one}, i32 4"),
        );
        edit_line(
            &s1,
            &csym,
            phi_l,
            (
                &format!("[ %{one}, %{bb2} ]"),
                &format!("[ %one_f4, %{bb2} ]"),
            ),
        )
    };

    let al_from = format!("!align {al}");
    let one_arm = format!("[ %{one}, %{bb2} ]");
    let elem_arm = format!("[ %{elem}, %{bb3} ]");
    let mut out = Vec::with_capacity(44);
    let mut push = |what: &'static str, ir_s: String, cap: u32, why: &'static str| {
        out.push(same(what, &csym, ir_s, Some(spec.clone()), cap, why));
    };

    for (w, id, md) in [
        (
            "invalid !align non-pow2 (3)",
            "!align !99991",
            "!99991 = !{i64 3}",
        ),
        (
            "invalid !align zero (0)",
            "!align !99992",
            "!99992 = !{i64 0}",
        ),
        (
            "invalid !align wrong type (i32 4)",
            "!align !99993",
            "!99993 = !{i32 4}",
        ),
    ] {
        push(w, add_md(one_l, &al_from, id, md), 16, BAD_AL);
    }
    push(
        "invalid !align on load i32",
        ed(len_l, ", !noundef ", &format!(", !align {al}, !noundef ")),
        16,
        BAD_AL,
    );
    push(
        "invalid !align out of order after !noundef",
        ed(
            one_l,
            &format!(", !align {al}, !noundef {nn}"),
            &format!(", !noundef {nn}, !align {al}"),
        ),
        16,
        "metadata",
    );
    push(
        "invalid !nonnull on load i32",
        ed(len_l, ", !noundef ", &format!(", !nonnull {nn}, !noundef ")),
        16,
        "invalid `!nonnull` metadata",
    );
    push(
        "invalid !prof on load ptr",
        add_md(
            one_l,
            "align 4,",
            "align 4, !prof !99994,",
            "!99994 = !{!\"branch_weights\", i32 1, i32 2000}",
        ),
        16,
        "invalid `!prof` metadata",
    );

    for (w, ir_s) in [
        (
            "swapped len == 1 branch targets",
            rep(br1_l, format!("  br {b1c}, {b1f}, {b1t}")),
        ),
        (
            "inverted len == 1 pred (ne)",
            ed(eq1_l, "icmp eq i32", "icmp ne i32"),
        ),
        ("bad len == 0 pred", ed(eq1_l, ", 1", ", 0")),
        ("bypass edge from bb1 to bb2", bypass_bb2),
        (
            "wrong j < len pred (ule)",
            ed(ult_l, "icmp ult i32", "icmp ule i32"),
        ),
        (
            "wrong j < len pred (slt)",
            ed(ult_l, "icmp ult i32", "icmp slt i32"),
        ),
        (
            "swapped j < len panic/ok branch",
            rep(br2_l, format!("  br {b2c}, {b2f}, {b2t}")),
        ),
        ("unguarded entry load", unguarded),
    ] {
        push(w, ir_s, 16, GUARD);
    }

    push(
        "duplicate load ptr in same block",
        ins(one_l, format!("  %dup_p = load ptr, ptr %{s}, align 4")),
        16,
        "duplicate `load ptr`",
    );
    push(
        "duplicate load ptr on same CFG path",
        pre(br1_l, format!("  %start_p = load ptr, ptr %{s}, align 4")),
        16,
        "duplicate `load ptr`",
    );
    push(
        "misaligned +2 field gep",
        ed(f4_gep, ", i32 4", ", i32 2"),
        16,
        "misaligned or out-of-range field offset 2",
    );
    push(
        "out-of-bounds +8 field gep",
        ed(f4_gep, ", i32 4", ", i32 8"),
        16,
        "misaligned or out-of-range field offset 8",
    );
    push(
        "runtime i8 gep on wide slice",
        ins(
            phi_l,
            format!("  %dyn_i8 = getelementptr inbounds nuw i8, ptr %{phi}, i32 %{j}"),
        ),
        16,
        "run-time `i8` `getelementptr`",
    );
    push(
        "unsupported [4 x i8] gep stride",
        ed(elem_l, "[8 x i8]", "[4 x i8]"),
        16,
        "unsupported `getelementptr` (`[4 x i8]`)",
    );
    push(
        "[8 x i8] gep on non-base phi ptr",
        ins(
            phi_l,
            format!("  %bad8 = getelementptr inbounds nuw [8 x i8], ptr %{phi}, i32 %{j}"),
        ),
        16,
        "on non-base pointer",
    );
    push(
        "wrong-width load i16 on wide slice",
        rep(
            f0_l,
            format!("  %w16 = load i16, ptr %{phi}, align 2\n  %{f0} = zext i16 %w16 to i32"),
        ),
        16,
        "unsupported load (`load i16`)",
    );
    push(
        "wrong-width load i8 on wide slice",
        rep(
            f4_l,
            format!("  %w8 = load i8, ptr %{f4}, align 1\n  %{f4_val} = zext i8 %w8 to i32"),
        ),
        16,
        "unsupported load (`load i8`)",
    );
    push(
        "misaligned load i32 (align 2)",
        ed(f0_l, "align 4", "align 2"),
        16,
        ALIGN4,
    );
    push(
        "over-aligned load i32 (align 8)",
        ed(f4_l, "align 4", "align 8"),
        16,
        ALIGN4,
    );
    push(
        "phi ptr with %self incoming",
        ed(phi_l, &one_arm, &format!("[ %{s}, %{bb2} ]")),
        16,
        BAD_PHI,
    );
    push("phi ptr with +4 field incoming", phi_f4, 16, BAD_PHI);
    push(
        "phi ptr with swapped incoming arms",
        ed(
            phi_l,
            &format!("{one_arm}, {elem_arm}"),
            &format!("[ %{elem}, %{bb2} ], [ %{one}, %{bb3} ]"),
        ),
        16,
        NO_DOM,
    );
    push(
        "phi ptr with non-dominating base",
        ed(phi_l, &elem_arm, &format!("[ %{one}, %{bb3} ]")),
        16,
        NO_DOM,
    );
    push(
        "cap * 8 overflow (1 << 29)",
        sl.clone(),
        1u32 << 29,
        "reaches 2^32",
    );
    push("cap == 0", sl.clone(), 0, "field-slice capacity 0");
    push(
        "store i32 into wide field slice",
        pre(f0_l, format!("  store i32 0, ptr %{phi}, align 4")),
        16,
        STORE,
    );
    push(
        "store i32 into %self struct",
        pre(f0_l, format!("  store i32 0, ptr %{len_gep}, align 4")),
        16,
        STORE,
    );
    push(
        "non-readonly %self",
        ed(def_l, "readonly ", ""),
        16,
        "is not `readonly`",
    );
    push(
        "escaped phi ptr via icmp ptr",
        ins(phi_l, format!("  %pc = icmp eq ptr %{phi}, %{phi}")),
        16,
        PTR_USE,
    );
    push(
        "escaped phi ptr via ptrtoint",
        ins(phi_l, format!("  %pi = ptrtoint ptr %{phi} to i32")),
        16,
        "no allowed shape",
    );
    push(
        "escaped phi ptr passed to call",
        ins(
            phi_l,
            format!("  call void @llvm.lifetime.end.p0(ptr nonnull %{phi})"),
        ),
        16,
        PTR_USE,
    );
    push(
        "int load overlaps ptr slot P",
        ins(many_l, format!("  %ov = load i32, ptr %{s}, align 4")),
        16,
        "overlaps field-slice pointer slot",
    );

    drop(push);
    let null_ir = ed(phi_l, &one_arm, &format!("[ null, %{bb2} ]"));
    out.push(NearMiss {
        what: "phi ptr with null incoming",
        sym: csym,
        ir: null_ir,
        spec: Some(spec),
        cap: 16,
        lifter: "load ptr",
        checker: "a type `ptr`",
    });
    out.extend(apply_near_misses(ir));
    out
}
