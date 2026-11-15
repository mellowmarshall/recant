//! The RV32IM lifts on the three machines (#511): every function the
//! fixture crates' RV32IM IR lifts (`recant-lift-kernels/ir32`, each slice
//! at capacity 8) runs on the R-MIR interpreter, on core.bend's `exec`
//! (Bend 2) and, compiled by recant-backend, on the PISA-T emulator,
//! forward and backward, from 4 starts each. Each forward run must end in
//! the same store on the three machines, each backward run give the start
//! back, and the results (the result words and the data memory) must be
//! those of the host lift of the same function on the interpreter, which
//! the host tests hold equal to the workload's own function. The
//! workloads' `adler32` and `q16` modules (#536), the crate of
//! `deflate::length_index` (#539) and the arrays fixture's `huffman`
//! module (#540) are compiled now for both targets.
//! Run it with
//! `cargo test -p recant-lift --test target32_machines -- --ignored`.

#[path = "support/edit.rs"]
mod edit;
#[path = "support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants and near misses serve grammar.rs
mod grammar_ir;
#[path = "support/ir.rs"]
mod ir;
#[path = "support/target32_ir.rs"]
#[allow(dead_code)] // the near misses serve target32.rs
mod target32_ir;

use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{FUEL, Lifted, lift_with};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_syntax::corebend::{Exec, exec_all};
use recant_syntax::runs::Outcome;

/// What core.bend's runs of one function gave.
enum Bend {
    /// They ran: whether every outcome was the one wanted.
    Ran(bool),
    /// Bend 2 failed.
    Error(String),
}

impl Bend {
    /// What it gave, in words.
    fn text(&self) -> String {
        match self {
            Bend::Ran(true) => "every outcome wanted".into(),
            Bend::Ran(false) => "another outcome".into(),
            Bend::Error(e) => format!("error: {e}"),
        }
    }
}

/// The iteration budget of every run.
const BUDGET: u32 = 1 << 20;
/// The emulator's step limit.
const STEPS: u64 = 200_000_000;

/// `n` deterministic words (splitmix64 from `seed`) after edge words.
fn words(n: usize, seed: u64) -> Vec<u32> {
    let mut out = vec![0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
    let mut s = seed;
    while out.len() < n {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out.truncate(n);
    out
}

/// The lift of `sym` with each slice the lifter names at capacity 8.
fn lifted(ir: &str, sym: &str) -> Option<(Lifted, bool)> {
    let mut slices: Vec<String> = Vec::new();
    loop {
        let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
        let e = match lift_with(ir, sym, &caps) {
            Ok(l) => return Some((l, !slices.is_empty())),
            Err(e) => e.to_string(),
        };
        let named = e
            .split("a slice parameter `%")
            .nth(1)
            .and_then(|r| r.split_once("` of run-time length"))
            .map(|(n, _)| n.to_string())?;
        if slices.contains(&named) {
            return None;
        }
        slices.push(named);
    }
}

/// The start store of `l` from the words `w`: its integer inputs (below 9
/// when it has slices: a slice's length is at most its capacity), then for
/// a program with the data memory the arrays' words (cut to their access
/// width) and the tables.
fn start(l: &Lifted, w: &[u32], slices: bool) -> Vec<u32> {
    let mut w = w.iter().copied();
    let mut take = |s: bool| w.next().map(|x| if s { x % 9 } else { x }).unwrap_or(0);
    let Some(m) = &l.memory else {
        let args: Vec<u32> = (0..l.inputs.len()).map(|_| take(slices)).collect();
        return l.store(&args);
    };
    let n = l.inputs.len() - m.inputs.len();
    let args: Vec<u32> = (0..n).map(|_| take(slices)).collect();
    let mut s = m.store(l, &args);
    let mut mem = vec![0; m.msize() as usize];
    for a in m.memory.arrays.iter().filter(|a| a.init.is_none()) {
        let mask = if a.width >= 32 {
            u32::MAX
        } else {
            (1 << a.width) - 1
        };
        for k in 0..a.len() {
            mem[(a.base + k) as usize] = take(false) & mask;
        }
    }
    for (base, ws) in m.memory.tables() {
        mem[base as usize..][..ws.len()].copy_from_slice(ws);
    }
    s.extend(mem);
    s
}

/// What the run from `s` ends in: the result words and the data memory.
fn results(l: &Lifted, end: &[u32]) -> Vec<u32> {
    let vars = match &l.memory {
        Some(m) => m.module.vars.len(),
        None => l.module.vars.len(),
    };
    let mut out: Vec<u32> = l.outputs.iter().map(|&k| end[k]).collect();
    out.extend_from_slice(&end[vars.min(end.len())..]);
    out
}

/// The forward ends of `l` from `starts` on the interpreter and the
/// emulator, each backward run checked: `Err` names the first failure.
fn on_two(l: &Lifted, starts: &[Vec<u32>]) -> Result<Vec<Vec<u32>>, String> {
    let module = match &l.memory {
        Some(m) => &m.module,
        None => &l.module,
    };
    let c = recant_mir::wf::check(module).map_err(|e| format!("{e:?}"))?;
    let b = match &l.memory {
        Some(m) => recant_backend::compile_mem(&c, m.msize()),
        None => recant_backend::compile(&c),
    }
    .map_err(|e| format!("backend: {e:?}"))?;
    let mut ends = Vec::new();
    for s in starts {
        let end = run(&c, Dir::Forward, FUEL, BUDGET, s).map_err(|e| format!("interp: {e:?}"))?;
        let back = run(&c, Dir::Backward, FUEL, BUDGET, &end).map_err(|e| format!("{e:?}"))?;
        if &back != s {
            return Err("interp: backward does not give the start".into());
        }
        for (from, to, dir) in [(s, &end, EmuDir::Forward), (&end, s, EmuDir::Backward)] {
            match b.run(b.load(from, dir), STEPS) {
                EmuOutcome::Done(m) if &m == to => {}
                o => return Err(format!("emulator {dir:?}: {o:?}")),
            }
        }
        ends.push(end);
    }
    Ok(ends)
}

/// The core.bend runs of `l` from `starts` (forward, then backward from
/// its end) and backward from `ends`, with what each must give.
fn bend_runs(l: &Lifted, starts: &[Vec<u32>], ends: &[Vec<u32>]) -> (Vec<Exec>, Vec<Vec<Outcome>>) {
    let program = match &l.memory {
        Some(m) => &m.program,
        None => &l.program,
    };
    let t = recant_syntax::lower::lower(program).expect("core terms");
    let exec = |inverse, and_back, from: &[u32]| Exec {
        procs: t.procs.clone(),
        prog: t.prog.clone(),
        inverse,
        and_back,
        fuel: FUEL,
        budget: BUDGET,
        start: from.to_vec(),
        vars: t.vars,
    };
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (s, e) in starts.iter().zip(ends) {
        execs.push(exec(false, true, s));
        want.push(vec![Outcome::Ok(e.clone()), Outcome::Ok(s.clone())]);
        execs.push(exec(true, false, e));
        want.push(vec![Outcome::Ok(s.clone())]);
    }
    (execs, want)
}

/// The workloads' module `m` (`adler32`, `q16`) as a crate of its own,
/// compiled now for `target` (#536: its RV32IM IR is not committed).
fn workloads_module(m: &str, target: &str) -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
    let file = std::path::Path::new(root)
        .join(format!("{m}.rs"))
        .canonicalize()
        .expect("the module's file");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("machines-{m}-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmpdir");
    let src = dir.join("lib.rs");
    let text = format!("#![no_std]\n#[path = {file:?}]\npub mod {m};\n");
    std::fs::write(&src, text).expect("write wrapper");
    let ir = ir::compile_crate_for(src.to_str().expect("utf8"), "workloads", 0, target);
    std::fs::remove_dir_all(&dir).ok();
    ir
}

/// The workloads' modules that `deflate::length_index` needs, as a crate
/// of their own (`target32_ir::deflate_crate`, #539), compiled now for
/// `target`.
fn deflate_crate(target: &str) -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
    let src = std::path::Path::new(root)
        .canonicalize()
        .expect("the source");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("machines-deflate-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmpdir");
    let lib = dir.join("lib.rs");
    let text = target32_ir::deflate_crate(src.to_str().expect("utf8"));
    std::fs::write(&lib, text).expect("write the crate root");
    let ir = ir::compile_crate_for(lib.to_str().expect("utf8"), "workloads", 0, target);
    std::fs::remove_dir_all(&dir).ok();
    ir
}

/// The arrays fixture's `huffman` module as a crate of its own
/// (`target32_ir::huffman_crate`, #540), compiled now for `target`.
fn huffman_crate(target: &str) -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
    let src = std::path::Path::new(root)
        .canonicalize()
        .expect("the source");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("machines-huffman-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmpdir");
    let lib = dir.join("lib.rs");
    let text = target32_ir::huffman_crate(src.to_str().expect("utf8"));
    std::fs::write(&lib, text).expect("write the crate root");
    let ir = ir::compile_crate_for(lib.to_str().expect("utf8"), "arrays", 0, target);
    std::fs::remove_dir_all(&dir).ok();
    ir
}

/// The fixture crate `name`'s host IR (compiled now) and RV32IM IR
/// (committed), and the workloads' `adler32` and `q16` modules, the
/// crate of `deflate::length_index` (#539) and the arrays fixture's
/// `huffman` module (#540) on both (compiled now).
fn modules() -> Vec<(&'static str, String, String)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let src = |p: &str| format!("{root}/{p}");
    vec![
        (
            "workloads",
            workloads_module("adler32", recant_lift::llvm::HOST_TARGET),
            workloads_module("adler32", "riscv32im-unknown-none-elf"),
        ),
        (
            "workloads",
            workloads_module("q16", recant_lift::llvm::HOST_TARGET),
            workloads_module("q16", "riscv32im-unknown-none-elf"),
        ),
        (
            "workloads",
            deflate_crate(recant_lift::llvm::HOST_TARGET),
            deflate_crate("riscv32im-unknown-none-elf"),
        ),
        (
            "arrays",
            huffman_crate(recant_lift::llvm::HOST_TARGET),
            huffman_crate("riscv32im-unknown-none-elf"),
        ),
        (
            "kernels",
            ir::ir_host().to_string(),
            target32_ir::KERNELS32.into(),
        ),
        (
            "suite",
            ir::compile_crate_host(&src("recant-lift-suite/src/lib.rs"), "suite", 0),
            target32_ir::OTHERS32[0].1.into(),
        ),
        (
            "gaps",
            ir::compile_crate_host(&src("recant-lift-kernels/src/gaps.rs"), "gaps", 0),
            target32_ir::OTHERS32[1].1.into(),
        ),
        (
            "outputs",
            ir::compile_crate_host(&src("recant-lift-kernels/src/outputs.rs"), "outputs", 0),
            target32_ir::OTHERS32[2].1.into(),
        ),
    ]
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn rv32im_lifts_run_equal_on_the_three_machines() {
    let core = include_str!("../../../spec/core/core.bend");
    let (mut rows, mut fails) = (Vec::new(), Vec::new());
    for (name, host, rv32) in modules() {
        for (sym, small) in target32_ir::small_modules(&rv32) {
            // `TARGET32_ONLY`: run only the symbols holding one of its words
            let only = std::env::var("TARGET32_ONLY").unwrap_or_default();
            if !only.is_empty() && !only.split(',').any(|w| sym.contains(w)) {
                continue;
            }
            let Some((l, slices)) = lifted(&small, &sym) else {
                continue;
            };
            let all = words(4 * 64, sym.len() as u64);
            // a loop's count is an input: words below 16, as the host
            // tests run loops, keep each run inside its fuel and contract
            let small = !l.headers.is_empty() || !l.unrolled.is_empty();
            let all: Vec<u32> = all
                .iter()
                .map(|w| if small { w % 16 } else { *w })
                .collect();
            let starts: Vec<Vec<u32>> = all.chunks(64).map(|w| start(&l, w, slices)).collect();
            let two = on_two(&l, &starts);
            let twin = host
                .contains(&format!("@{sym}("))
                .then(|| lifted(&host, &sym))
                .flatten();
            let host_eq = match (&two, &twin) {
                (Ok(ends), Some((h, _))) => {
                    let hs: Vec<Vec<u32>> = all.chunks(64).map(|w| start(h, w, slices)).collect();
                    match on_two(h, &hs) {
                        Ok(hends) => Some(
                            ends.iter()
                                .zip(&hends)
                                .all(|(e, he)| results(&l, e) == results(h, he)),
                        ),
                        Err(_) => None,
                    }
                }
                _ => None,
            };
            // one Bend file per function; `corebend::source` writes a deep
            // term as several definitions, each within Bend 2's stack (#534)
            let bend = two.as_ref().ok().map(|ends| {
                let (e, w) = bend_runs(&l, &starts, ends);
                match exec_all(core, &e, "recant-lift-target32") {
                    Ok(g) => Bend::Ran(g == w),
                    Err(m) => Bend::Error(m),
                }
            });
            rows.push((format!("{name} {sym}"), two.map(|_| ()), host_eq, bend));
        }
    }
    for (what, two, host_eq, bend) in &rows {
        let b = bend.as_ref().map_or("not run".to_string(), Bend::text);
        println!("{what}\tinterp+emulator {two:?}\thost {host_eq:?}\tcore.bend {b}");
        let ran = matches!(bend, Some(Bend::Ran(true)));
        if two.is_err() || *host_eq == Some(false) || !ran {
            fails.push(what.clone());
        }
    }
    let twins = rows.iter().filter(|r| r.2.is_some()).count();
    println!(
        "{} lifts; {twins} compared with the host lift; failures {fails:?}",
        rows.len()
    );
    // every lift ran on core.bend (#534: `gcd_euclid` and `modexp16` too);
    // #536: the suite's two `adler32` lifts, the workloads' `adler32`
    // module (two lifts), the kernels' `wrap_angle` and the workloads'
    // `q16` module (`wrap_angle`) added to #534's 110; #539: the
    // workloads' `deflate::length_index` (its crate's one RV32IM lift);
    // #540: `huffman::count_lengths`, the workloads' copy (in the crate of
    // `length_index`) and the arrays fixture's (its module's one lift)
    if std::env::var("TARGET32_ONLY")
        .unwrap_or_default()
        .is_empty()
    {
        assert_eq!(rows.len(), 119);
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The host lifts of the two programs whose core terms are past Bend 2's
/// stack as one definition (#534: `gcd_euclid`, 1,057,290 bytes of terms
/// at depth 6,262; `modexp16`, 1,509,506 bytes at depth 4,763): each runs
/// equal on the interpreter, the emulator and core.bend's `exec`, both
/// ways, from 4 starts.
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn host_gcd_euclid_and_modexp16_run_equal_on_the_three_machines() {
    let core = include_str!("../../../spec/core/core.bend");
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let suite_host =
        ir::compile_crate_host(&format!("{root}/recant-lift-suite/src/lib.rs"), "suite", 0);
    for (sym, _) in target32_ir::small_modules(target32_ir::OTHERS32[0].1) {
        if !sym.contains("10gcd_euclid") && !sym.contains("8modexp16") {
            continue;
        }
        let (h, slices) = lifted(&suite_host, &sym).expect("host lifts");
        let all = words(4 * 64, sym.len() as u64);
        let small = !h.headers.is_empty() || !h.unrolled.is_empty();
        let all: Vec<u32> = all
            .iter()
            .map(|w| if small { w % 16 } else { *w })
            .collect();
        let starts: Vec<Vec<u32>> = all.chunks(64).map(|w| start(&h, w, slices)).collect();
        let ends = on_two(&h, &starts).expect("host interp+emulator");
        let (e, w) = bend_runs(&h, &starts, &ends);
        let got = exec_all(core, &e, "recant-lift-target32-host").expect("core.bend runs");
        assert_eq!(got, w, "host {sym}");
    }
}

/// The term of the definition `entry` of the Bend file `src` with every
/// call `name()` of a definition of the file replaced by that definition's
/// term, and the largest bracket depth of any one definition: what
/// `corebend::source` wrote, read back without Bend 2.
fn unfold_def(src: &str, entry: &str) -> (String, usize) {
    let mut defs = std::collections::HashMap::new();
    let mut max_depth = 0usize;
    let mut lines = src.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("def ")
            && let Some((name, _)) = rest.split_once("() -> ")
            && let Some(body) = lines.next()
        {
            let body = body.trim();
            let mut d = 0usize;
            for b in body.bytes() {
                if b == b'{' || b == b'(' {
                    d += 1;
                    max_depth = max_depth.max(d);
                } else if b == b'}' || b == b')' {
                    d -= 1;
                }
            }
            defs.insert(name.to_string(), body.to_string());
        }
    }
    let mut out = defs.get(entry).expect("entry def").clone();
    loop {
        let mut next = String::with_capacity(out.len());
        let mut changed = false;
        let bytes = out.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' {
                let s = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &out[s..i];
                if i + 1 < bytes.len()
                    && bytes[i] == b'('
                    && bytes[i + 1] == b')'
                    && let Some(body) = defs.get(word)
                {
                    next.push_str(body);
                    i += 2;
                    changed = true;
                    continue;
                }
                next.push_str(word);
            } else {
                next.push(bytes[i] as char);
                i += 1;
            }
        }
        out = next;
        if !changed {
            break;
        }
    }
    (out, max_depth)
}

/// The Bend file of the RV32IM lifts of `gcd_euclid` and `modexp16`
/// (#534): each term is written as several definitions, none deeper than
/// 1,500, and with the definitions put back the text is the lowering's own,
/// byte for byte. The small `gcd` is written as one definition, as before.
#[test]
fn deep_split_preserves_lifted_core_terms() {
    let suite_rv32 = target32_ir::OTHERS32[0].1;
    let mut checked = 0;
    for (sym, small) in target32_ir::small_modules(suite_rv32) {
        let is_deep = sym.contains("10gcd_euclid") || sym.contains("8modexp16");
        let is_small = sym.ends_with("3gcd");
        if !is_deep && !is_small {
            continue;
        }
        let (l, _) = lifted(&small, &sym).expect("lifts");
        let t = recant_syntax::lower::lower(&l.program).expect("core terms");
        let exec = Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse: false,
            and_back: false,
            fuel: FUEL,
            budget: BUDGET,
            start: vec![],
            vars: t.vars,
        };
        let src = recant_syntax::corebend::source("", &[exec]);
        if is_small {
            assert!(!src.contains("def c0_0()"), "{sym} should not split");
        } else {
            assert!(src.contains("def c0_0()"), "{sym} should split");
        }
        let (unfolded_prog, max_depth) = unfold_def(&src, "c0");
        let (unfolded_procs, _) = unfold_def(&src, "ps0");
        assert!(max_depth <= 1500, "{sym}: max_depth {max_depth} > 1500");
        assert_eq!(unfolded_prog, t.prog, "{sym}: unfolded prog differs");
        assert_eq!(unfolded_procs, t.procs, "{sym}: unfolded procs differs");
        checked += 1;
    }
    assert_eq!(checked, 3);
}
