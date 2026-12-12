use crate::fir_reset_ir::{FirInfo, edit_line, strip_tail};
use crate::fir_reset_near::NearMiss;

pub fn body_near_misses(
    ir: &str,
    sym: &str,
    info: &FirInfo,
    body: &str,
    shl_line: &str,
    ms_line: &str,
    base_opts: &[(String, u32)],
) -> Vec<NearMiss> {
    let mut out = Vec::new();
    let mut push = |what, edited: String, msg: &'static str| {
        out.push(NearMiss {
            what,
            ir: edited,
            opts: base_opts.to_vec(),
            lifter: msg,
            checker: msg,
        });
    };

    push(
        "wrong shift amount 1 -> 2 (4*len bytes OOB)",
        edit_line(ir, sym, |l| l == shl_line, |l| l.replacen(", 1", ", 2", 1)),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "wrong shift amount 1 -> 0 (1*len bytes)",
        edit_line(ir, sym, |l| l == shl_line, |l| l.replacen(", 1", ", 0", 1)),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "missing nuw flag on shl (shl nsw only)",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| l.replacen("shl nuw nsw ", "shl nsw ", 1),
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "missing nuw and nsw flags on shl",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| l.replacen("shl nuw nsw ", "shl ", 1),
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "wrong byte-count opcode shl -> add",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| l.replacen("shl nuw nsw ", "add nuw nsw ", 1),
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "wrong byte-count opcode shl -> lshr",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| l.replacen("shl nuw nsw ", "lshr ", 1),
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "wrong byte-count opcode shl -> mul 2",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| {
                l.replacen("shl nuw nsw ", "mul nuw nsw ", 1)
                    .replacen(", 1", ", 2", 1)
            },
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "direct element length passed to memset (missing *2)",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                l.replacen(
                    &format!("i32 %{}", info.bytes_ssa),
                    &format!("i32 %{}", info.hist_len_ssa),
                    1,
                )
            },
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "constant byte count i32 4 in runtime memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen(&format!("i32 %{}", info.bytes_ssa), "i32 4", 1),
        ),
        "intrinsic `llvm.memset`",
    );
    push(
        "constant byte count i32 0 in runtime memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen(&format!("i32 %{}", info.bytes_ssa), "i32 0", 1),
        ),
        "intrinsic `llvm.memset`",
    );
    push(
        "shl shifts wrong struct field (cap at offset 12 instead of len)",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| {
                let wrong_src = format!(
                    "  %cap.p = getelementptr inbounds nuw i8, ptr %{}, i32 {}\n  %cap.v = load i32, ptr %cap.p, align 4\n",
                    info.self_param,
                    info.hist_ptr_off - 4
                );
                let edited = l.replacen(&format!("i32 %{}", info.hist_len_ssa), "i32 %cap.v", 1);
                format!("{wrong_src}{edited}")
            },
        ),
        "unsupported `llvm.memset` byte count",
    );
    push(
        "non-zero fill byte i8 1",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen(", i8 0,", ", i8 1,", 1),
        ),
        "non-zero fill byte",
    );
    push(
        "non-zero fill byte i8 -1",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen(", i8 0,", ", i8 -1,", 1),
        ),
        "non-zero fill byte",
    );
    push(
        "dynamic fill byte i8 %v",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                let t = format!("  %fill.b = trunc i32 %{} to i8\n", info.hist_len_ssa);
                format!("{t}{}", l.replacen(", i8 0,", ", i8 %fill.b,", 1))
            },
        ),
        "intrinsic `llvm.memset`",
    );
    push(
        "volatile memset i1 true",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen(", i1 false)", ", i1 true)", 1),
        ),
        "intrinsic `llvm.memset`",
    );
    push(
        "misaligned align 1 on llvm.memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen("align 2 ", "align 1 ", 1),
        ),
        "expected `align 2`",
    );
    push(
        "over-aligned align 4 on llvm.memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen("align 2 ", "align 4 ", 1),
        ),
        "expected `align 2`",
    );
    push(
        "missing nonnull on llvm.memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| l.replacen("ptr nonnull align 2 ", "ptr align 2 ", 1),
        ),
        "intrinsic `llvm.memset`",
    );
    push(
        "memset targeting %self directly",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                l.replacen(
                    &format!("align 2 %{}", info.hist_ptr_ssa),
                    &format!("align 2 %{}", info.self_param),
                    1,
                )
            },
        ),
        "missing `!noalias`",
    );
    push(
        "memset targeting GEP of %self",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                l.replacen(
                    &format!("align 2 %{}", info.hist_ptr_ssa),
                    &format!("align 2 %{}", info.hist_ptr_gep),
                    1,
                )
            },
        ),
        "missing `!noalias`",
    );
    push(
        "extra llvm.memset targeting %self alongside valid clear",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                let stray = l.replacen(
                    &format!("align 2 %{}", info.hist_ptr_ssa),
                    &format!("align 2 %{}", info.self_param),
                    1,
                );
                format!("{l}\n{stray}")
            },
        ),
        "outside declared mutable field slices",
    );
    push(
        "memset targeting shifted GEP of loaded slice ptr",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                let gep = format!(
                    "  %shift.p = getelementptr inbounds nuw i8, ptr %{}, i32 2\n",
                    info.hist_ptr_ssa
                );
                let ms2 = l.replacen(
                    &format!("align 2 %{}", info.hist_ptr_ssa),
                    "align 2 %shift.p",
                    1,
                );
                format!("{gep}{ms2}")
            },
        ),
        "missing `!noalias`",
    );
    push(
        "extra GEP of loaded slice ptr alongside llvm.memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                format!(
                    "  %shift.p = getelementptr inbounds nuw i8, ptr %{}, i32 2\n{l}",
                    info.hist_ptr_ssa
                )
            },
        ),
        "disallowed use of field-slice pointer",
    );
    push(
        "duplicate llvm.memset on same slice",
        edit_line(ir, sym, |l| l == ms_line, |l| format!("{l}\n{l}")),
        "multiple `llvm.memset`",
    );
    push(
        "extra load i16 through cleared slice pointer",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                format!(
                    "  %peek = load i16, ptr %{}, align 2\n{l}",
                    info.hist_ptr_ssa
                )
            },
        ),
        "disallowed use of field-slice pointer",
    );
    push(
        "extra store i16 through cleared slice pointer",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| {
                format!(
                    "  store i16 0, ptr %{}, align 2, !alias.scope !{}\n{l}",
                    info.hist_ptr_ssa, info.memset_scope_id
                )
            },
        ),
        "disallowed use of field-slice pointer",
    );
    push(
        "stray store into %self alongside llvm.memset",
        edit_line(
            ir,
            sym,
            |l| l == ms_line,
            |l| format!("{l}\n  store i32 0, ptr %{}, align 4", info.hist_len_gep),
        ),
        "outside declared mutable field slices",
    );
    let ret_line = body
        .lines()
        .find(|l| strip_tail(l) == "ret void")
        .expect("ret void");
    push(
        "llvm.memset inside a loop",
        {
            let old = format!("{ms_line}\n{ret_line}");
            let rep = format!(
                "  br label %ms.lp\n\nms.lp:\n{ms_line}\n  %lp.c = icmp eq i32 %{}, 0\n  br i1 %lp.c, label %ms.done, label %ms.lp\n\nms.done:\n  ret void",
                info.hist_len_ssa
            );
            let nb = body.replacen(&old, &rep, 1);
            ir.replacen(body, &nb, 1)
        },
        "outside loops",
    );
    push(
        "llvm.memset inside a panic block",
        {
            let old = format!("{ms_line}\n{ret_line}");
            let rep = format!(
                "  %p.c = icmp eq i32 %{}, 0\n  br i1 %p.c, label %p.ok, label %p.bad\n\np.bad:\n{ms_line}\n  tail call void @panic_clear() #999\n  unreachable\n\np.ok:\n  ret void",
                info.hist_len_ssa
            );
            let nb = body.replacen(&old, &rep, 1);
            format!(
                "{}\ndeclare dso_local void @panic_clear() unnamed_addr #999\nattributes #999 = {{ cold noinline noreturn nounwind }}\n",
                ir.replacen(body, &nb, 1)
            )
        },
        "inside a panic block",
    );
    push(
        "non-dominating byte-count shl",
        {
            let old = format!("{shl_line}\n{ms_line}\n{ret_line}");
            let rep = format!(
                "  %b.c = icmp eq i32 %{}, 0\n  br i1 %b.c, label %b.left, label %b.right\n\nb.left:\n{shl_line}\n  br label %b.right\n\nb.right:\n{ms_line}\n  ret void",
                info.hist_len_ssa
            );
            let nb = body.replacen(&old, &rep, 1);
            ir.replacen(body, &nb, 1)
        },
        "does not dominate clear",
    );
    push(
        "synthetic clear SSA name collision",
        edit_line(
            ir,
            sym,
            |l| l == shl_line,
            |l| {
                format!(
                    "{l}\n  %memset.1.c0 = icmp eq i32 %{}, 0",
                    info.hist_len_ssa
                )
            },
        ),
        "synthetic clear name collision",
    );
    push(
        "non-32-bit x86_64 target refused",
        ir.replace(
            "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"",
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"",
        )
        .replace(
            "target triple = \"riscv32\"",
            "target triple = \"x86_64-unknown-linux-gnu\"",
        )
        .replace("define dso_local ", "define ")
        .replace(
            " \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\"",
            "",
        )
        .replace(
            &format!("ptr %{}, i32 {}", info.self_param, info.hist_ptr_off),
            &format!("ptr %{}, i64 {}", info.self_param, info.hist_ptr_off),
        )
        .replace(
            &format!("ptr %{}, i32 {}", info.self_param, info.hist_len_off),
            &format!("ptr %{}, i64 {}", info.self_param, info.hist_len_off),
        ),
        "intrinsic `llvm.memset`",
    );

    out
}
