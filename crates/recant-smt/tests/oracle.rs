//! The metamorphic oracle (#509's third review, kept by #516), opt-in: it
//! needs rustc's own LLVM (`llvm-as`, `llvm-dis` 23.1.1 of the pinned
//! toolchain's `llvm-tools`, which CI hosts do not install) and skips with
//! a message when they are absent. It mutates the kernels fixture's IR
//! (rustc's) with a fixed seed (`oracle/plans.rs`: joins, splits, glue,
//! re-spelled numbered names, single-token edits of the module lines the
//! taken functions depend on and of five kernels' body lines, one of them
//! `chacha20::block` with its `call` lines, #766), adds the
//! third review's probes and the other token near misses
//! (`token_ir`), asks LLVM what each mutant means (`oracle/canon.rs`: a
//! canonical projection per function both readers take) and both readers
//! what they read, and holds each mutant to its verdict:
//!
//! - LLVM rejects it: no reader panics;
//! - the same meaning (the projection unchanged): each reader refuses, or
//!   reads what it read in the module as rustc wrote it; never one reader
//!   only (class B);
//! - another meaning: each reader refuses or reads otherwise ("follows");
//!   both reading the old function is allowed only where the change is of
//!   a kind no reader reads (`canon::NORMS`), named by that kind;
//! - whenever the readers' module text rules pass (a function is read),
//!   LLVM's entities, each function's instruction count and each one's
//!   attribute words are those of the module's lines (`canon::structure`):
//!   one entity or instruction per line, one group per group number;
//! - the review's r7_byte0 (a table byte changed): both readers read
//!   otherwise each function LLVM gives another meaning (a lift's data
//!   memory is in its reading).
//!
//! `ORACLE_MUTANTS` (2,000), `ORACLE_SEED` (516) and `ORACLE_WORKERS` (4)
//! size a run. Its twin runs the same on the kernels fixture's RV32IM
//! module (#511, `recant-lift-kernels/ir32`) with RV32IM's near misses.
//! A third test (#566, `oracle/swaps.rs`) holds the name table to LLVM on
//! every real function both readers take: each swap of two values of
//! different types is rejected by `llvm-as` and refused by both readers.

#[cfg(feature = "opt-in")]
#[path = "oracle/aimed.rs"]
mod aimed;
#[path = "oracle/aimed_small.rs"]
mod aimed_small;
#[cfg(feature = "opt-in")]
#[path = "oracle/canon.rs"]
mod canon;
#[path = "../../recant-lift/tests/support/edit.rs"]
#[allow(dead_code)]
mod edit;
#[path = "../../recant-lift/tests/support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants and near misses serve grammar.rs
mod grammar_ir;
#[path = "oracle/harness.rs"]
mod harness;
#[cfg(feature = "opt-in")]
#[path = "../../recant-lift/tests/support/ir.rs"]
mod ir;
#[cfg(feature = "opt-in")]
#[path = "oracle/metamorphic.rs"]
mod metamorphic;
#[cfg(feature = "opt-in")]
#[path = "../../recant-lift/tests/support/names_ir.rs"]
#[allow(dead_code)]
mod names_ir;
#[cfg(feature = "opt-in")]
#[path = "oracle/phi_order.rs"]
mod phi_order;
#[cfg(feature = "opt-in")]
#[path = "../../recant-lift/tests/support/phi_order_ir.rs"]
mod phi_order_ir;
#[cfg(feature = "opt-in")]
#[path = "oracle/plans.rs"]
mod plans;
#[cfg(feature = "opt-in")]
#[path = "oracle/swaps.rs"]
mod swaps;
#[cfg(feature = "opt-in")]
#[path = "../../recant-lift/tests/support/target32_ir.rs"]
#[allow(dead_code)] // the other crates' IR serves target32.rs
mod target32_ir;
#[cfg(feature = "opt-in")]
#[path = "../../recant-lift/tests/support/token_ir.rs"]
mod token_ir;

#[cfg(feature = "opt-in")]
use harness::{llvm, with_tools};

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_and_both_readers_agree_on_mutated_modules() {
    let text = ir::ir_host();
    let near = token_ir::near_misses(text).into_iter();
    let near = near.map(|nm| (nm.what.to_string(), nm.ir)).collect();
    metamorphic::agree(text, near);
}

/// The same on the kernels fixture's RV32IM module (#511), with RV32IM's
/// near misses (`target32_ir`): LLVM reads `riscv32` IR, and both readers
/// agree with it by the same verdicts.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_and_both_readers_agree_on_mutated_rv32im_modules() {
    let near = target32_ir::near_misses32().into_iter();
    let near = near.map(|nm| (nm.what.to_string(), nm.ir)).collect();
    metamorphic::agree(target32_ir::KERNELS32, near);
}

/// The name table against LLVM (#566, `oracle/swaps.rs`): on both
/// targets, `llvm-as` accepts every real module as rustc wrote it, and
/// rejects every swap of two values of different types in each line of
/// every real function both readers take (2,180 swaps of 136 functions on
/// x86-64, 2,695 of 141 on RV32IM); both readers refuse each at the gate.
/// `ORACLE_WORKERS` (4) threads.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_rejects_every_swap_and_both_readers_refuse_it() {
    with_tools(|tools| {
        let workers = std::env::var("ORACLE_WORKERS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);
        for target in [
            recant_lift::llvm::HOST_TARGET,
            recant_lift::llvm::RUSTC_TARGET,
        ] {
            let irs = swaps::real_ir(target);
            let (functions, n, failures) = swaps::check(&tools.0, &irs, workers);
            println!("{target}: {functions} functions both readers take, {n} swaps");
            // at most 10 lines of a refusal (PLAYBOOK §1.1)
            for f in failures.iter().take(10) {
                println!("FAIL {f}");
            }
            assert!(failures.is_empty(), "{target}: {} failures", failures.len());
            assert!(functions >= 130 && n >= 2_000, "{target}: {functions}, {n}");
        }
    });
}

/// #578's phi-entry and numbered-value-order oracle: `llvm-as` rejects every
/// near miss and both readers refuse each at the gate; `llvm-as` accepts
/// every agreement and both readers accept each.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_rejects_phi_and_order_near_misses_and_both_readers_refuse_each() {
    with_tools(|t| phi_order::check(t, ir::ir_host(), ir::ir_host_dbg(), llvm));
}

/// #577's aimed-edit oracle: semantic edits per production of real
/// functions both readers take across x86-64 and RV32IM.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_judges_aimed_edits_of_each_production() {
    with_tools(aimed::check);
}
