//! Near misses and agreements for #583 (`B4` + `B5`): `@llvm.*` intrinsic and
//! `@rust_eh_personality` declarations, `attributes #N` groups, `define`
//! `writable` vs `memory(...)` compatibility, and narrow panic-callee /
//! panic-call-site attribute groups across x86-64 and RV32IM.
#![allow(dead_code)]

use super::edit::edited;
use super::grammar_ir::{AT, NearMiss, POT, QR, panic_callee};

pub const MINMAX: &str = "7kernels10ops_minmax(";
pub const ROUNDS_A: &str = "7kernels11qr_rounds_a(";
const KERNELS32: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");

fn edit_line(ir: &str, pred: impl Fn(&str) -> bool, f: impl FnOnce(&str) -> String) -> String {
    let mut f = Some(f);
    let mut out: Vec<String> = Vec::new();
    for l in ir.lines() {
        if pred(l)
            && let Some(apply) = f.take()
        {
            let rep = apply(l);
            if !rep.is_empty() {
                out.push(rep);
            }
        } else {
            out.push(l.to_string());
        }
    }
    assert!(f.is_none(), "target line not found");
    out.join("\n") + "\n"
}

fn tail_group(line: &str) -> String {
    line.rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .find(|w| w.starts_with('#'))
        .unwrap()
        .into()
}

fn decl_group(ir: &str, sym: &str) -> String {
    let pat = format!("@{sym}(");
    tail_group(
        ir.lines()
            .find(|l| l.starts_with("declare ") && l.contains(&pat))
            .unwrap(),
    )
}

fn define_group(ir: &str, mark: &str) -> String {
    tail_group(
        ir.lines()
            .find(|l| l.starts_with("define ") && l.contains(mark))
            .unwrap(),
    )
}

fn panic_call_group(ir: &str, mark: &str) -> String {
    let s = ir.find(mark).unwrap();
    let body = &ir[s..s + ir[s..].find("\n}").unwrap()];
    tail_group(
        body.lines()
            .find(|l| l.contains("core9panicking9panic_fmt("))
            .unwrap(),
    )
}

fn edit_group(ir: &str, grp: &str, f: impl FnOnce(&str) -> String) -> String {
    let head = format!("attributes {grp} = ");
    edit_line(ir, |l| l.starts_with(&head), f)
}

fn with_extra_intrinsics(ir: &str, decl_scmp: &str, decl_abs: &str, decl_scope: &str) -> String {
    let scope_meta = ir
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("tail call void @llvm.experimental.noalias.scope.decl(metadata ")
                .and_then(|r| r.strip_suffix(')'))
        })
        .expect("scope metadata");
    let base = edit_line(
        ir,
        |l| l.starts_with("declare i32 @llvm.abs.i32("),
        |l| {
            let g = l.rsplit(' ').next().expect("#g");
            format!("{decl_scmp} {g}\n{decl_abs} {g}")
        },
    );
    let base = edit_line(
        &base,
        |l| l.starts_with("declare void @llvm.experimental.noalias.scope.decl("),
        |l| {
            let g = l.rsplit(' ').next().expect("#g");
            format!("{decl_scope} {g}")
        },
    );
    edited(
        &base,
        QR,
        "%_0.i15 = add i32 %b, %a",
        &format!(
            "tail call void @llvm.experimental.noalias.scope.decl(metadata {scope_meta})\n  %_sc = tail call noundef range(i32 -1, 2) i32 @llvm.scmp.i32.i32(i32 %a, i32 %a)\n  %_ab = tail call i32 @llvm.abs.i32(i32 %_sc, i1 false)\n  %_0.i15 = add i32 %b, %a"
        ),
    )
}

/// Host (x86-64) near misses for #583 (`B4` + `B5`) refused by both readers.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let miss = |what, at, ir, want| NearMiss { what, at, ir, want };
    let qr_grp = define_group(ir, QR);
    let fshl_grp = decl_group(ir, "llvm.fshl.i32");
    let pers_grp = decl_group(ir, "rust_eh_personality");
    let pcallee_grp = decl_group(ir, &panic_callee(ir));
    let panic_grp = panic_call_group(ir, POT);
    let none_grp = ir
        .lines()
        .find_map(|l| {
            let (g, body) = l.strip_prefix("attributes ")?.split_once(" = ")?;
            body.contains("memory(none)").then(|| g.to_string())
        })
        .expect("memory(none) group");
    let valid_abs = "declare i32 @llvm.abs.i32(i32, i1 immarg)";
    let valid_scope = "declare void @llvm.experimental.noalias.scope.decl(metadata)";
    let valid_scmp = "declare range(i32 -1, 2) i32 @llvm.scmp.i32.i32(i32, i32)";

    let mut out = Vec::new();
    for spec in [
        "declare: @llvm.fshl.i32 missing parameter (#583)|QR|declare i32 @llvm.fshl.i32(|(i32, i32, i32)|(i32, i32)|@llvm.fshl.i32",
        "declare: @llvm.fshl.i32 extra parameter (#583)|QR|declare i32 @llvm.fshl.i32(|(i32, i32, i32)|(i32, i32, i32, i32)|@llvm.fshl.i32",
        "declare: @llvm.fshl.i32 mismatched parameter width (#583)|QR|declare i32 @llvm.fshl.i32(|(i32, i32, i32)|(i32, i64, i32)|@llvm.fshl.i32",
        "declare: @llvm.fshl.i32 non-canonical quoted name with string attr before @ (#583)|QR|declare i32 @llvm.fshl.i32(|declare i32 @llvm.fshl.i32(|declare \"k\"=\"@v\" i32 @\"llvm.fshl.i32\"(|@llvm.fshl.i32",
        "declare: @llvm.fshl.i32 hex-escaped quoted name (#583)|QR|declare i32 @llvm.fshl.i32(|@llvm.fshl.i32(|@\"\\6Clvm.fshl.i32\"(|@llvm.fshl.i32",
        "declare: @llvm.memcpy.p0.p0.i64 void->i32 (#583)|AT|declare void @llvm.memcpy.p0.p0.i64(|declare void |declare i32 |@llvm.memcpy.p0.p0.i64",
        "declare: @llvm.memcpy.p0.p0.i64 missing immarg (#583)|AT|declare void @llvm.memcpy.p0.p0.i64(|, i1 immarg)|, i1)|@llvm.memcpy.p0.p0.i64",
        "declare: @llvm.lifetime.start.p0 extra parameter (#583)|AT|declare void @llvm.lifetime.start.p0(|(ptr captures(none))|(ptr captures(none), i64)|@llvm.lifetime.start.p0",
        "declare: @llvm.lifetime.start.p0 captures(address) instead of none (#583)|AT|declare void @llvm.lifetime.start.p0(|captures(none)|captures(address)|@llvm.lifetime.start.p0",
        "declare: @llvm.assume wrong parameter type (#583)|ROUNDS_A|declare void @llvm.assume(|(i1 noundef)|(i32 noundef)|@llvm.assume",
        "declare: @llvm.smin.i8 mismatched parameter type (#583)|MINMAX|declare i8 @llvm.smin.i8(|(i8, i8)|(i8, i16)|@llvm.smin.i8",
    ] {
        let p: Vec<&str> = spec.split('|').collect();
        let at = match p[1] {
            "QR" => QR,
            "AT" => AT,
            "ROUNDS_A" => ROUNDS_A,
            _ => MINMAX,
        };
        let want = match p[5] {
            "@llvm.fshl.i32" => "the declaration of `@llvm.fshl.i32`",
            "@llvm.memcpy.p0.p0.i64" => "the declaration of `@llvm.memcpy.p0.p0.i64`",
            "@llvm.lifetime.start.p0" => "the declaration of `@llvm.lifetime.start.p0`",
            "@llvm.assume" => "the declaration of `@llvm.assume`",
            _ => "the declaration of `@llvm.smin.i8`",
        };
        out.push(miss(
            p[0],
            at,
            edit_line(ir, |l| l.starts_with(p[2]), |l| l.replacen(p[3], p[4], 1)),
            want,
        ));
    }
    for (what, scmp, abs, scope) in [
        (
            "declare: @llvm.scmp.i32.i32 wrong range bounds (#583)",
            "declare range(i32 0, 2) i32 @llvm.scmp.i32.i32(i32, i32)",
            valid_abs,
            valid_scope,
        ),
        (
            "declare: @llvm.scmp.i32.i32 mismatched parameter width (#583)",
            "declare range(i32 -1, 2) i32 @llvm.scmp.i32.i32(i32, i64)",
            valid_abs,
            valid_scope,
        ),
        (
            "declare: @llvm.scmp.i32.i32 mismatched return width (#583)",
            "declare range(i32 -1, 2) i64 @llvm.scmp.i32.i32(i32, i32)",
            valid_abs,
            valid_scope,
        ),
        (
            "declare: @llvm.abs.i32 missing immarg parameter (#583)",
            valid_scmp,
            "declare i32 @llvm.abs.i32(i32)",
            valid_scope,
        ),
        (
            "declare: @llvm.experimental.noalias.scope.decl ptr instead of metadata (#583)",
            valid_scmp,
            valid_abs,
            "declare void @llvm.experimental.noalias.scope.decl(ptr)",
        ),
    ] {
        let want = if what.contains("scmp") {
            "the declaration of `@llvm.scmp.i32.i32`"
        } else if what.contains("abs") {
            "the declaration of `@llvm.abs.i32`"
        } else {
            "the declaration of `@llvm.experimental.noalias.scope.decl`"
        };
        out.push(miss(
            what,
            QR,
            with_extra_intrinsics(ir, scmp, abs, scope),
            want,
        ));
    }
    let ed_pers = |rep: String| {
        edit_line(
            ir,
            |l| l.starts_with("declare ") && l.contains("@rust_eh_personality("),
            |_| rep,
        )
    };
    out.extend([
        miss(
            "declare: missing @rust_eh_personality declaration (#583)",
            QR,
            ed_pers(String::new()),
            "the personality `@rust_eh_personality` has no declaration in the module",
        ),
        miss(
            "declare: @rust_eh_personality parameter after varargs (#583)",
            QR,
            ed_pers(format!(
                "declare i32 @rust_eh_personality(..., i32 noundef) unnamed_addr {pers_grp}"
            )),
            "the declaration of `@rust_eh_personality`",
        ),
        miss(
            "declare: @rust_eh_personality 4-parameter narrowing (#583)",
            QR,
            ed_pers(format!(
                "declare noundef range(i32 0, 10) i32 @rust_eh_personality(i32 noundef, i32 noundef, i64 noundef, ptr noundef) unnamed_addr {pers_grp}"
            )),
            "the declaration of `@rust_eh_personality`",
        ),
        miss(
            "attributes: empty attribute group on intrinsic (#583)",
            QR,
            edit_group(ir, &fshl_grp, |_| format!("attributes {fshl_grp} = {{ }}")),
            "the attribute group `#",
        ),
        miss(
            "panic: empty attribute group on panic callee (#583)",
            POT,
            edit_group(ir, &pcallee_grp, |_| format!("attributes {pcallee_grp} = {{ }}")),
            "the attribute group `#",
        ),
        miss(
            "attributes: out-of-order words in personality attribute group (#583)",
            QR,
            edit_group(ir, &pers_grp, |_| format!("attributes {pers_grp} = {{ nounwind cold }}")),
            "the attribute group `#",
        ),
        miss(
            "define: writable parameter with memory(none) group (#583)",
            QR,
            edit_line(
                ir,
                |l| l.starts_with("define ") && l.contains(QR),
                |l| l.replacen(&format!(" {qr_grp} "), &format!(" {none_grp} "), 1),
            ),
            "`memory` without `argmem: write` on a `writable` parameter",
        ),
        miss(
            "panic: nounwind willreturn on panic callee attribute group (#583)",
            POT,
            edit_group(ir, &pcallee_grp, |l| {
                l.replacen(" nonlazybind ", " nounwind nonlazybind ", 1)
                    .replacen(" uwtable ", " willreturn uwtable ", 1)
            }),
            "the attribute group `#",
        ),
    ]);
    for (what, grp, from, to) in [
        (
            "define: writable parameter with default memory(read) (#583)",
            &qr_grp,
            "memory(argmem: write)",
            "memory(read)",
        ),
        (
            "define: writable parameter with memory(write, argmem: read) override (#583)",
            &qr_grp,
            "memory(argmem: write)",
            "memory(write, argmem: read)",
        ),
    ] {
        out.push(miss(
            what,
            QR,
            edit_group(ir, grp, |l| l.replacen(from, to, 1)),
            "`memory` without `argmem: write` on a `writable` parameter",
        ));
    }
    for (what, at, grp, from, to) in [
        (
            "attributes: align 4 on personality attribute group (#583)",
            QR,
            &pers_grp,
            " }",
            " align 4 }",
        ),
        (
            "attributes: empty memory() clause (#583)",
            QR,
            &fshl_grp,
            "memory(none)",
            "memory()",
        ),
        (
            "attributes: redundant none default in memory(none, argmem: none) (#583)",
            QR,
            &fshl_grp,
            "memory(none)",
            "memory(none, argmem: none)",
        ),
        (
            "panic: willreturn on panic callee attribute group (#583)",
            POT,
            &pcallee_grp,
            " uwtable ",
            " willreturn uwtable ",
        ),
        (
            "panic: nounwind alone on panic callee attribute group (#583)",
            POT,
            &pcallee_grp,
            " nonlazybind ",
            " nounwind nonlazybind ",
        ),
        (
            "panic: memory(none) on panic callee attribute group (#583)",
            POT,
            &pcallee_grp,
            " uwtable ",
            " memory(none) uwtable ",
        ),
        (
            "panic: speculatable on panic call-site attribute group (#583)",
            POT,
            &panic_grp,
            "{ noinline noreturn }",
            "{ noinline noreturn speculatable }",
        ),
        (
            "panic: willreturn nounwind on panic call-site attribute group (#583)",
            POT,
            &panic_grp,
            "{ noinline noreturn }",
            "{ noinline noreturn nounwind willreturn }",
        ),
        (
            "attributes: no space before = on personality attribute group (#583)",
            QR,
            &pers_grp,
            " = {",
            "={",
        ),
    ] {
        out.push(miss(
            what,
            at,
            edit_group(ir, grp, |l| l.replacen(from, to, 1)),
            "the attribute group `#",
        ));
    }
    out
}

/// RV32IM near misses for #583 (`KERNELS32`), refused by both readers.
pub fn near_misses32() -> (&'static str, Vec<NearMiss>) {
    let ir = KERNELS32;
    let qr = define_group(ir, QR);
    let pc = panic_callee(ir);
    let pcg = decl_group(ir, &pc);
    let psg = panic_call_group(ir, POT);
    let pers = edit_line(
        &edit_line(
            ir,
            |l| l.starts_with("define ") && l.contains(QR),
            |l| {
                l.replacen(
                    &format!(" {qr} "),
                    &format!(" {qr} personality ptr @rust_eh_personality "),
                    1,
                )
            },
        ),
        |l| l.starts_with("declare ") && l.contains(&pc),
        |l| format!("{l}\ndeclare dso_local i32 @rust_eh_personality(...) unnamed_addr {qr}"),
    );
    let gm = |what, at, g: &str, f, t| NearMiss {
        what,
        at,
        ir: edit_group(ir, g, |l| l.replacen(f, t, 1)),
        want: "the attribute group `#",
    };
    (
        ir,
        vec![
            gm(
                "rv32 attributes: nonlazybind in define attribute group (#583)",
                QR,
                &qr,
                " nounwind ",
                " nounwind nonlazybind ",
            ),
            gm(
                "rv32 panic: willreturn in panic callee attribute group (#583)",
                POT,
                &pcg,
                " nounwind ",
                " nounwind willreturn ",
            ),
            gm(
                "rv32 panic: willreturn in panic call-site attribute group (#583)",
                POT,
                &psg,
                " nounwind }",
                " nounwind willreturn }",
            ),
            NearMiss {
                what: "rv32 declare: @rust_eh_personality rejected on RV32IM (#583)",
                at: QR,
                ir: pers,
                want: "the declaration of `@rust_eh_personality`",
            },
        ],
    )
}

/// Valid declarations and attribute groups that `llvm-as` and both readers accept (#583).
pub fn agreements(ir: &str) -> Vec<NearMiss> {
    let ok = |what, at, ir| NearMiss {
        what,
        at,
        ir,
        want: "",
    };
    let qr_grp = define_group(ir, QR);
    let pers_grp = decl_group(ir, "rust_eh_personality");
    let prefix_collision = format!("attributes {}0 = ", define_group(ir, MINMAX));
    let varargs_pers = format!("declare i32 @rust_eh_personality(...) unnamed_addr {pers_grp}");
    let extras = with_extra_intrinsics(
        ir,
        "declare range(i32 -1, 2) i32 @llvm.scmp.i32.i32(i32, i32)",
        "declare i32 @llvm.abs.i32(i32, i1 immarg)",
        "declare void @llvm.experimental.noalias.scope.decl(metadata)",
    );
    let multi_mem = edit_group(ir, &qr_grp, |l| {
        l.replacen(
            "memory(argmem: write)",
            "memory(write, inaccessiblemem: none, target_mem: read)",
            1,
        )
    });
    let unrelated = edit_line(
        ir,
        |l| l.starts_with(&prefix_collision),
        |l| l.replacen("{ ", "{ alwaysinline ", 1),
    );
    vec![
        ok(
            "declare: varargs @rust_eh_personality(...) form (#583)",
            QR,
            edit_line(
                ir,
                |l| l.starts_with("declare ") && l.contains("@rust_eh_personality("),
                |_| varargs_pers,
            ),
        ),
        ok(
            "declare: valid @llvm.scmp.i32.i32, @llvm.abs.i32, and @llvm.experimental.noalias.scope.decl (#583)",
            QR,
            extras,
        ),
        ok(
            "define: writable parameter with default memory(write) and multi-location memory clause (#583)",
            QR,
            multi_mem,
        ),
        ok(
            "attributes: unrelated #30 with alwaysinline does not match #3 on ops_minmax (#583)",
            MINMAX,
            unrelated,
        ),
    ]
}
