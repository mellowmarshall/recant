//! A block's count (`recant_backend::emitted::Emitted::len` and `labels`,
//! issue #185) against the assembler: on every block of every target of
//! the language examples and of programs with far forms and spilled
//! slots, under the registers and a spilled layout, with no far labels
//! and with every label far, the count is the extent of the block's text
//! (`recant_emu::asm::extent`), and a counting emitter gives what a
//! writing one gives, without the text.

use recant_backend::Target;
use recant_backend::emitted::Emitted;
use recant_backend::far::Far;
use recant_backend::flow::{Graph, ProcCode};
use recant_backend::long::NONE;
use recant_backend::regs::Layout;
use recant_emu::asm::extent;
use recant_mir::ir::{Dir, Module};
use recant_mir::lower::lower;
use std::path::PathBuf;

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// The language examples, and a branch around a long block (its pairs
/// out of reach: far forms) with a product that spills temporaries.
fn programs_with(step: usize, dense: bool) -> Vec<(String, Module)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("spec/lang/examples exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    paths.sort();
    let mut out: Vec<(String, Module)> = paths
        .iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i + 1 == paths.len() || i % step == 0)
        .map(|(_, p)| {
            let src = std::fs::read_to_string(p).expect("readable");
            (p.display().to_string(), module(&src))
        })
        .collect();
    let fill = if dense {
        let line = "v1 ^= ((v0 ^ 1) + (v0 ^ 2) + (v0 ^ 3) + (v0 ^ 4) + (v0 ^ 5) + (v0 ^ 6) + (v0 ^ 7) + (v0 ^ 8)) * 0";
        vec![line; 1_100].join(";\n  ")
    } else {
        vec!["v1 += 1"; 33_000].join(";\n  ")
    };
    let vars: Vec<String> = (0..27).map(|i| format!("v{i}")).collect();
    out.push((
        "far and spilled".into(),
        module(&format!(
            "{}\nprocedure main\n  v2 += v3 * v4 * v5 * v6 * v7 * v8;\n  if v0 == 0 then\n  {fill}\n  else v1 += 7 fi v0 == 0\n",
            vars.join(" ")
        )),
    ));
    out
}

/// The targets of `m`: `main` and each procedure in both directions.
fn targets(m: &Module) -> Vec<Target> {
    let procs =
        (0..m.procs.len()).flat_map(|i| [Dir::Forward, Dir::Backward].map(|d| Target::Proc(i, d)));
    std::iter::once(Target::Main).chain(procs).collect()
}

/// Block `k`'s count against its text's extent, and the counting
/// emitter's block against `e`, the writing emitter's.
fn agrees(what: &str, e: &Emitted, c: &Emitted, t: Target) {
    let (labels, len) = extent(&e.text).unwrap_or_else(|x| panic!("{what}: {x}"));
    assert_eq!(e.len, len, "{what}: instructions");
    let mut rest = e.text.as_str();
    for step in &e.steps {
        let label = step.target.step(step.block, step.at);
        let (_, body) = rest
            .split_once(&format!("{label}:\n"))
            .unwrap_or_else(|| panic!("{what}: missing step {label}"));
        rest = body
            .strip_prefix(&recant_backend::op::lines(&step.insts))
            .unwrap_or_else(|| panic!("{what}: rule text disagrees at {label}"));
    }
    for (l, at) in &e.labels {
        assert_eq!(labels.get(l), Some(at), "{what}: label {l}");
    }
    // every label a pair or an offset names, where the block defines it
    let pairs = e.shorts.iter().chain(&e.links).flat_map(|(a, b)| [a, b]);
    for l in pairs.cloned().chain([t.entry(), t.exit()]) {
        if let Some(at) = labels.get(&l) {
            assert!(
                e.labels.contains(&(l.clone(), *at)),
                "{what}: {l} not counted"
            );
        }
    }
    assert!(
        c.text.is_empty() && c.steps.is_empty() && c.flows.is_empty(),
        "{what}: written"
    );
    assert_eq!((c.len, &c.labels), (e.len, &e.labels), "{what}: counted");
    assert_eq!(
        (&c.shorts, &c.links, c.slots),
        (&e.shorts, &e.links, e.slots),
        "{what}"
    );
    assert_eq!(c.reads, e.reads, "{what}: reads");
}

fn check_block_counts(progs: Vec<(String, Module)>, min_blocks: usize) {
    let mut blocks = 0;
    for (name, m) in progs {
        let n = m.vars.len();
        let layouts = [Layout::registers(n), Layout::spilled(n, 8)];
        for t in targets(&m) {
            let Some(code) = t.code(&m) else { continue };
            let graph = Graph::of(&code, false);
            for layout in layouts.iter().flatten() {
                // the far labels: none, then every label of a near pair
                let none = Far::new();
                let mut every = Far::new();
                let mut pc = ProcCode::new(&code, t, *layout, (&none, NONE));
                for k in 0..graph.order().len() {
                    if let Ok(e) = pc.block(k) {
                        every.extend(e.shorts.into_iter().map(|(s, _)| s));
                    }
                }
                for far in [&none, &every] {
                    let mut w = ProcCode::new(&code, t, *layout, (far, NONE));
                    let mut c = ProcCode::counting(&code, &graph, t, *layout, (far, NONE));
                    for k in 0..graph.order().len() {
                        let what = format!("{name} {t:?} {layout:?} far {} block {k}", far.len());
                        match (w.block(k), c.block(k)) {
                            (Ok(e), Ok(c)) => {
                                agrees(&what, &e, &c, t);
                                blocks += 1;
                            }
                            (Err(a), Err(b)) => assert_eq!(a, b, "{what}"),
                            (a, b) => panic!("{what}: {:?} against {:?}", a.err(), b.err()),
                        }
                    }
                }
            }
        }
    }
    assert!(blocks > min_blocks, "{blocks} blocks");
}

#[test]
fn a_block_count_is_its_texts_extent_sample() {
    check_block_counts(programs_with(6, true), 20);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_block_count_is_its_texts_extent() {
    let _budget = recant_meter_budgets::budget!();
    check_block_counts(programs_with(1, false), 100);
}
