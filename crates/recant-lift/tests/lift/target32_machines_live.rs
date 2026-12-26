use crate::ir;
use crate::target32_ir;
use crate::target32_machines::{BUDGET, lifted};

use recant_ast::corebend::{Exec, exec_all};
use recant_ast::runs::Outcome;
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{FUEL, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;

enum Bend {
    Ran(bool),
    Error(String),
}

impl Bend {
    fn text(&self) -> String {
        match self {
            Bend::Ran(true) => "every outcome wanted".into(),
            Bend::Ran(false) => "another outcome".into(),
            Bend::Error(e) => format!("error: {e}"),
        }
    }
}

const STEPS: u64 = 200_000_000;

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

fn results(l: &Lifted, end: &[u32]) -> Vec<u32> {
    let vars = match &l.memory {
        Some(m) => m.module.vars.len(),
        None => l.module.vars.len(),
    };
    let mut out: Vec<u32> = l.outputs.iter().map(|&k| end[k]).collect();
    out.extend_from_slice(&end[vars.min(end.len())..]);
    out
}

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

fn bend_runs(l: &Lifted, starts: &[Vec<u32>], ends: &[Vec<u32>]) -> (Vec<Exec>, Vec<Vec<Outcome>>) {
    let program = match &l.memory {
        Some(m) => &m.program,
        None => &l.program,
    };
    let t = recant_ast::lower::lower(program).expect("core terms");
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
    let core = include_str!("../../../../spec/core/core.bend");
    let (mut rows, mut fails) = (Vec::new(), Vec::new());
    for (name, host, rv32) in modules() {
        for (sym, small) in target32_ir::small_modules(&rv32) {
            let only = std::env::var("TARGET32_ONLY").unwrap_or_default();
            if !only.is_empty() && !only.split(',').any(|w| sym.contains(w)) {
                continue;
            }
            let Some((l, slices)) = lifted(&small, &sym) else {
                continue;
            };
            let all = words(4 * 64, sym.len() as u64);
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
    if std::env::var("TARGET32_ONLY")
        .unwrap_or_default()
        .is_empty()
    {
        assert_eq!(rows.len(), 120);
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn host_gcd_euclid_and_modexp16_run_equal_on_the_three_machines() {
    let core = include_str!("../../../../spec/core/core.bend");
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
