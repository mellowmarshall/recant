use super::{Target, Tok, gate as read};

fn gate(text: &str) -> Result<(&'static str, Vec<String>), String> {
    read(text, Target::X86_64).map(|(p, t)| (p, t.iter().map(Tok::show).collect()))
}

#[test]
fn the_allowed_shapes_and_no_more() {
    let ok = [
        ("start:", "label"),
        ("}", "end"),
        ("", "blank"),
        ("  %s = alloca [48 x i8], align 4", "alloca"),
        (
            "  call void @llvm.lifetime.end.p0(ptr nonnull %s)",
            "lifetime",
        ),
        (
            "  tail call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(12) %d, ptr noundef nonnull align 1 dereferenceable(12) @g, i64 12, i1 false)",
            "memcpy",
        ),
        (
            "  %p = getelementptr inbounds nuw i8, ptr %_0, i64 48",
            "getelementptr",
        ),
        ("  store i32 %counter, ptr %p, align 4", "store"),
        ("  ret void", "ret"),
        ("  %x = add nuw nsw i32 %a, -7", "binary"),
        ("  %c = icmp samesign ult i32 %a, %b", "icmp"),
        ("  %s = select i1 %c, i1 %a, i1 false", "select"),
        ("  %z = zext nneg i8 %a to i64", "cast"),
        (
            "  %r = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 16)",
            "intrinsic",
        ),
        ("  %p = phi i32 [ 0, %start ], [ %x, %bb1 ]", "phi"),
        ("  switch i16 %0, label %def [", "switch_head"),
        ("    i16 2, label %bb4", "switch_case"),
        ("    i16 -1, label %bb4", "switch_case"),
        ("  ]", "switch_end"),
        (
            "    #dbg_value(!DIArgList(i32 %a, i32 poison), !4, !DIExpression(DW_OP_LLVM_arg, 0), !5)",
            "debug",
        ),
        (
            "define void @f(i32 noundef %c, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %n) unnamed_addr #1 personality ptr @rust_eh_personality !guid !2 {",
            "define",
        ),
    ];
    for (line, p) in ok {
        assert_eq!(gate(line).map(|g| g.0), Ok(p), "{line}");
    }
    for (line, why) in [
        ("  ret void i32", "no allowed shape"),
        ("  ret", "no allowed shape"),
        ("ret void", "no allowed shape"),
        (
            "  store i32 %c, ptr getelementptr inbounds (i8, ptr %p, i64 4), align 4",
            "constant expression",
        ),
        (
            "  %\"a = b\" = getelementptr inbounds nuw i8, ptr %_0, i64 48",
            "a name outside",
        ),
        ("é  ret void", "outside LLVM's tokens"),
        ("  store i32 %c, ptr %p, align", "no allowed shape"),
        ("  store i32 %c, ptr %p, align 3", "no allowed shape"),
        ("  %x = add i8 %a, 128", "no allowed shape"),
        ("  %x = add i32 %a, 07", "no allowed shape"),
        ("  %x = add i32 %7x, 1", "no allowed shape"),
        ("  %x = add i32 %07, 1", "not as LLVM prints it"),
        ("  %x = add i32x %a, 1", "(`add i32`)"),
        ("  switch i64 %0, label %def [", "(`switch i64`)"),
        ("  i16 2, label %bb4", "not as LLVM prints it"),
        ("    i16 32768, label %bb4", "no allowed shape"),
        (
            "  sext #dbg_value(ptr %d, !1, !DIExpression(), !2)",
            "no allowed shape",
        ),
        ("  %x = add i32 %a, -0", "no allowed shape"),
        ("  %x = and i1 %a, 1", "no allowed shape"),
        ("  %x = add exact i32 %a, %b", "no allowed shape"),
        ("  %z = zext i32 %a to i8", "no allowed shape"),
        (
            "    #dbg_value(i32 !DIArgList(i32 %a), !4, !DIExpression(), !5)",
            "no allowed shape",
        ),
        (
            "  store i32 %a, ptr %p, align 4 store i32 %b, ptr %p, align 4",
            "no allowed shape",
        ),
        ("  %\"open = alloca [4 x i8], align 4", "unclosed"),
        (
            "  %p=getelementptr inbounds nuw i8, ptr %_0, i64 48",
            "not as LLVM prints",
        ),
        ("  %\"s\" = alloca [48 x i8], align 4", "not as LLVM prints"),
        ("\tret void", "not as LLVM prints"),
        ("  ret  void", "not as LLVM prints"),
        (
            "  %p = phi i32 [0, %start], [ %x, %bb1 ]",
            "not as LLVM prints",
        ),
        (
            "  call void @llvm.lifetime.end.p0 (ptr nonnull %s)",
            "not as LLVM prints",
        ),
    ] {
        assert!(gate(line).unwrap_err().contains(why), "{line}");
    }
}

#[test]
fn each_target_takes_its_own_index_type_and_copy() {
    let gep = |t: &str| format!("  %p = getelementptr inbounds nuw i8, ptr %_0, {t} 48");
    let copy = |t: &str, n: &str| {
        format!(
            "  call void @llvm.memcpy.p0.p0.{t}(ptr noundef nonnull align 4 dereferenceable(48) %d, ptr noundef nonnull align 4 dereferenceable(48) %s, {n} 48, i1 false)"
        )
    };
    for (line, ours, theirs) in [
        (gep("i64"), Target::X86_64, Target::Riscv32),
        (gep("i32"), Target::Riscv32, Target::X86_64),
        (copy("i64", "i64"), Target::X86_64, Target::Riscv32),
        (copy("i32", "i32"), Target::Riscv32, Target::X86_64),
    ] {
        assert!(read(&line, ours).is_ok(), "{line} ({ours:?})");
        let e = read(&line, theirs).expect_err(&line);
        assert!(e.contains("no allowed shape"), "{line} ({theirs:?}): {e}");
    }
    for line in [copy("i64", "i32"), copy("i32", "i64")] {
        for t in [Target::X86_64, Target::Riscv32] {
            let e = read(&line, t).expect_err(&line);
            assert!(e.contains("no allowed shape"), "{line} ({t:?}): {e}");
        }
    }
}
