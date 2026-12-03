//! The inliners' near misses (#766), on small RV32IM modules: each is
//! refused by name by both inliners (`recant_lift::inlined`,
//! `recant_smt::llvm_inline::inlined`, written apart), and the two write
//! the same text for each module they take: a call in a block that is not
//! the entry, before a `phi` that then names the callee's return block. A
//! local array read in a block other than the one that set it is refused
//! by both readers.

const LAYOUT: &str = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"";
const GROUPS: &str = "attributes #0 = { nounwind \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\nattributes #1 = { nounwind }\nattributes #2 = { noreturn nounwind \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }";
const P: &str = "ptr noalias nofree noundef align 4 dereferenceable(4)";

/// A module of callee `@g` (its parameters and body) and caller `@f(%q)`
/// (its body), then `extra` module lines.
fn module(g: (&str, &str), f: &str, extra: &str) -> String {
    let (gp, gb) = g;
    format!(
        "{LAYOUT}\n\ndefine dso_local void @g({gp}) unnamed_addr #0 {{\n{gb}\n}}\n\ndefine dso_local void @f({P} %q, i32 noundef %x) unnamed_addr #0 {{\n{f}\n}}\n{extra}\n{GROUPS}\n"
    )
}

/// The caller's call of `@g` with `%q`.
fn call() -> String {
    format!("  call void @g({P} %q) #1")
}

/// Both inliners' text of `@f`, or both refusals (the lifter's line put as
/// the checker's).
fn both(ir: &str) -> (Result<Vec<String>, String>, Result<Vec<String>, String>) {
    let l = recant_lift::inlined(ir, "f").map_err(|(n, e)| format!("line {n}: {e}"));
    (l, recant_smt::llvm_inline::inlined(ir, "f"))
}

#[test]
fn both_inliners_refuse_each_near_miss_by_name() {
    let store = "  store i32 1, ptr %p, align 4";
    let one = format!("start:\n{store}\n  ret void");
    let caller = format!("start:\n{}\n  ret void", call());
    let alloca = "  %a = alloca [4 x i8], align 4";
    let dbg = "    #dbg_value(ptr %p, !1, !DIExpression(), !2)";
    let gp = format!("{P} %p");
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "a recursive call",
            module(
                (
                    &format!("{P} %p, i32 noundef %y"),
                    &format!("start:\n  call void @f({P} %p, i32 noundef %y) #1\n  ret void"),
                ),
                &format!("start:\n  call void @g({P} %q, i32 noundef %x) #1\n  ret void"),
                "",
            ),
            "recursive call",
        ),
        (
            "two returns",
            module(
                (
                    &format!("{P} %p, i32 noundef %y"),
                    "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %a, label %b\na:\n  ret void\nb:\n  ret void",
                ),
                &format!("start:\n  call void @g({P} %q, i32 noundef %x) #1\n  ret void"),
                "",
            ),
            "2 returns",
        ),
        (
            "a callee with no `void` result",
            module(
                (
                    &gp,
                    "start:\n  %v = load i32, ptr %p, align 4\n  ret i32 %v",
                ),
                &caller,
                "",
            )
            .replace(
                "define dso_local void @g(",
                "define dso_local noundef i32 @g(",
            ),
            "no `void` result",
        ),
        (
            "a callee `alloca` past its entry block",
            module(
                (
                    &gp,
                    &format!("start:\n  br label %bb1\nbb1:\n{alloca}\n  ret void"),
                ),
                &caller,
                "",
            ),
            "outside its entry block",
        ),
        (
            "one argument too few",
            module((&format!("{P} %p, i32 noundef %y"), &one), &caller, ""),
            "parameters in number and type",
        ),
        (
            "an argument of another type",
            module(("i32 noundef %y", "start:\n  ret void"), &caller, ""),
            "parameters in number and type",
        ),
        (
            "a `noreturn` callee",
            module((&gp, &one), &caller, "").replace(
                "@g(ptr noalias nofree noundef align 4 dereferenceable(4) %p) unnamed_addr #0",
                "@g(ptr noalias nofree noundef align 4 dereferenceable(4) %p) unnamed_addr #2",
            ),
            "`noreturn` function",
        ),
        (
            "a declared callee",
            module(
                (&gp, &one),
                &caller.replace("@g(", "@h("),
                &format!("declare dso_local void @h({P}) unnamed_addr #0"),
            ),
            "is no function the module defines",
        ),
        (
            "a callee with a dangling debug record",
            module(
                (&gp, &format!("start:\n{store}\n  ret void\n{dbg}")),
                &caller,
                "",
            ),
            "a debug record",
        ),
        (
            "a callee whose panic-only setup the panic pass drops",
            module(
                (
                    &format!("{P} %p, i32 noundef %y"),
                    &format!(
                        "start:\n{alloca}\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %bb1, label %panic\npanic:\n  store i32 %y, ptr %a, align 4\n  tail call void @die(i32 noundef %y) #2\n  unreachable\nbb1:\n  ret void"
                    ),
                ),
                &format!("start:\n  call void @g({P} %q, i32 noundef %x) #1\n  ret void"),
                "declare dso_local void @die(i32 noundef) unnamed_addr #2",
            ),
            "panic-only setup",
        ),
        (
            "a call in a block with no label",
            module((&gp, &one), &format!("{}\n  ret void", call()), ""),
            "a block with no label",
        ),
        (
            "a call group with a metadata attachment",
            module((&gp, &one), &caller, "").replace(
                "attributes #1 = { nounwind }",
                "attributes #1 = { nounwind }, !guid !9",
            ),
            "metadata attachment",
        ),
        (
            "a call group other than `{ nounwind }`",
            module((&gp, &one), &caller.replace(" #1", " #0"), ""),
            "nounwind",
        ),
    ];
    for (what, ir, why) in cases {
        let (l, c) = both(&ir);
        let (le, ce) = (l.expect_err(what), c.expect_err(what));
        assert!(
            le.contains(why) && ce.contains(why),
            "{what}:\n lifter: {le}\n checker: {ce}"
        );
    }
}

#[test]
fn both_inliners_write_the_same_text_and_relabel_a_phi() {
    let g = (
        &*format!("{P} %p"),
        "start:\n  br label %bb1\nbb1:\n  store i32 1, ptr %p, align 4\n  ret void",
    );
    let f = format!(
        "start:\n  %c = icmp eq i32 %x, 0\n  br i1 %c, label %bb1, label %bb2\nbb1:\n{}\n  br label %bb2\nbb2:\n  %r = phi i32 [ 1, %start ], [ 2, %bb1 ]\n  store i32 %r, ptr %q, align 4\n  ret void",
        call()
    );
    let ir = module(g, &f, "");
    let (l, c) = both(&ir);
    assert_eq!(l, c);
    let text = c.expect("inlines").join("\n");
    for line in [
        "bb1:\n  br label %inl.0.bb1\ninl.0.bb1:\n  store i32 1, ptr %q, align 4\n  br label %bb2",
        "  %r = phi i32 [ 1, %start ], [ 2, %inl.0.bb1 ]",
    ] {
        assert!(text.contains(line), "{line}\nin:\n{text}");
    }
    // a callee of one block: spliced in place, its `ret void` dropped
    let ir = module(
        (g.0, "start:\n  store i32 1, ptr %p, align 4\n  ret void"),
        &format!("start:\n{}\n  ret void", call()),
        "",
    );
    let (l, c) = both(&ir);
    assert_eq!(l, c);
    assert!(
        c.expect("inlines")
            .join("\n")
            .contains("start:\n  store i32 1, ptr %q, align 4\n  ret void")
    );
}

#[test]
fn a_local_array_read_in_another_block_reads_through_its_predecessors() {
    // #1017: the word set in `start` is read in `bb1` (#766 refused it);
    // both readers forward it, with no `phi` (one predecessor)
    let f = "start:\n  %a = alloca [4 x i8], align 4\n  store i32 7, ptr %a, align 4\n  br label %bb1\nbb1:\n  %v = load i32, ptr %a, align 4\n  store i32 %v, ptr %q, align 4\n  ret void";
    let ir = module((&format!("{P} %p"), "start:\n  ret void"), f, "");
    recant_lift::lift(&ir, "f").expect("lifter reads it");
    recant_smt::llvm_ir::read(&ir, "f").expect("checker reads it");
    // a lifetime marker on the way unsets it: both refuse the read
    let marked = f.replace(
        "  br label %bb1\n",
        "  call void @llvm.lifetime.end.p0(ptr nonnull %a)\n  br label %bb1\n",
    );
    let ir = module((&format!("{P} %p"), "start:\n  ret void"), &marked, "");
    let l = recant_lift::lift(&ir, "f").map(|_| ()).expect_err("lifter");
    let c = recant_smt::llvm_ir::read(&ir, "f")
        .map(|_| ())
        .expect_err("checker");
    let why = "a load of byte 0 before a store or a fill sets it";
    assert!(l.to_string().contains(why) && c.contains(why), "{l}\n{c}");
}

#[test]
fn both_inliners_move_a_late_callees_alloca_to_the_entry_block() {
    // #1017: a callee with an `alloca` called past the caller's entry
    // block (`poly1305::mac`'s call of `mul_mod`): its `alloca` goes to
    // the caller's entry block, the same text in both inliners
    let gp = format!("{P} %p");
    let alloca = "  %a = alloca [4 x i8], align 4";
    let ir = module(
        (&gp, &format!("start:\n{alloca}\n  ret void")),
        &format!("start:\n  br label %bb1\nbb1:\n{}\n  ret void", call()),
        "",
    );
    let (l, c) = both(&ir);
    assert_eq!(l, c);
    let text = c.expect("inlines").join("\n");
    assert!(
        text.contains(
            "start:\n  %inl.0.a = alloca [4 x i8], align 4\n  br label %bb1\nbb1:\n  ret void"
        ),
        "{text}"
    );
}
