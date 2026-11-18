//! Held aimed-edit oracle for #577: semantic edits per production of real
//! functions both readers take across `x86_64` and `riscv32im` (`dbg=0`
//! exhaustive over `define`, `memcpy`, `alloca`, `insertvalue`, `panic`,
//! `m:attributes`, `m:declare`, `m:global`; `dbg=2` strided over `debug`).

#[path = "aimed_body.rs"]
mod aimed_body;
#[path = "aimed_edits.rs"]
mod aimed_edits;
#[path = "aimed_known.rs"]
mod aimed_known;
#[path = "aimed_small.rs"]
mod aimed_small;

use super::{canon, harness, ir, swaps};
use aimed_small::{Digest, ModIndex, ReadHash, hash_opt, index_module, read_hashed, small_from};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;

const PRODS_DBG0: [&str; 8] = [
    "define",
    "memcpy",
    "alloca",
    "insertvalue",
    "panic",
    "m:attributes",
    "m:declare",
    "m:global",
];

struct Fun {
    sym: String,
    span: (usize, usize),
    caps: Vec<(String, u32)>,
    read: (ReadHash, ReadHash),
    proj: Vec<Option<Digest>>,
}

struct Job {
    module: usize,
    line: usize,
    prod: String,
    ed: aimed_edits::Ed,
    syms: Vec<usize>,
    with_meta: bool,
}

#[derive(Default)]
struct Tally {
    counts: BTreeMap<(String, &'static str), usize>,
    failures: Vec<String>,
}

fn real_ir_dbg(target: &str) -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    [
        ("kernels", "recant-lift-kernels/src/lib.rs"),
        ("suite", "recant-lift-suite/src/lib.rs"),
        ("gaps", "recant-lift-kernels/src/gaps.rs"),
        ("outputs", "recant-lift-kernels/src/outputs.rs"),
        ("arrays", "recant-lift-kernels/src/arrays.rs"),
    ]
    .into_iter()
    .map(|(name, src)| {
        let p = root.join(src).to_str().expect("utf8").to_string();
        (name.to_string(), ir::compile_crate_for(&p, name, 2, target))
    })
    .collect()
}

fn caps_for(lg: &recant_lift::Gated<'_>, sym: &str) -> Option<Vec<(String, u32)>> {
    let mut caps: Vec<(String, u32)> = Vec::new();
    for _ in 0..8 {
        let c: Vec<(&str, u32)> = caps.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        match recant_lift::lift_with_gated(lg, sym, &c) {
            Ok(_) => return Some(caps),
            Err(e) => {
                let s = e.to_string();
                if let Some(n) = s
                    .split("a slice parameter `%")
                    .nth(1)
                    .and_then(|r| r.split('`').next())
                    && !caps.iter().any(|(x, _)| x == n)
                {
                    caps.push((n.to_string(), 8));
                    continue;
                }
                return None;
            }
        }
    }
    None
}

fn taken(ir: &str) -> Vec<(String, Vec<(String, u32)>)> {
    let (Ok(lg), Ok(sg)) = (recant_lift::gate(ir), recant_smt::llvm_ir::gate(ir)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for l in ir.lines().filter(|l| l.starts_with("define ")) {
        let sym = &l[l.find(" @").expect("@") + 2..];
        let sym = sym[..sym.find('(').expect("(")].to_string();
        let Some(caps) = caps_for(&lg, &sym) else {
            continue;
        };
        let c: Vec<(&str, u32)> = caps.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        if recant_smt::llvm_ir::read_with_gated(&sg, &sym, &c).is_ok() {
            out.push((sym, caps));
        }
    }
    out
}

fn owner(lines: &[&str], l: &str, funs: &[Fun], fs: &BTreeSet<usize>) -> String {
    let callee = |d: &str| {
        if d.contains("@llvm.") {
            "intrinsic"
        } else if d.contains("@rust_eh_personality(") {
            "personality"
        } else {
            "panic-callee"
        }
    };
    if l.starts_with("declare ") {
        return callee(l).to_string();
    }
    if let Some(r) = l.strip_prefix("attributes ") {
        let g = r.split(' ').next().unwrap_or("");
        let mut k: BTreeSet<&str> = BTreeSet::new();
        for d in lines.iter().filter(|d| d.starts_with("declare ")) {
            let tail = d.rsplit(')').next().unwrap_or("");
            if tail.split(' ').any(|w| w == g) {
                k.insert(callee(d));
            }
        }
        let has_g = |x: &str| {
            x.rsplit(')')
                .next()
                .unwrap_or("")
                .split(' ')
                .any(|w| w == g)
        };
        for &fi in fs {
            let (start, end) = funs[fi].span;
            if has_g(lines[start]) {
                k.insert("define");
            }
            if lines[start + 1..=end]
                .iter()
                .any(|x| aimed_edits::production(x) == "panic" && has_g(x))
            {
                k.insert("panic-call");
            }
        }
        return format!("of {}", k.into_iter().collect::<Vec<_>>().join("+"));
    }
    if l.starts_with('@') {
        let name = l.split(' ').next().unwrap_or("");
        let mut k: BTreeSet<&str> = BTreeSet::new();
        for &fi in fs {
            let (start, end) = funs[fi].span;
            for x in &lines[start..=end] {
                if x.contains(&format!("{name},"))
                    || x.contains(&format!("{name})"))
                    || x.ends_with(name)
                {
                    k.insert(match aimed_edits::production(x) {
                        "getelementptr" | "memcpy" => "table",
                        "panic" => "panic-argument",
                        _ => "other",
                    });
                }
            }
        }
        if k.is_empty() {
            k.insert("via another global");
        }
        return k.into_iter().collect::<Vec<_>>().join("+");
    }
    String::new()
}

fn llvm_as(
    tools: &(PathBuf, PathBuf),
    lines: &[&str],
    edit: Option<(usize, &str, bool)>,
    tag: &str,
) -> Option<PathBuf> {
    let (ll, bc) = harness::temp_pair("aimed", tag);
    {
        let mut w = BufWriter::new(std::fs::File::create(&ll).expect("write"));
        for (k, &l) in lines.iter().enumerate() {
            let s = match edit {
                Some((ek, et, _)) if k == ek => et,
                Some((ek, _, true)) if k == ek + 1 => "",
                _ => l,
            };
            w.write_all(s.as_bytes()).expect("write");
            w.write_all(b"\n").expect("write");
        }
        w.flush().expect("flush");
    }
    let ok = Command::new(&tools.0)
        .arg(&ll)
        .arg("-o")
        .arg(&bc)
        .output()
        .expect("llvm-as")
        .status
        .success();
    std::fs::remove_file(&ll).ok();
    if !ok {
        std::fs::remove_file(&bc).ok();
        return None;
    }
    Some(bc)
}

fn llvm_dis(tools: &(PathBuf, PathBuf), bc: &PathBuf) -> String {
    let dis = Command::new(&tools.1)
        .arg(bc)
        .args(["-o", "-"])
        .output()
        .expect("llvm-dis");
    String::from_utf8_lossy(&dis.stdout).into_owned()
}

pub fn check(tools: &(PathBuf, PathBuf)) {
    let t0 = Instant::now();
    let workers: usize = std::env::var("ORACLE_WORKERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    let dbg_stride: usize = std::env::var("ORACLE_DEBUG_STRIDE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(25)
        .max(1);
    let mut modules: Vec<(String, String, bool)> = Vec::new();
    for target in [
        recant_lift::llvm::HOST_TARGET,
        recant_lift::llvm::RUSTC_TARGET,
    ] {
        for (n, text) in swaps::real_ir(target) {
            modules.push((format!("{target}/{n}/dbg0"), text, false));
        }
        for (n, text) in real_ir_dbg(target) {
            modules.push((format!("{target}/{n}/dbg2"), text, true));
        }
    }
    let indices: Vec<ModIndex<'_>> = modules.iter().map(|(_, t, _)| index_module(t)).collect();
    let mut funs: Vec<Fun> = Vec::new();
    let mut jobs: Vec<Job> = Vec::new();
    let mut dbg_seen = 0usize;
    for (mi, ((label, text, with_meta), idx)) in modules.iter().zip(&indices).enumerate() {
        let lines = &idx.lines;
        let bc = llvm_as(
            tools,
            lines,
            None,
            &format!("aimed-base-{}", std::process::id()),
        )
        .unwrap_or_else(|| panic!("{label}: llvm-as rejects base module"));
        let dis = llvm_dis(tools, &bc);
        std::fs::remove_file(&bc).ok();
        let m = canon::parse(&dis);
        let groups: Vec<String> = idx.by_group.keys().cloned().collect();
        let globals: Vec<String> = idx.by_at.keys().map(|n| format!("@{n}")).collect();
        let callees: Vec<String> = lines
            .iter()
            .filter(|l| l.starts_with("declare ") && !l.contains("@llvm."))
            .filter_map(|l| {
                let at = l.find('@')?;
                Some(l[at..at + l[at..].find('(')?].to_string())
            })
            .collect();
        let mut dep_lines: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (sym, caps) in taken(text) {
            let start = lines
                .iter()
                .position(|l| l.starts_with("define ") && l.contains(&format!("@{sym}(")))
                .expect("define");
            let end = start
                + lines[start..]
                    .iter()
                    .position(|l| l.starts_with('}'))
                    .expect("}");
            let small = small_from(idx, (start, end), None, *with_meta);
            let c: Vec<(&str, u32)> = caps.iter().map(|(n, v)| (n.as_str(), *v)).collect();
            let (rl, rc) = read_hashed(&small, &sym, &c);
            assert!(rl.is_ok() && rc.is_ok(), "{label} {sym}");
            let at = format!("@{sym}");
            let proj = (0..=canon::NORMS.len())
                .map(|n| hash_opt(canon::project(&m, &at, n)))
                .collect();
            let fi = funs.len();
            funs.push(Fun {
                sym: sym.clone(),
                span: (start, end),
                caps,
                read: (rl, rc),
                proj,
            });
            for k in start..=end {
                let p = aimed_edits::production(lines[k]);
                let eds = if *with_meta {
                    if p == "debug" {
                        let take = dbg_seen.is_multiple_of(dbg_stride);
                        dbg_seen += 1;
                        if take {
                            aimed_body::debug(lines[k])
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    }
                } else if PRODS_DBG0.contains(&p) {
                    match p {
                        "define" => aimed_edits::define(lines[k], &groups),
                        "memcpy" => aimed_body::memcpy(lines[k]),
                        "alloca" => aimed_body::alloca(lines[k]),
                        "insertvalue" => aimed_body::insertvalue(lines[k]),
                        "panic" => {
                            aimed_body::panic(lines[k], lines[k + 1], &globals, &callees, &sym)
                        }
                        _ => Vec::new(),
                    }
                } else {
                    Vec::new()
                };
                jobs.extend(eds.into_iter().map(|ed| Job {
                    module: mi,
                    line: k,
                    prod: p.to_string(),
                    ed,
                    syms: vec![fi],
                    with_meta: *with_meta,
                }));
            }
            if !*with_meta {
                for ml in small.lines() {
                    let p = aimed_edits::production(ml);
                    if !p.starts_with("m:") || p == "m:datalayout" {
                        continue;
                    }
                    if let Some(k) = lines.iter().position(|x| *x == ml) {
                        dep_lines.entry(k).or_default().insert(fi);
                    }
                }
            }
        }
        for (k, fs) in dep_lines {
            let p = aimed_edits::production(lines[k]);
            if !PRODS_DBG0.contains(&p) {
                continue;
            }
            let sub = owner(lines, lines[k], &funs, &fs);
            for ed in aimed_known::module_line(lines[k], &groups) {
                jobs.push(Job {
                    module: mi,
                    line: k,
                    prod: format!("{p}:{sub}"),
                    ed,
                    syms: fs.iter().copied().collect(),
                    with_meta: false,
                });
            }
        }
    }
    let tally = Mutex::new(Tally::default());
    let next = Mutex::new(0usize);
    std::thread::scope(|s| {
        for w in 0..workers.clamp(1, 6) {
            let (modules, indices, funs, jobs, tally, next) =
                (&modules, &indices, &funs, &jobs, &tally, &next);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let j = {
                        let mut n = next.lock().expect("q");
                        *n += 1;
                        *n - 1
                    };
                    let Some(job) = jobs.get(j) else { break };
                    let (label, _, _) = &modules[job.module];
                    let idx = &indices[job.module];
                    let edit = Some((job.line, job.ed.text.as_str(), job.ed.drop_next));
                    let bc = llvm_as(
                        tools,
                        &idx.lines,
                        edit,
                        &format!("{}-{w}", std::process::id()),
                    );
                    let mut reads = Vec::with_capacity(job.syms.len());
                    for &fi in &job.syms {
                        let f = &funs[fi];
                        let small = small_from(idx, f.span, edit, job.with_meta);
                        let c: Vec<(&str, u32)> =
                            f.caps.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                        reads.push(read_hashed(&small, &f.sym, &c));
                    }
                    let need_m = bc.is_some()
                        && reads.iter().any(|(l, ch)| {
                            (l.is_ok() && ch.is_ok())
                                || (l.is_ok() != ch.is_ok() && job.prod == "m:global:table")
                        });
                    let m = bc
                        .as_ref()
                        .filter(|_| need_m)
                        .map(|p| canon::parse(&llvm_dis(tools, p)));
                    if let Some(p) = &bc {
                        std::fs::remove_file(p).ok();
                    }
                    for (&fi, &(l, ch)) in job.syms.iter().zip(&reads) {
                        let f = &funs[fi];
                        let (lr, cr) = (l.is_ok(), ch.is_ok());
                        let (class, fail) = match &m {
                            None if bc.is_none() => {
                                if l.is_panic() || ch.is_panic() {
                                    ("panic", true)
                                } else if lr != cr {
                                    ("B", true)
                                } else if !lr {
                                    ("A", false)
                                } else {
                                    ("B", !aimed_known::known_deferred_b(&job.prod, &job.ed.kind))
                                }
                            }
                            _ => {
                                let at = format!("@{}", f.sym);
                                let same = || {
                                    m.as_ref().is_some_and(|m| {
                                        hash_opt(canon::project(m, &at, 0)) == f.proj[0]
                                    })
                                };
                                if l.is_panic() || ch.is_panic() {
                                    ("panic", true)
                                } else if lr != cr {
                                    let ok = !same()
                                        && job.prod == "m:global:table"
                                        && job.ed.kind == "global:one byte fewer (consistent)";
                                    ("F", !ok)
                                } else if !lr {
                                    ("C", false)
                                } else if same() && (l != f.read.0 || ch != f.read.1) {
                                    ("G", true)
                                } else if same() || l != f.read.0 || ch != f.read.1 {
                                    ("E", false)
                                } else if (1..=canon::NORMS.len()).any(|n| {
                                    m.as_ref().is_some_and(|m| {
                                        hash_opt(canon::project(m, &at, n)) == f.proj[n]
                                    })
                                }) {
                                    ("Dn", false)
                                } else {
                                    ("D", !aimed_known::known_d(&job.prod, &job.ed.kind))
                                }
                            }
                        };
                        let mut t = tally.lock().expect("tally");
                        *t.counts.entry((job.prod.clone(), class)).or_default() += 1;
                        if fail {
                            t.failures.push(format!(
                                "{class} {label} {} {} | {} :: {}",
                                f.sym,
                                job.prod,
                                job.ed.kind,
                                job.ed.text.trim()
                            ));
                        }
                    }
                }
            }));
        }
    });
    let t = tally.into_inner().expect("tally");
    println!(
        "aimed oracle: {} functions, {} jobs (dbg stride {dbg_stride}), {:.1}s",
        funs.len(),
        jobs.len(),
        t0.elapsed().as_secs_f64()
    );
    let prods: BTreeSet<&str> = t.counts.keys().map(|(p, _)| p.as_str()).collect();
    for p in prods {
        let g = |c| t.counts.get(&(p.to_string(), c)).copied().unwrap_or(0);
        println!(
            "  {p:<38} A:{:<5} B:{:<4} C:{:<5} D:{:<5} Dn:{:<4} E:{:<5} F:{:<2} G:{:<2} P:{:<2}",
            g("A"),
            g("B"),
            g("C"),
            g("D"),
            g("Dn"),
            g("E"),
            g("F"),
            g("G"),
            g("panic"),
        );
    }
    for f in t.failures.iter().take(10) {
        println!("FAIL {f}");
    }
    assert!(
        t.failures.is_empty(),
        "{} unexpected aimed-edit failures (first 10 above)",
        t.failures.len()
    );
}
