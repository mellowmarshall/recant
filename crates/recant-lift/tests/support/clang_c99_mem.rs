//! Shared memory/golden-table helpers for C99 array & struct pointer tests
//! (`tests/clang_c99_arrays.rs` and `tests/clang_c99_structs.rs`).

use super::clang_golden::{GoldenRow, parse_words, wrapped_start_and_expect};
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use std::path::Path;
use std::process::{Command, Stdio};

/// Run lifted pointer/memory kernel `l` forward and backward in
/// `recant_mir::interp`, verifying scalar outputs, updated memory words, and
/// exact start restoration.
pub fn check_mem(l: &Lifted, name: &str, args: &[u32], mem: &[u32], rets: &[u32], stored: &[u32]) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    let c = recant_mir::wf::check(&w.module).expect("checked wrapped module");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{name}: park flags");
    let (start, expect) = wrapped_start_and_expect(l, name, args, mem, rets, stored);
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
