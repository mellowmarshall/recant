//! Trace output: one line per step with the step number, the direction, the
//! PC of the instruction the step executes, the instruction, and what
//! changed (registers, BR, park flags, data memory, input, output). Values
//! print as signed decimal.

use crate::disasm::word_text;
use crate::machine::{Dir, Machine, Trap};
use crate::step::delta;

/// The PC of the instruction a step from `m` executes (for a backward step,
/// PC - delta(BR)).
pub fn step_pc(m: &Machine) -> u32 {
    match m.dir {
        Dir::Forward => m.pc,
        Dir::Backward => m.pc.wrapping_sub(delta(m.br)),
    }
}

/// `v` as signed decimal.
fn sv(v: u32) -> i32 {
    v as i32
}

/// The changes from `a` to `b`, in a fixed order.
pub fn changes(a: &Machine, b: &Machine) -> Vec<String> {
    let mut out = Vec::new();
    for (k, (x, y)) in a.regs.iter().zip(&b.regs).enumerate() {
        if x != y {
            out.push(format!("r{k}: {} -> {}", sv(*x), sv(*y)));
        }
    }
    if a.br != b.br {
        out.push(format!("br: {} -> {}", sv(a.br), sv(b.br)));
    }
    for (k, (x, y)) in a.park.iter().zip(&b.park).enumerate() {
        if x != y {
            out.push(format!("park r{k}: {x} -> {y}"));
        }
    }
    for (k, (x, y)) in a.mem.iter().zip(&b.mem).enumerate() {
        if x != y {
            out.push(format!("mem[{k}]: {} -> {}", sv(*x), sv(*y)));
        }
    }
    if a.input.len() > b.input.len() {
        let taken = a.input.iter().take(a.input.len() - b.input.len());
        out.extend(taken.map(|v| format!("in: {}", sv(*v))));
    }
    if b.output.len() > a.output.len() {
        out.extend(
            b.output[a.output.len()..]
                .iter()
                .map(|v| format!("out: {}", sv(*v))),
        );
    }
    out
}

/// One trace line for step `n` from `before`: `after` if the step ran, the
/// trap if it stopped.
pub fn line(n: u64, before: &Machine, outcome: Result<&Machine, Trap>) -> String {
    let d = match before.dir {
        Dir::Forward => 'F',
        Dir::Backward => 'B',
    };
    let pc = step_pc(before);
    let text = match before.prog.get(pc as usize) {
        Some(&w) => word_text(w),
        None => "-".to_string(),
    };
    let tail = match outcome {
        Ok(after) => changes(before, after).join("  "),
        Err(t) => format!("stop {t}"),
    };
    format!("{n:>6} {d} {pc:>6}  {text:<24} {tail}")
        .trim_end()
        .to_string()
}

/// A summary of a machine: PC, BR, direction, the nonzero registers, park
/// flags and data words, the input left and the output log.
pub fn state(m: &Machine) -> String {
    let nz = |v: &[u32], name: &dyn Fn(usize) -> String| {
        v.iter()
            .enumerate()
            .filter(|(_, x)| **x != 0)
            .map(|(k, x)| format!("{}={}", name(k), sv(*x)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let dir = match m.dir {
        Dir::Forward => "fwd",
        Dir::Backward => "bwd",
    };
    let list = |v: &mut dyn Iterator<Item = &u32>| {
        v.map(|x| sv(*x).to_string()).collect::<Vec<_>>().join(" ")
    };
    [
        format!("pc={} br={} dir={dir}", m.pc, sv(m.br)),
        format!("regs: {}", nz(&m.regs, &|k| format!("r{k}"))),
        format!("park: {}", nz(&m.park, &|k| format!("r{k}"))),
        format!("mem: {}", nz(&m.mem, &|k| format!("[{k}]"))),
        format!("input: {}", list(&mut m.input.iter())),
        format!("output: {}", list(&mut m.output.iter())),
    ]
    .iter()
    .map(|l| l.trim_end().to_string() + "\n")
    .collect()
}
