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

use crate::target32_ir;

use recant_ast::corebend::Exec;
use recant_lift::{FUEL, Lifted, lift_with};

/// The iteration budget of every run.
pub(crate) const BUDGET: u32 = 1 << 20;

/// The lift of `sym` with each slice the lifter names at capacity 8.
pub(crate) fn lifted(ir: &str, sym: &str) -> Option<(Lifted, bool)> {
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
        let t = recant_ast::lower::lower(&l.program).expect("core terms");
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
        let src = recant_ast::corebend::source("", &[exec]);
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
