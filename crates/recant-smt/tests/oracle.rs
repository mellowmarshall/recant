//! The metamorphic oracle (#509's third review, kept by #516), opt-in: it
//! needs rustc's own LLVM (`llvm-as`, `llvm-dis` 23.1.1 of the pinned
//! toolchain's `llvm-tools`, which CI hosts do not install) and skips with
//! a message when they are absent. It mutates the kernels fixture's IR
//! (rustc's) with a fixed seed (`oracle/plans.rs`: joins, splits, glue,
//! re-spelled numbered names, single-token edits of the module lines the
//! taken functions depend on and of four kernels' body lines), adds the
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

#[path = "oracle/aimed.rs"]
mod aimed;
#[path = "oracle/canon.rs"]
mod canon;
#[path = "../../recant-lift/tests/support/edit.rs"]
mod edit;
#[path = "../../recant-lift/tests/support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants and near misses serve grammar.rs
mod grammar_ir;
#[path = "../../recant-lift/tests/support/ir.rs"]
mod ir;
#[path = "../../recant-lift/tests/support/names_ir.rs"]
#[allow(dead_code)]
mod names_ir;
#[path = "oracle/phi_order.rs"]
mod phi_order;
#[path = "../../recant-lift/tests/support/phi_order_ir.rs"]
mod phi_order_ir;
#[path = "oracle/plans.rs"]
mod plans;
#[path = "oracle/swaps.rs"]
mod swaps;
#[path = "../../recant-lift/tests/support/target32_ir.rs"]
#[allow(dead_code)] // the other crates' IR serves target32.rs
mod target32_ir;
#[path = "../../recant-lift/tests/support/token_ir.rs"]
mod token_ir;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

/// rustc's `llvm-as` and `llvm-dis`, if the toolchain has them.
fn tools() -> Option<(PathBuf, PathBuf)> {
    let out = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .ok()?;
    let lib = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    let bin = lib.with_file_name("bin");
    let (a, d) = (bin.join("llvm-as"), bin.join("llvm-dis"));
    (a.exists() && d.exists()).then_some((a, d))
}

/// LLVM's printing of `text` (`llvm-as`, then `llvm-dis`), or `None` when
/// LLVM rejects it.
fn llvm(tools: &(PathBuf, PathBuf), text: &str, tag: &str) -> Option<String> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let (ll, bc) = (
        dir.join(format!("oracle-{tag}.ll")),
        dir.join(format!("oracle-{tag}.bc")),
    );
    std::fs::write(&ll, text).expect("the module file");
    let ok = Command::new(&tools.0)
        .arg(&ll)
        .arg("-o")
        .arg(&bc)
        .output()
        .expect("llvm-as runs");
    if !ok.status.success() {
        return None;
    }
    let dis = Command::new(&tools.1)
        .arg(&bc)
        .args(["-o", "-"])
        .output()
        .expect("llvm-dis runs");
    Some(String::from_utf8_lossy(&dis.stdout).into_owned())
}

/// A reading with its byte spans and line-derived copy names dropped (an
/// edit above a function moves them), or `R` (refused) or `P` (panic).
fn reading(r: std::thread::Result<Result<String, String>>) -> String {
    match r {
        Err(_) => "P".to_string(),
        Ok(Err(_)) => "R".to_string(),
        Ok(Ok(t)) => {
            let mut out = String::new();
            let mut rest = t.as_str();
            while let Some(at) = rest.find(['S', 'm']) {
                out.push_str(&rest[..at]);
                rest = &rest[at..];
                if let Some(r) = rest.strip_prefix("Span { start: ") {
                    rest = r.find(" }").map_or("", |e| &r[e + 2..]);
                    out.push_str("Span");
                } else if let Some(r) = rest
                    .strip_prefix("memcpy.")
                    .or_else(|| rest.strip_prefix("memcpy_"))
                {
                    rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
                    out.push_str("memcpy.#");
                } else {
                    out.push_str(&rest[..1]);
                    rest = &rest[1..];
                }
            }
            out + rest
        }
    }
}

/// A lift as the oracle compares it: its program, module, data memory
/// (the table bytes a lift reads: #516's review, without it a table byte
/// changed hashed alike), inputs, outputs and panics. The base reading
/// and every mutant's are this one text (#566: since #565 the base held
/// the module's `main` alone, so every mutant both readers read was
/// "another reading").
fn lifted(l: &recant_lift::Lifted) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        l.program, l.module, l.memory, l.inputs, l.outputs, l.panics
    )
}

/// Both readers' readings of `sym` in `text`.
fn read(text: &str, sym: &str, caps: &[(&str, u32)]) -> (String, String) {
    let lift = std::panic::catch_unwind(|| {
        recant_lift::lift_with(text, sym, caps)
            .map(|l| lifted(&l))
            .map_err(|e| e.to_string())
    });
    let check = std::panic::catch_unwind(|| {
        recant_smt::llvm_ir::read_with(text, sym, caps).map(|f| format!("{f:?}"))
    });
    (reading(lift), reading(check))
}

/// A function both readers take: its symbol, slice capacities, line range,
/// both readings and LLVM's projections (one per [`canon::NORMS`] level).
struct Taken {
    sym: String,
    caps: Vec<(String, u32)>,
    lines: (usize, usize),
    read: (String, String),
    proj: Vec<Option<String>>,
}

/// The functions both readers take in `text`, with what they read.
fn read_gated(
    lift_gated: &recant_lift::Gated<'_>,
    smt_gated: &recant_smt::llvm_ir::Gated<'_>,
    sym: &str,
    caps: &[(&str, u32)],
) -> (String, String) {
    let lift = reading(std::panic::catch_unwind(|| {
        recant_lift::lift_with_gated(lift_gated, sym, caps)
            .map(|l| lifted(&l))
            .map_err(|e| e.to_string())
    }));
    let checker = reading(std::panic::catch_unwind(|| {
        recant_smt::llvm_ir::read_with_gated(smt_gated, sym, caps).map(|f| format!("{f:?}"))
    }));
    (lift, checker)
}

fn taken(text: &str, lines: &[&str], dis: &canon::Module) -> Vec<Taken> {
    let Ok(lift_gated) = recant_lift::gate(text) else {
        return Vec::new();
    };
    let Ok(smt_gated) = recant_smt::llvm_ir::gate(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, l) in lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("define "))
    {
        let end = k + lines[k..].iter().position(|x| *x == "}").expect("the end");
        let sym = &l[l.find(" @").expect("@") + 2..];
        let sym = sym[..sym.find('(').expect("(")].to_string();
        let mut caps: Vec<(String, u32)> = Vec::new();
        if let Err(e) = recant_lift::lift_gated(&lift_gated, &sym) {
            let e = e.to_string();
            if let Some(n) = e
                .split("a slice parameter `%")
                .nth(1)
                .and_then(|r| r.split('`').next())
            {
                caps.push((n.to_string(), 8));
            }
        }
        let c: Vec<(&str, u32)> = caps.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        let r = read_gated(&lift_gated, &smt_gated, &sym, &c);
        if r.0.len() > 1 && r.1.len() > 1 {
            let at = format!("@{sym}");
            let proj = (0..=canon::NORMS.len())
                .map(|n| canon::project(dis, &at, n))
                .collect();
            out.push(Taken {
                sym,
                caps,
                lines: (k, end),
                read: r,
                proj,
            });
        }
    }
    out
}

/// The module lines the taken functions depend on: the target lines and
/// each line that defines a global, a `declare`, a group or a metadata
/// node that one of their lines names.
fn deps(lines: &[&str], taken: &[Taken]) -> Vec<usize> {
    let mut names: Vec<String> = Vec::new();
    for t in taken {
        for l in &lines[t.lines.0..=t.lines.1] {
            for w in l.split([' ', '(', ')', ',', '[', ']', '{', '}']) {
                if w.len() > 1 && w.starts_with(['@', '#', '!']) {
                    names.push(w.to_string());
                }
            }
        }
    }
    let defines = |l: &str| {
        let head = l.strip_prefix("attributes ").unwrap_or(l);
        let head = head.find(" @").map_or(head, |a| &head[a + 1..]);
        names
            .iter()
            .any(|n| head.starts_with(&format!("{n} ")) || head.starts_with(&format!("{n}(")))
    };
    (0..lines.len())
        .filter(|&k| {
            !lines[k].starts_with(' ')
                && (lines[k].starts_with("target ")
                    || (!lines[k].starts_with("define ") && defines(lines[k])))
        })
        .collect()
}

#[derive(Default)]
struct Tally {
    counts: BTreeMap<String, usize>,
    failures: Vec<String>,
}

/// One mutant's verdicts, into `tally`.
fn judge(
    tools: &(PathBuf, PathBuf),
    base: &[Taken],
    what: &str,
    text: &str,
    tag: &str,
    tally: &Mutex<Tally>,
) {
    let dis = llvm(tools, text, tag);
    let reads: Vec<(String, String)> = base
        .iter()
        .map(|t| {
            read(
                text,
                &t.sym,
                &t.caps
                    .iter()
                    .map(|(n, k)| (n.as_str(), *k))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    let mut rows: Vec<(String, Option<String>)> = vec![("mutants".to_string(), None)];
    let accepted = reads.iter().any(|(l, c)| l.len() > 1 || c.len() > 1);
    let Some(dis) = dis else {
        rows.push(("LLVM rejects".to_string(), None));
        for (t, (l, c)) in base.iter().zip(&reads) {
            if l == "P" || c == "P" {
                rows.push((
                    "panic".to_string(),
                    Some(format!("{what}: {} panics", t.sym)),
                ));
            }
        }
        return note(tally, rows);
    };
    rows.push(("LLVM reads".to_string(), None));
    let m = canon::parse(&dis);
    if accepted {
        let (want, got) = (canon::structure(&canon::parse(text)), canon::structure(&m));
        if let Some((k, v)) = got
            .iter()
            .find(|(k, v)| want.get(*k) != Some(*v))
            .or_else(|| want.iter().find(|(k, _)| !got.contains_key(*k)))
        {
            rows.push((
                "STRUCTURE".to_string(),
                Some(format!(
                    "{what}: LLVM's `{k}` is `{v}`, the text's `{:?}`",
                    want.get(k)
                )),
            ));
        }
    }
    for (t, (l, c)) in base.iter().zip(&reads) {
        let same = canon::project(&m, &format!("@{}", t.sym), 0) == t.proj[0];
        let (lr, cr) = (l.len() > 1, c.len() > 1);
        let row = match () {
            _ if l == "P" || c == "P" => ("panic", true),
            _ if lr != cr => ("one reader (B)", true),
            _ if !lr => ("both refuse", false),
            _ if same && (l != &t.read.0 || c != &t.read.1) => {
                ("same meaning, another reading", true)
            }
            _ if same => ("same meaning, same reading", false),
            _ if l != &t.read.0 || c != &t.read.1 => ("another meaning, another reading", false),
            _ => {
                let kind = (1..=canon::NORMS.len())
                    .find(|&n| canon::project(&m, &format!("@{}", t.sym), n) == t.proj[n]);
                match kind {
                    Some(n) => {
                        rows.push((
                            format!("another meaning, same reading: {}", canon::NORMS[n - 1]),
                            None,
                        ));
                        continue;
                    }
                    None => (
                        "another meaning, same reading: of a kind a reader reads",
                        true,
                    ),
                }
            }
        };
        rows.push((
            row.0.to_string(),
            row.1.then(|| format!("{what}: {}: {}", t.sym, row.0)),
        ));
    }
    note(tally, rows);
}

fn note(tally: &Mutex<Tally>, rows: Vec<(String, Option<String>)>) {
    let mut t = tally.lock().expect("the tally");
    for (k, f) in rows {
        *t.counts.entry(k).or_default() += 1;
        t.failures.extend(f);
    }
}

#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_and_both_readers_agree_on_mutated_modules() {
    let text = ir::ir_host();
    let near = token_ir::near_misses(text).into_iter();
    agree(text, near.map(|nm| (nm.what.to_string(), nm.ir)).collect());
}

/// The same on the kernels fixture's RV32IM module (#511), with RV32IM's
/// near misses (`target32_ir`): LLVM reads `riscv32` IR, and both readers
/// agree with it by the same verdicts.
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_and_both_readers_agree_on_mutated_rv32im_modules() {
    let near = target32_ir::near_misses32().into_iter();
    let near = near.map(|nm| (nm.what.to_string(), nm.ir)).collect();
    agree(target32_ir::KERNELS32, near);
}

/// The name table against LLVM (#566, `oracle/swaps.rs`): on both
/// targets, `llvm-as` accepts every real module as rustc wrote it, and
/// rejects every swap of two values of different types in each line of
/// every real function both readers take (2,180 swaps of 136 functions on
/// x86-64, 2,695 of 141 on RV32IM); both readers refuse each at the gate.
/// `ORACLE_WORKERS` (4) threads.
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

/// The oracle on module `text` (the kernels fixture, rustc's), its near
/// misses `near` (what, text) first, then the planned mutants.
fn agree(text: &str, near: Vec<(String, String)>) {
    with_tools(|tools| agree_with(tools, text, near));
}

fn agree_with(tools: &(PathBuf, PathBuf), text: &str, near: Vec<(String, String)>) {
    let env = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (total, seed, workers) = (
        env("ORACLE_MUTANTS", 2000) as usize,
        env("ORACLE_SEED", 516),
        env("ORACLE_WORKERS", 4) as usize,
    );
    let lines: Vec<&str> = text.split('\n').collect();
    let dis = llvm(tools, text, "base").expect("LLVM reads rustc's IR");
    let m = canon::parse(&dis);
    let (want, got) = (canon::structure(&canon::parse(text)), canon::structure(&m));
    let differ: Vec<_> = got
        .iter()
        .filter(|(k, v)| want.get(*k) != Some(*v))
        .take(5)
        .collect();
    assert!(
        differ.is_empty() && want.len() == got.len(),
        "LLVM's structure is not the text's: {differ:?}"
    );
    let base = taken(text, &lines, &m);
    assert!(
        base.len() >= 30,
        "{} functions both readers take",
        base.len()
    );
    let deps = deps(&lines, &base);
    let focus: Vec<(usize, usize)> = base
        .iter()
        .filter(|t| {
            [
                "12update_block",
                "13quarter_round",
                "13initial_state",
                "5crc328checksum",
            ]
            .iter()
            .any(|f| t.sym.contains(f))
        })
        .map(|t| t.lines)
        .collect();
    let spans: Vec<(usize, usize)> = base.iter().map(|t| t.lines).collect();
    let mutants = plans::plan(&lines, &spans, &deps, &focus, seed, total);
    let mut texts = near;
    texts.extend(mutants.iter().enumerate().map(|(k, mu)| {
        (
            format!("#{k} {} at line {}", mu.kind, mu.at + 1),
            mu.apply(&lines),
        )
    }));
    // the readers' panics are counted, not printed
    std::panic::set_hook(Box::new(|_| {}));
    let tally = Mutex::new(Tally::default());
    let next = Mutex::new(0usize);
    std::thread::scope(|s| {
        for w in 0..workers.clamp(1, 6) {
            let (tools, base, texts, tally, next) = (tools, &base, &texts, &tally, &next);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let k = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some((what, t)) = texts.get(k) else { break };
                    judge(
                        tools,
                        base,
                        what,
                        t,
                        &format!("{}-{w}", std::process::id()),
                        tally,
                    );
                }
            }));
        }
    });
    drop(std::panic::take_hook());
    let t = tally.into_inner().expect("the tally");
    println!(
        "{} functions taken, {} module lines they depend on, {} mutants",
        base.len(),
        deps.len(),
        texts.len()
    );
    for (k, v) in &t.counts {
        println!("{v:>8}  {k}");
    }
    for f in t.failures.iter().take(40) {
        println!("FAIL {f}");
    }
    assert!(
        t.failures.is_empty(),
        "{} failures (the first above)",
        t.failures.len()
    );
    table_byte(tools, &base, text);
}

/// The review's r7_byte0: byte 0 of `crc32::TABLE` changed from 0 to 1.
/// Each function whose meaning LLVM changes must be read otherwise by both
/// readers ("another meaning, another reading"): the lifter's reading holds
/// its data memory, the checker's its table words.
fn table_byte(tools: &(PathBuf, PathBuf), base: &[Taken], text: &str) {
    let head = "@_RNvNtCshq2QdMHpX5K_7kernels5crc325TABLE = ";
    let r7: String = text
        .split('\n')
        .map(|l| match l.starts_with(head) {
            true => l.replacen("c\"\\00", "c\"\\01", 1),
            false => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(r7, text, "the table line");
    let m = canon::parse(&llvm(tools, &r7, "r7").expect("LLVM reads r7_byte0"));
    let mut changed = 0;
    for t in base {
        if canon::project(&m, &format!("@{}", t.sym), 0) == t.proj[0] {
            continue;
        }
        changed += 1;
        let c: Vec<(&str, u32)> = t.caps.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        let (l, k) = read(&r7, &t.sym, &c);
        let follows = |now: &str, was: &str| now.len() > 1 && now != was;
        assert!(
            follows(&l, &t.read.0) && follows(&k, &t.read.1),
            "r7_byte0: {} is not read otherwise by both readers",
            t.sym
        );
    }
    println!(
        "r7_byte0: {changed} functions of another meaning, each read otherwise by both readers"
    );
    assert!(changed > 0, "r7_byte0 changes a function's meaning");
}

/// #578's phi-entry and numbered-value-order oracle: `llvm-as` rejects every
/// near miss and both readers refuse each at the gate; `llvm-as` accepts
/// every agreement and both readers accept each.
fn with_tools(f: impl FnOnce(&(PathBuf, PathBuf))) {
    match tools() {
        Some(t) => f(&t),
        None => println!(
            "skipped: no llvm-as and llvm-dis beside rustc's target-libdir (rustup component add llvm-tools)"
        ),
    }
}

#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_rejects_phi_and_order_near_misses_and_both_readers_refuse_each() {
    with_tools(|t| phi_order::check(t, ir::ir_host(), ir::ir_host_dbg(), llvm));
}

/// #577's aimed-edit oracle: semantic edits per production of real
/// functions both readers take across x86-64 and RV32IM.
#[test]
#[ignore = "needs rustc's llvm-tools (rustup component add llvm-tools)"]
fn opt_in_rustc_llvm_judges_aimed_edits_of_each_production() {
    with_tools(aimed::check);
}
