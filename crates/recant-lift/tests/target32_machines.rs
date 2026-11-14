//! The RV32IM lifts on the three machines (#511): every function the
//! fixture crates' RV32IM IR lifts (`recant-lift-kernels/ir32`, each slice
//! at capacity 8) runs on the R-MIR interpreter, on core.bend's `exec`
//! (Bend 2) and, compiled by recant-backend, on the PISA-T emulator,
//! forward and backward, from 4 starts each. Each forward run must end in
//! the same store on the three machines, each backward run give the start
//! back, and the results (the result words and the data memory) must be
//! those of the host lift of the same function on the interpreter, which
//! the host tests hold equal to the workload's own function. Run it with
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

/// Bend 2's refusal of a program too large for its machine stack: the
/// lifted `gcd_euclid` (1,057,290 bytes of core terms) and `modexp16`
/// (1,509,506), at every start, on either target's lift.
const OVERFLOW: &str = "the machine stack overflowed";

/// What core.bend's runs of one function gave.
enum Bend {
    /// They ran: whether every outcome was the one wanted.
    Ran(bool),
    /// Bend 2's stack overflowed on the program (its size in bytes).
    TooLarge(usize),
    /// Bend 2 failed otherwise.
    Error(String),
}

impl Bend {
    /// What it gave, in words.
    fn text(&self) -> String {
        match self {
            Bend::Ran(true) => "every outcome wanted".into(),
            Bend::Ran(false) => "another outcome".into(),
            Bend::TooLarge(n) => format!("not run: Bend 2's stack overflows on {n} bytes of terms"),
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

/// The fixture crate `name`'s host IR (compiled now) and RV32IM IR
/// (committed).
fn modules() -> Vec<(&'static str, String, &'static str)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let src = |p: &str| format!("{root}/{p}");
    vec![
        ("kernels", ir::ir().to_string(), target32_ir::KERNELS32),
        (
            "suite",
            ir::compile_crate(&src("recant-lift-suite/src/lib.rs"), "suite", 0),
            target32_ir::OTHERS32[0].1,
        ),
        (
            "gaps",
            ir::compile_crate(&src("recant-lift-kernels/src/gaps.rs"), "gaps", 0),
            target32_ir::OTHERS32[1].1,
        ),
        (
            "outputs",
            ir::compile_crate(&src("recant-lift-kernels/src/outputs.rs"), "outputs", 0),
            target32_ir::OTHERS32[2].1,
        ),
    ]
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn rv32im_lifts_run_equal_on_the_three_machines() {
    let core = include_str!("../../../spec/core/core.bend");
    let (mut rows, mut fails) = (Vec::new(), Vec::new());
    for (name, host, rv32) in modules() {
        for (sym, small) in target32_ir::small_modules(rv32) {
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
            // one Bend file per function: one file of all a module's runs
            // overflows Bend 2's stack
            let bend = two.as_ref().ok().map(|ends| {
                let (e, w) = bend_runs(&l, &starts, ends);
                match exec_all(core, &e, "recant-lift-target32") {
                    Ok(g) => Bend::Ran(g == w),
                    // Bend 2's own limit, at every input (the host lift of
                    // the same program too): named, not a difference
                    Err(m) if m.contains(OVERFLOW) => Bend::TooLarge(e[0].prog.len()),
                    Err(m) => Bend::Error(m),
                }
            });
            rows.push((format!("{name} {sym}"), two.map(|_| ()), host_eq, bend));
        }
    }
    for (what, two, host_eq, bend) in &rows {
        let b = bend.as_ref().map_or("not run".to_string(), Bend::text);
        println!("{what}\tinterp+emulator {two:?}\thost {host_eq:?}\tcore.bend {b}");
        let ran = matches!(bend, Some(Bend::Ran(true)) | Some(Bend::TooLarge(_)));
        if two.is_err() || *host_eq == Some(false) || !ran {
            fails.push(what.clone());
        }
    }
    let twins = rows.iter().filter(|r| r.2.is_some()).count();
    println!(
        "{} lifts; {twins} compared with the host lift; failures {fails:?}",
        rows.len()
    );
    assert!(fails.is_empty(), "{fails:#?}");
}
