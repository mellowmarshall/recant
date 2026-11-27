//! Shared memory/golden-table helpers for C99 array & struct pointer tests
//! (`tests/clang_c99_arrays.rs` and `tests/clang_c99_structs.rs`).

use super::clang_support::mask;
use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::Path;
use std::process::{Command, Stdio};

pub type GoldenRow = (String, Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

fn parse_words(s: &str) -> Vec<u32> {
    if s == "-" {
        Vec::new()
    } else {
        s.split(',')
            .map(|w| u32::from_str_radix(w, 16).expect("hex word"))
            .collect()
    }
}

pub fn parse_golden(tsv: &str) -> Vec<GoldenRow> {
    tsv.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut p = line.split('\t');
            (
                p.next().expect("name").to_string(),
                parse_words(p.next().expect("args")),
                parse_words(p.next().expect("mem")),
                parse_words(p.next().expect("rets")),
                parse_words(p.next().expect("stored")),
            )
        })
        .collect()
}

/// Run lifted pointer/memory kernel `l` forward and backward in
/// `recant_mir::interp`, verifying scalar outputs, updated memory words, and
/// exact start restoration.
pub fn check_mem(l: &Lifted, name: &str, args: &[u32], mem: &[u32], rets: &[u32], stored: &[u32]) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    assert_eq!(mem.len() as u32, w.msize(), "{name}: msize");
    let c = recant_mir::wf::check(&w.module).expect("checked wrapped module");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{name}: park flags");
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let vars = w.module.vars.len();
    let mut expect = match l.contract {
        Contract::Copy => {
            let mut e = start.clone();
            for (word, x) in w.memory.words.iter().zip(&w.inputs) {
                e[*x] = mem[w.memory.address(word) as usize];
            }
            e
        }
        Contract::Consume => {
            let mut e = vec![0; vars];
            e.extend_from_slice(mem);
            e
        }
    };
    let mut k = 0;
    for word in &w.memory.words {
        if word.stored {
            let v = stored[k];
            assert_eq!(
                v,
                mask(v, word.width),
                "{name}: stored word {k} outside {}-bit width",
                word.width
            );
            expect[vars + w.memory.address(word) as usize] = v;
            k += 1;
        }
    }
    assert_eq!(k, stored.len(), "{name}: stored count");
    assert_eq!(
        l.outputs.len() - stored.len(),
        rets.len(),
        "{name}: scalar return count"
    );
    for (j, r) in rets.iter().enumerate() {
        expect[l.outputs[j]] = mask(*r, l.out_widths[j]);
    }
    let end = run(&c, Dir::Forward, FUEL, 1 << 20, &start)
        .unwrap_or_else(|s| panic!("{name}: forward stopped: {s}"));
    assert_eq!(end, expect, "{name}: forward end");
    let back = run(&c, Dir::Backward, FUEL, 1 << 20, &end)
        .unwrap_or_else(|s| panic!("{name}: backward stopped: {s}"));
    assert_eq!(back, start, "{name}: backward restores input + memory");
}

/// Run the compiled C99 native reference binary on every row of `rows`, padding
/// each flattened `(args ++ mem)` line to `width` hex words.
pub fn run_reference(exe: &Path, rows: &[GoldenRow], width: usize) -> Vec<(Vec<u32>, Vec<u32>)> {
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("reference exe");
    let mut input = String::new();
    for (name, args, mem, ..) in rows {
        let mut flat = Vec::with_capacity(width);
        flat.extend_from_slice(args);
        flat.extend_from_slice(mem);
        flat.resize(width, 0);
        input.push_str(name);
        for v in flat {
            input.push_str(&format!(" {v:x}"));
        }
        input.push('\n');
    }
    std::io::Write::write_all(child.stdin.as_mut().expect("stdin"), input.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait");
    assert!(out.status.success(), "reference failed");
    String::from_utf8(out.stdout)
        .expect("utf-8")
        .lines()
        .map(|l| {
            let (r, s) = l.split_once('\t').expect("tab");
            (parse_words(r), parse_words(s))
        })
        .collect()
}
