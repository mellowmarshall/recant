//! An oracle for the module text's rules (#509's re-check), opt-in: rustc's
//! own LLVM (`llvm-as` of the `llvm-tools` rustup component of the pinned
//! toolchain, which CI hosts do not install) on the kernels fixture's IR
//! as rustc wrote it, on every near miss of the line grammar and of the
//! module text, block comments among them. Each near miss is refused by
//! both readers (`tests/grammar.rs`, recant-smt's `certs/grammar.rs`);
//! here LLVM's verdict on each is pinned: [`LLVM_REJECTS`] lists the near
//! misses LLVM rejects too; LLVM reads every other one, so for those the
//! readers' refusal is what stands between the text and a wrong reading.

#[path = "support/edit.rs"]
mod edit;
#[path = "support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants serve grammar.rs
mod grammar_ir;
#[path = "support/ir.rs"]
#[allow(dead_code)] // `compile_crate` serves the other fixtures
mod ir;
#[path = "support/text_ir.rs"]
mod text_ir;

use std::path::PathBuf;
use std::process::Command;

/// The near misses rustc's `llvm-as` (LLVM 23.1.1, rustc 1.99.1)
/// rejects, by name.
const LLVM_REJECTS: [&str; 9] = [
    "e03: a string holds a fake `quarter_round` (rotate 16 to 15)",
    "the table in `addrspace(1)`",
    "e03r: a comment's `\\r` hides a string's opening line (a fake `quarter_round`)",
    "a form feed between two lines",
    "a module line of no listed kind (`module asm`)",
    "a second `define` of the same name",
    "t_layout_after: the layout line moved after the module's last line",
    "a global defined twice",
    "a `declare` twice",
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
    let ir = ir::ir();
    let dbg = ir::compile(2);
    for (what, text) in [("kernels", ir), ("kernels with debug info", dbg.as_str())] {
        assert_eq!(
            reads(&tool, text, "real"),
            Ok(()),
            "{what} as rustc wrote it"
        );
    }
    let misses = grammar_ir::near_misses(ir)
        .into_iter()
        .chain(text_ir::near_misses(ir));
    let (mut taken, mut rejected) = (0, 0);
    for (k, nm) in misses.enumerate() {
        let verdict = reads(&tool, &nm.ir, &k.to_string());
        let llvm = if verdict.is_ok() { "reads" } else { "rejects" };
        println!(
            "{}\t{llvm}\t{}",
            nm.what,
            verdict.clone().err().unwrap_or_default()
        );
        let listed = LLVM_REJECTS.contains(&nm.what);
        assert_eq!(verdict.is_err(), listed, "{}: LLVM {llvm} it", nm.what);
        taken += usize::from(verdict.is_ok());
        rejected += usize::from(verdict.is_err());
    }
    println!("{taken} near misses LLVM reads, {rejected} it rejects");
    assert_eq!((taken, rejected), (34, 9));
}
