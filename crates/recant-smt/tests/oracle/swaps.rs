//! The name table against LLVM (#566): every real function both readers
//! take, each of its lines with two values of different types swapped
//! (`grammar_ir::line_mutants`, `Edit::Swap`). LLVM's `llvm-as` judges
//! each mutant in its FULL module (a small module of one function names
//! metadata and globals it does not hold, so `llvm-as` rejects it as it
//! stands); both readers read it in the function's small module, as the
//! grammar tests do. Each mutant: `llvm-as` rejects it, and both readers
//! refuse it at the gate. Each real module as rustc wrote it: `llvm-as`
//! accepts it.
//!
//! The real functions: the four fixture crates and the arrays fixture,
//! and the workloads crate with every module but `fft` (its table is its
//! build script's output) and `xcorr` (which uses `fft`); neither holds a
//! function both readers take, so the functions, the swaps and their
//! counts are those of the scan's 912 and 900 functions.

use super::grammar_ir::{Edit, GATE, line_mutants, small, with_line};
use super::ir;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

/// The workloads modules compiled (all of `recant-workloads` that builds
/// with no build script output, and no `std` feature).
const MODULES: [&str; 26] = [
    "adler32", "aead", "aes128", "chacha20", "cordic", "crc32", "deflate", "ekf_q16", "fir",
    "gzip", "huffman", "iir", "inflate", "lz77", "pid", "poly1305", "q16", "qcnn", "qconv",
    "qgemm", "qmatrix", "quant", "sha256", "wavelet", "x25519", "zlib",
];

/// The real modules of `target`: (a name, the IR rustc writes).
pub fn real_ir(target: &str) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let fixture = |f: &str| root.join(f).to_str().expect("utf8").to_string();
    let mut out = Vec::new();
    for (name, src) in [
        ("kernels", "recant-lift-kernels/src/lib.rs"),
        ("suite", "recant-lift-suite/src/lib.rs"),
        ("gaps", "recant-lift-kernels/src/gaps.rs"),
        ("outputs", "recant-lift-kernels/src/outputs.rs"),
        ("arrays", "recant-lift-kernels/src/arrays.rs"),
    ] {
        out.push((
            name.to_string(),
            ir::compile_crate_for(&fixture(src), name, 0, target),
        ));
    }
    let src = root
        .join("recant-workloads/src")
        .canonicalize()
        .expect("workloads");
    let mut text = String::from("#![no_std]\nextern crate alloc;\n");
    for m in MODULES {
        let file = src.join(format!("{m}.rs"));
        text.push_str(&format!(
            "#[path = {:?}]\npub mod {m};\n",
            file.to_str().expect("utf8")
        ));
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("oracle-swaps-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("tmpdir");
    let lib = dir.join("lib.rs");
    std::fs::write(&lib, text).expect("the crate root");
    let w = ir::compile_crate_for(lib.to_str().expect("utf8"), "workloads", 0, target);
    std::fs::remove_dir_all(&dir).ok();
    out.push(("workloads".to_string(), w));
    out
}

/// Does `llvm-as` (at `bin`) accept `text`? (`tag` names its file.)
fn accepts(bin: &Path, text: &str, tag: &str) -> bool {
    let f = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("oracle-swap-{tag}.ll"));
    std::fs::write(&f, text).expect("the module file");
    let ok = Command::new(bin)
        .arg(&f)
        .args(["-o", "/dev/null"])
        .output()
        .expect("llvm-as runs")
        .status
        .success();
    std::fs::remove_file(&f).ok();
    ok
}

/// The symbols of `ir` both readers take (no slice capacities, as the
/// grammar tests).
fn taken(ir: &str) -> Vec<String> {
    let lg = recant_lift::gate(ir).expect("the lifter's gate");
    let sg = recant_smt::llvm_ir::gate(ir).expect("the checker's gate");
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .map(|l| {
            let rest = &l[l.find(" @").expect("@") + 2..];
            rest[..rest.find('(').expect("(")].to_string()
        })
        .filter(|s| {
            recant_lift::lift_gated(&lg, s).is_ok()
                && recant_smt::llvm_ir::read_gated(&sg, s).is_ok()
        })
        .collect()
}

/// Every swap of every function both readers take in `irs`, judged on
/// `workers` threads (`bin` is `llvm-as`): the functions and the swaps,
/// and each failure (a mutant LLVM accepts, or one a reader does not
/// refuse at the gate).
pub fn check(bin: &Path, irs: &[(String, String)], workers: usize) -> (usize, usize, Vec<String>) {
    let mut jobs: Vec<(usize, String)> = Vec::new();
    let mut failures = Vec::new();
    for (k, (name, ir)) in irs.iter().enumerate() {
        if !accepts(bin, ir, &format!("{name}-{}", std::process::id())) {
            failures.push(format!("{name}: llvm-as rejects rustc's module"));
        }
        jobs.extend(taken(ir).into_iter().map(|s| (k, s)));
    }
    let (next, swaps, fails) = (Mutex::new(0usize), Mutex::new(0usize), Mutex::new(failures));
    std::thread::scope(|s| {
        for w in 0..workers.clamp(1, 6) {
            let (jobs, next, swaps, fails) = (&jobs, &next, &swaps, &fails);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let j = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some((k, sym)) = jobs.get(j) else { break };
                    let ir = &irs[*k].1;
                    let full_at = ir
                        .lines()
                        .position(|l| l.starts_with("define ") && l.contains(&format!("@{sym}(")))
                        .expect("the define line");
                    let (module, at) = small(ir, sym);
                    let tag = format!("{}-{w}", std::process::id());
                    for m in line_mutants(&module, at)
                        .into_iter()
                        .filter(|m| m.edit == Edit::Swap)
                    {
                        *swaps.lock().expect("count") += 1;
                        let what = format!("{sym}: `{}`", m.text.trim());
                        let full = with_line(ir, full_at + (m.line - at), &m.text);
                        let text = with_line(&module, m.line, &m.text);
                        let gated = |e: &str| GATE.iter().any(|g| e.contains(g));
                        let lifter = recant_lift::lift(&text, sym).map_err(|e| e.to_string());
                        let checker = recant_smt::llvm_ir::read(&text, sym);
                        let why = match (accepts(bin, &full, &tag), lifter, checker) {
                            (true, _, _) => Some("llvm-as accepts it"),
                            (_, Ok(_), _) => Some("the lifter lifts it"),
                            (_, _, Ok(_)) => Some("the checker reads it"),
                            (_, Err(l), Err(c)) if !(gated(&l) && gated(&c)) => {
                                Some("a reader refuses it after the gate")
                            }
                            _ => None,
                        };
                        if let Some(why) = why {
                            fails
                                .lock()
                                .expect("failures")
                                .push(format!("{what}: {why}"));
                        }
                    }
                }
            }));
        }
    });
    let n = *swaps.lock().expect("count");
    (jobs.len(), n, fails.into_inner().expect("failures"))
}
