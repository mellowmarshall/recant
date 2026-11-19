//! An oracle for the module text's rules (#509's re-check), opt-in: rustc's
//! own LLVM (`llvm-as` of the `llvm-tools` rustup component of the pinned
//! toolchain, which CI hosts do not install) on the kernels fixture's IR
//! as rustc wrote it, on every near miss of the line grammar, of the
//! module text and of the token boundaries (#516), block comments among
//! them. Each near miss is refused by
//! both readers (`tests/grammar.rs`, recant-smt's `certs/grammar.rs`);
//! here LLVM's verdict on each is pinned: [`LLVM_REJECTS`] lists the near
//! misses LLVM rejects too; LLVM reads every other one, so for those the
//! readers' refusal is what stands between the text and a wrong reading.

#[path = "support/aimed_decl_ir.rs"]
mod aimed_decl_ir;
#[path = "support/aimed_ir.rs"]
mod aimed_ir;
#[path = "support/aimed_meta_di_ir.rs"]
mod aimed_meta_di_ir;
#[path = "support/aimed_meta_ir.rs"]
mod aimed_meta_ir;
#[path = "support/aimed_meta_nodes_ir.rs"]
mod aimed_meta_nodes_ir;
#[path = "support/edit.rs"]
mod edit;
#[path = "support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants serve grammar.rs
mod grammar_ir;
#[path = "support/ir.rs"]
mod ir;
#[path = "support/target32_ir.rs"]
#[allow(dead_code)] // `small_modules` serves target32.rs
mod target32_ir;
#[path = "support/text_ir.rs"]
mod text_ir;
#[path = "support/token_ir.rs"]
mod token_ir;

use std::path::PathBuf;
use std::process::Command;

/// The near misses rustc's `llvm-as` (LLVM 23.1.1, rustc 1.99.1)
/// rejects, by name.
const LLVM_REJECTS: [&str; 43] = [
    "e03: a string holds a fake `quarter_round` (rotate 16 to 15)",
    "the table in `addrspace(1)`",
    "e03r: a comment's `\\r` hides a string's opening line (a fake `quarter_round`)",
    "a form feed between two lines",
    "a module line of no listed kind (`module asm`)",
    "a second `define` of the same name",
    "t_layout_after: the layout line moved after the module's last line",
    "a global defined twice",
    "a `declare` twice",
    "a global defined twice without space before `=` (#591)",
    "a numbered metadata node defined twice without space before `=` (#591)",
    "a global defined once unquoted and once quoted (#591)",
    "a global defined once unquoted and once hex-escaped (#591)",
    "a global defined once with `\\\\` and once with `\\5C` (#591)",
    "a `declare` twice with space before `(` (#591)",
    "a `declare` twice behind string attributes holding ` @` (#591)",
    "a metadata string `!\"...\" = !{}` at module level (#591)",
    "an empty quoted global `@\"\"` alongside `@0` (#591)",
    "a quoted global `@\"a\\00b\"` holding a NUL escape (#591)",
    "a quoted local `%\"a\\00b\"` holding a NUL escape in an untouched body (#591)",
    "a global defined once with `\\7g` and once with `\\\\7g` (#591)",
    "a symbol defined once as a global and once as a `declare` (#591)",
    "a hyphenated global defined unquoted and quoted (#591)",
    "i02: a second `xor` with no `%N =` after a `xor`",
    "a second call with a function type (`call void (ptr) @f(`) after a store",
    "a label `00:` for the entry block",
    "a type `i32` glued to a word (`i32store`)",
    "a keyword glued to `.x` (`align.x 1`)",
    "a word ending in `c` glued to a string (`xc\"...\"`)",
    "a keyword glued to a number (`align-4`)",
    "a numbered name glued to a word (`%2x`)",
    "a named name glued to a string (`%_0.i18\"x\"`)",
    "a quoted name glued to a word (`@\"alloc...\"x`)",
    "a string glued to a word (`c\"...\"x`)",
    "a quoted label `\"zz\":` after a store",
    "a hex number glued to a word (`0x1Fstore`)",
    "a `s0x` integer glued to a string (`s0x1F\"x\"`)",
    "a float glued to a word (`1.5e` then `x`)",
    "`+inf` glued to a word",
    "a `+` that starts no number (`+1`)",
    "`...` glued to a word",
    "a word LLVM cuts after `cc` (`cc10`)",
    "`#define`: a `#` with no group before a word",
];

/// rustc's `llvm-as`: in its sysroot's `lib/rustlib/<host>/bin`.
fn llvm_as() -> PathBuf {
    let out = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .expect("rustc runs");
    let lib = PathBuf::from(String::from_utf8(out.stdout).expect("utf-8").trim());
    let tool = lib.with_file_name("bin").join("llvm-as");
    assert!(
        tool.exists(),
        "no {} (rustup component add llvm-tools)",
        tool.display()
    );
    tool
}

/// Does `llvm-as` read `text`? Its message when it does not.
fn reads(tool: &PathBuf, text: &str, tag: &str) -> Result<(), String> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(format!("llvm-as-{}-{tag}.ll", std::process::id()));
    std::fs::write(&path, text).expect("the module file");
    let out = Command::new(tool)
        .arg(&path)
        .args(["-o", "/dev/null"])
        .output()
        .expect("llvm-as runs");
    std::fs::remove_file(&path).ok();
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr)
            .lines()
            .next()
            .unwrap_or("")
            .to_string())
    }
}

#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_reads_the_real_ir_and_its_verdicts_on_the_near_misses_hold() {
    let tool = llvm_as();
    let ir = ir::ir_host();
    let dbg = ir::compile_host(2);
    for (what, text) in [("kernels", ir), ("kernels with debug info", dbg.as_str())] {
        assert_eq!(
            reads(&tool, text, "real"),
            Ok(()),
            "{what} as rustc wrote it"
        );
    }
    let misses = grammar_ir::near_misses(ir)
        .into_iter()
        .chain(text_ir::near_misses(ir))
        .chain(token_ir::near_misses(ir));
    let (mut taken, mut rejected, mut wrong) = (0, 0, Vec::new());
    for (k, nm) in misses.enumerate() {
        let verdict = reads(&tool, &nm.ir, &k.to_string());
        let llvm = if verdict.is_ok() { "reads" } else { "rejects" };
        println!(
            "{}\t{llvm}\t{}",
            nm.what,
            verdict.clone().err().unwrap_or_default()
        );
        if verdict.is_err() != LLVM_REJECTS.contains(&nm.what) {
            wrong.push(format!("{}: LLVM {llvm} it", nm.what));
        }
        taken += usize::from(verdict.is_ok());
        rejected += usize::from(verdict.is_err());
    }
    println!("{taken} near misses LLVM reads, {rejected} it rejects");
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!((taken, rejected), (50, 43));
    for (k, ok) in text_ir::agreements(ir).into_iter().enumerate() {
        assert_eq!(
            reads(&tool, &ok.ir, &format!("text-ok-{k}")),
            Ok(()),
            "{}",
            ok.what
        );
    }
    second_target(&tool, ir);
    aimed(&tool, ir, &dbg);
}

/// RV32IM's modules as rustc wrote them, and the second target's near
/// misses (`target32_ir`), on the RV32IM kernels module and on the host's
/// (`host`): LLVM reads every one of the 19 (a call may state another
/// function type than its callee's `declare`), so the readers' refusal
/// (`tests/target32.rs`) is what stands between each and a wrong reading.
fn second_target(tool: &PathBuf, host: &str) {
    let modules = std::iter::once(("kernels", target32_ir::KERNELS32)).chain(target32_ir::OTHERS32);
    for (what, text) in modules {
        assert_eq!(
            reads(tool, text, "rv32"),
            Ok(()),
            "RV32IM {what} as rustc wrote it"
        );
    }
    let misses = target32_ir::near_misses32()
        .into_iter()
        .chain(target32_ir::near_misses64(host));
    let (mut taken, mut rejected, mut wrong) = (0, 0, Vec::new());
    for (k, nm) in misses.enumerate() {
        let verdict = reads(tool, &nm.ir, &format!("rv32-{k}"));
        let llvm = if verdict.is_ok() { "reads" } else { "rejects" };
        println!(
            "{}\t{llvm}\t{}",
            nm.what,
            verdict.clone().err().unwrap_or_default()
        );
        if verdict.is_err() {
            wrong.push(format!("{}: LLVM {llvm} it", nm.what));
        }
        taken += usize::from(verdict.is_ok());
        rejected += usize::from(verdict.is_err());
    }
    println!("second target: {taken} near misses LLVM reads, {rejected} it rejects");
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!((taken, rejected), (19, 0));
}

/// LLVM's verdicts on #577's aimed near misses and agreements: `llvm-as`
/// rejects the 7 non-vacuous near misses and reads the 3 vacuous
/// `range(iK 0, 0)` cases (which both gates refuse intentionally) plus the
/// 3 agreements.
fn aimed(tool: &PathBuf, ir: &str, dbg: &str) {
    const AIMED_READS: [&str; 10] = [
        "range: result range(i32 0, 0) (vacuous empty)",
        "range: parameter range(i8 0, 0) (vacuous empty)",
        "range: intrinsic range(i8 0, 0) (vacuous empty)",
        "debug: variable metadata is a !DILocation (#582)",
        "panic: location global leading-zero count (#584)",
        "panic: location global local_unnamed_addr linkage (#584)",
        "panic: location global spaced < { (#584)",
        "panic: location global spaced } > (#584)",
        "panic: location global inner @rust_eh_personality (#584)",
        "table: memcpy global cannot use panic_location shape (#584)",
    ];
    let misses = aimed_ir::near_misses(ir)
        .into_iter()
        .chain(aimed_ir::near_misses_dbg(dbg));
    let (mut taken, mut rejected, mut wrong) = (0, 0, Vec::new());
    for (k, nm) in misses.enumerate() {
        let verdict = reads(tool, &nm.ir, &format!("aimed-{k}"));
        let expect_read = AIMED_READS.contains(&nm.what);
        if verdict.is_ok() != expect_read {
            wrong.push(format!("{}: LLVM {:?} it", nm.what, verdict));
        }
        taken += usize::from(verdict.is_ok());
        rejected += usize::from(verdict.is_err());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!((taken, rejected), (10, 24));
    for (k, ok) in aimed_ir::agreements(ir, dbg)
        .into_iter()
        .chain(aimed_decl_ir::agreements(ir))
        .chain(aimed_meta_ir::agreements(ir))
        .chain(aimed_meta_di_ir::agreements_dbg(dbg))
        .enumerate()
    {
        assert_eq!(
            reads(tool, &ok.ir, &format!("aimed-ok-{k}")),
            Ok(()),
            "{}",
            ok.what
        );
    }
    const DECL_READS: [&str; 19] = [
        "attributes: no space before = on personality attribute group (#583)",
        "panic: nounwind alone on panic callee attribute group (#583)",
        "declare: @llvm.fshl.i32 non-canonical quoted name with string attr before @ (#583)",
        "declare: @llvm.fshl.i32 hex-escaped quoted name (#583)",
        "declare: @llvm.memcpy.p0.p0.i64 missing immarg (#583)",
        "declare: @llvm.lifetime.start.p0 extra parameter (#583)",
        "declare: @llvm.lifetime.start.p0 captures(address) instead of none (#583)",
        "declare: @llvm.scmp.i32.i32 wrong range bounds (#583)",
        "declare: @rust_eh_personality 4-parameter narrowing (#583)",
        "attributes: out-of-order words in personality attribute group (#583)",
        "attributes: redundant none default in memory(none, argmem: none) (#583)",
        "panic: willreturn on panic callee attribute group (#583)",
        "panic: nounwind willreturn on panic callee attribute group (#583)",
        "panic: memory(none) on panic callee attribute group (#583)",
        "panic: willreturn nounwind on panic call-site attribute group (#583)",
        "rv32 attributes: nonlazybind in define attribute group (#583)",
        "rv32 panic: willreturn in panic callee attribute group (#583)",
        "rv32 panic: willreturn in panic call-site attribute group (#583)",
        "rv32 declare: @rust_eh_personality rejected on RV32IM (#583)",
    ];
    let (_, misses32) = aimed_decl_ir::near_misses32();
    let (mut dtaken, mut drejected, mut dwrong) = (0, 0, Vec::new());
    for (k, nm) in aimed_decl_ir::near_misses(ir)
        .into_iter()
        .chain(misses32)
        .enumerate()
    {
        let verdict = reads(tool, &nm.ir, &format!("aimed-decl-{k}"));
        let expect_read = DECL_READS.contains(&nm.what);
        println!("decl: {}\t{:?}", nm.what, verdict);
        if verdict.is_ok() != expect_read {
            dwrong.push(format!("{}: LLVM {:?} it", nm.what, verdict));
        }
        dtaken += usize::from(verdict.is_ok());
        drejected += usize::from(verdict.is_err());
    }
    assert!(dwrong.is_empty(), "{dwrong:#?}");
    assert_eq!((dtaken, drejected), (19, 20));
    const META_READS: [&str; 33] = [
        "global: private local_unnamed_addr table global (#598)",
        "define: disallowed !range !42 on define (#594)",
        "define: duplicate !guid on define (#594)",
        "define: out-of-order !guid before !dbg on define (#594)",
        "global: disallowed !range !42 on panic message global (#594)",
        "global: duplicate !guid on table global (#594)",
        "global: out-of-order !guid before !dbg on table global (#594)",
        "body: disallowed , !range on load (#594)",
        "body: duplicate , !noundef on load (#594)",
        "body: out-of-order , !noundef before !alias.scope on load (#594)",
        "define: !guid points to i32 instead of i64 (#594)",
        "define: !dbg points to non-distinct !DISubprogram (#594)",
        "global: !dbg points to !DIFile instead of !DIGlobalVariableExpression (#594)",
        "body: !llvm.loop on load (#594)",
        "body: !llvm.loop non-distinct tuple (#594)",
        "body: !llvm.loop wrong self reference (#594)",
        "body: !alias.scope on binary add (#594)",
        "body: alias scope missing distinct (#594)",
        "body: alias domain missing distinct (#594)",
        "di_var: out-of-order file before scope (#594)",
        "di_var: missing required field file (#594)",
        "di_var: missing required field line (#594)",
        "di_var: missing required field type (#594)",
        "di_var: scope points to !DIFile (#594)",
        "di_var: file points to !DISubprogram (#594)",
        "di_var: type points to !DIFile (#594)",
        "di_loc: missing required field line (#594)",
        "di_loc: scope points to !DIFile (#594)",
        "di_loc: inlinedAt points to !DISubprogram (#594)",
        "f2_global: !DIGlobalVariableExpression var pointing to tuple (#594)",
        "body: !alias.scope with empty scope list !{} (#616)",
        "body: !noalias with empty scope list !{} (#616)",
        "gv: missing required field name (#616)",
    ];
    let (mut mtaken, mut mrejected, mut mwrong) = (0, 0, Vec::new());
    for (k, nm) in aimed_meta_ir::near_misses(ir)
        .into_iter()
        .chain(aimed_meta_di_ir::near_misses_dbg(dbg))
        .chain(aimed_meta_nodes_ir::near_misses(ir))
        .chain(aimed_meta_nodes_ir::near_misses_dbg(dbg))
        .enumerate()
    {
        // `llvm-as` 23.1.1 loops without terminating on a cyclic `inlinedAt` chain.
        if nm.what == aimed_meta_di_ir::CYCLIC_LOC_WHAT {
            continue;
        }
        let verdict = reads(tool, &nm.ir, &format!("aimed-meta-{k}"));
        let expect_read = META_READS.contains(&nm.what);
        println!("meta: {}\t{:?}", nm.what, verdict);
        if verdict.is_ok() != expect_read {
            mwrong.push(format!("{}: LLVM {:?} it", nm.what, verdict));
        }
        mtaken += usize::from(verdict.is_ok());
        mrejected += usize::from(verdict.is_err());
    }
    assert!(mwrong.is_empty(), "{mwrong:#?}");
    assert_eq!((mtaken, mrejected), (33, 203));
    for (k, ok) in aimed_meta_ir::agreements(ir)
        .into_iter()
        .chain(aimed_meta_di_ir::agreements_dbg(dbg))
        .chain(aimed_meta_nodes_ir::agreements_dbg(dbg))
        .enumerate()
    {
        assert_eq!(
            reads(tool, &ok.ir, &format!("aimed-meta-ok-{k}")),
            Ok(()),
            "{}",
            ok.what
        );
    }
}
