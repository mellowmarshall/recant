//! The emitter: a matched [`Net`] as native `.rc` source and its read-only
//! ROM image.
//!
//! **Tiers.** The activations are store words (Tier 1): the input `x*`,
//! one buffer `h<L>_*` per hidden stage, the output `y*`, and two scratch
//! words, `acc` and `t`. Each holds an int8 value as a two's-complement
//! 32-bit word. The weights, folded biases and step tables are the data
//! memory (Tier 2, [`Rom`]): the program only reads it, by `t ^= m[a]`
//! into the zero word `t` and the same again to give it back (MXOR load
//! and unload), and never writes it (no `<=> m[e]`).
//!
//! **One output.** `mac<L>_<j>` starts `acc` at the folded bias and adds
//! `x_i * w'_t` for each tap with a nonzero weight (the private
//! `emit_conv` module: every input of a dense layer, the in-input window
//! of a convolution). The layer procedure calls it, requantizes `acc`
//! into the zero output word by an 8-step binary search
//! of the layer's step table (the signed compare `T <= acc` is
//! `!((acc ^ 0x80000000) < (T ^ 0x80000000))`; each step's exit assertion
//! is the bit it may set), subtracts 128, and uncalls it, so `acc` is 0
//! again. A MaxPool stage selects each output's greatest input into its
//! zero output word by signed compares (the private `emit_conv` module).
//!
//! **Bennett.** `infer` calls each stage in order, then uncalls every
//! stage but the last in reverse order: the hidden buffers are 0 again and
//! only `x` and `y` hold values. It parks every hidden buffer and both
//! scratch words NullZero (`parkz`, which stops with `SNull` on a nonzero
//! word), so its park summary states them zero. `main` runs `infer` and
//! wakes them (`wakez`), as `main` must end with every word live.

use crate::ImportError;
use crate::emit_conv::{mac, select};
use crate::graph::{Net, Stage};
use crate::requant::{STEPS, acc_range, folded, thresholds};
use std::fmt::Write;
use std::ops::Range;

/// Where one layer's data sits in the ROM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bases {
    /// The first of `n * k` weights `w - zw`, row-major.
    pub w: u32,
    /// The first of `n` folded biases.
    pub b: u32,
    /// The first of the 255 step-table thresholds.
    pub t: u32,
}

/// The ROM image: the data memory of every run, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rom {
    /// The words (i32 values as two's-complement words).
    pub words: Vec<u32>,
    /// Each stage's bases (`None` for a MaxPool, which reads no ROM).
    pub stages: Vec<Option<Bases>>,
    /// Each stage's step table, as signed thresholds (empty for a
    /// MaxPool).
    pub tables: Vec<Vec<i32>>,
}

/// The store's layout: the variables in order, and where the input, the
/// output, the hidden buffers (of every stage but the last) and the
/// scratch words are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The variable names, in store order.
    pub vars: Vec<String>,
    /// The input words.
    pub input: Range<usize>,
    /// The hidden buffers' words, all stages.
    pub hidden: Range<usize>,
    /// The output words.
    pub output: Range<usize>,
    /// `acc` and `t`.
    pub scratch: Range<usize>,
}

impl Layout {
    /// The start store of a run on the int8 input `x`: the variables, all
    /// 0 but the input, then the ROM.
    pub fn store(&self, x: &[i32], rom: &Rom) -> Vec<u32> {
        let mut s = vec![0u32; self.vars.len()];
        for (w, v) in s[self.input.clone()].iter_mut().zip(x) {
            *w = *v as u32;
        }
        s.extend(&rom.words);
        s
    }
}

/// The most ROM words the emitter writes: 2^20. The source holds about
/// 40 bytes per weight, tap or MaxPool compare, so this and
/// [`crate::conv::MAX_TAPS`] (on a stage's taps, and on a MaxPool's
/// compares) bound it near 40 MiB a stage.
pub const MAX_ROM_WORDS: usize = 1 << 20;

/// The ROM of `net`, or a refusal when a layer's accumulators can pass
/// i32 or the ROM would pass [`MAX_ROM_WORDS`].
pub fn rom(net: &Net) -> Result<Rom, ImportError> {
    let words: usize = net
        .stages
        .iter()
        .map(|s| match s {
            Stage::Layer(l) => l.w.len() + l.n + STEPS,
            Stage::MaxPool(_) => 0,
        })
        .sum();
    if words > MAX_ROM_WORDS {
        return Err(ImportError::RomSize(words));
    }
    let mut r = Rom {
        words: Vec::new(),
        stages: Vec::new(),
        tables: Vec::new(),
    };
    for (i, s) in net.stages.iter().enumerate() {
        let Stage::Layer(l) = s else {
            r.stages.push(None);
            r.tables.push(Vec::new());
            continue;
        };
        let range = acc_range(l, i)?;
        let (w, b) = folded(l);
        let t = thresholds(l, range);
        let at = |r: &Rom| r.words.len() as u32;
        let w_at = at(&r);
        r.words.extend(w.iter().map(|v| *v as u32));
        let b_at = at(&r);
        r.words.extend(b.iter().map(|v| *v as u32));
        let t_at = at(&r);
        r.words.extend(t.iter().map(|v| *v as u32));
        r.stages.push(Some(Bases {
            w: w_at,
            b: b_at,
            t: t_at,
        }));
        r.tables.push(t);
    }
    Ok(r)
}

/// The names of stage `l`'s inputs and outputs.
fn names(net: &Net, l: usize) -> (Vec<String>, Vec<String>) {
    let last = net.stages.len() - 1;
    let s = &net.stages[l];
    let ins = match l {
        0 => (0..s.inputs()).map(|i| format!("x{i}")).collect(),
        _ => (0..s.inputs()).map(|i| format!("h{}_{i}", l - 1)).collect(),
    };
    let outs = match l == last {
        true => (0..s.outputs()).map(|j| format!("y{j}")).collect(),
        false => (0..s.outputs()).map(|j| format!("h{l}_{j}")).collect(),
    };
    (ins, outs)
}

/// The store layout of `net`.
pub fn layout(net: &Net) -> Layout {
    let last = net.stages.len() - 1;
    let mut vars = names(net, 0).0;
    let input = 0..vars.len();
    for l in 0..last {
        vars.extend(names(net, l).1);
    }
    let hidden = input.end..vars.len();
    vars.extend(names(net, last).1);
    let output = hidden.end..vars.len();
    vars.extend(["acc".to_string(), "t".to_string()]);
    let scratch = output.end..vars.len();
    Layout {
        vars,
        input,
        hidden,
        output,
        scratch,
    }
}

/// One `procedure` with its statements, `;`-separated.
fn procedure(out: &mut String, name: &str, body: &[String]) {
    let _ = writeln!(out, "\nprocedure {name}\n  {}", body.join(";\n  "));
}

/// The requantization of `acc` into the zero word `o` by the table at `t`.
fn requant(o: &str, t: u32, body: &mut Vec<String>) {
    for s in (0..8).rev().map(|s| 1u32 << s) {
        let load = format!("t ^= m[{o} + {}]", t + s - 1);
        body.push(load.clone());
        body.push(format!(
            "if !((acc ^ 0x80000000) < (t ^ 0x80000000)) then {load}; {o} += {s} else {load} fi {o} & {s}"
        ));
    }
    body.push(format!("{o} -= 128"));
}

/// The `.rc` source of `net` over `rom`.
pub fn source(net: &Net, rom: &Rom, lay: &Layout) -> String {
    let dims: Vec<String> = std::iter::once(net.stages[0].inputs().to_string())
        .chain(net.stages.iter().map(|s| {
            let kind = match s {
                Stage::Layer(l) if l.conv.is_some() => "conv",
                Stage::Layer(_) => "dense",
                Stage::MaxPool(_) => "maxpool",
            };
            format!("{kind} {}", s.outputs())
        }))
        .collect();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Generated by recant-onnx (issue #934) from an ONNX QDQ model; do not edit."
    );
    let _ = writeln!(
        out,
        "// Stages {}; int8 words are two's complement.",
        dims.join(" -> ")
    );
    let _ = writeln!(
        out,
        "// Tier 2 ROM (data memory, {} words, read only by `^= m[a]`):",
        rom.words.len()
    );
    for (i, b) in rom.stages.iter().enumerate() {
        if let Some(b) = b {
            let _ = writeln!(
                out,
                "//   stage {i}: weights at {}, biases at {}, {STEPS}-step table at {}",
                b.w, b.b, b.t
            );
        }
    }
    out.push('\n');
    for chunk in lay.vars.chunks(16) {
        let _ = writeln!(out, "{}", chunk.join(" "));
    }
    let mut layer_procs = Vec::new();
    for (l, (stage, b)) in net.stages.iter().zip(&rom.stages).enumerate() {
        let (ins, outs) = names(net, l);
        let mut body = Vec::new();
        match (stage, b) {
            (Stage::Layer(layer), Some(b)) => {
                let (w, _) = folded(layer);
                for (j, o) in outs.iter().enumerate() {
                    procedure(
                        &mut out,
                        &format!("mac{l}_{j}"),
                        &mac(layer, j, &w, *b, &ins),
                    );
                    body.push(format!("call mac{l}_{j}"));
                    requant(o, b.t, &mut body);
                    body.push(format!("uncall mac{l}_{j}"));
                }
            }
            (Stage::MaxPool(win), _) => {
                for (j, o) in outs.iter().enumerate() {
                    let v: Vec<&str> = win.pool_taps(j).iter().map(|i| ins[*i].as_str()).collect();
                    body.extend(select(o, &v));
                }
            }
            // `rom` gives every layer its bases
            (Stage::Layer(_), None) => {}
        }
        layer_procs.push((format!("layer{l}"), body));
    }
    for (name, body) in &layer_procs {
        procedure(&mut out, name, body);
    }
    let last = net.stages.len() - 1;
    let mut infer: Vec<String> = (0..=last).map(|l| format!("call layer{l}")).collect();
    infer.extend((0..last).rev().map(|l| format!("uncall layer{l}")));
    let parked = || {
        lay.vars[lay.hidden.start..lay.hidden.end]
            .iter()
            .chain(&lay.vars[lay.scratch.clone()])
    };
    infer.extend(parked().map(|v| format!("parkz {v}")));
    procedure(&mut out, "infer", &infer);
    let mut main = vec!["call infer".to_string()];
    main.extend(parked().map(|v| format!("wakez {v}")));
    procedure(&mut out, "main", &main);
    out
}

/// Check `src` as the toolchain does: parse and check, lower to R-MIR,
/// R-MIR well-formedness and the park-flag check.
pub fn verify(src: &str) -> Result<(), ImportError> {
    let show = |ds: Vec<recant_syntax::diag::Diagnostic>| {
        let first = ds.first().map(|d| format!("{d:?}")).unwrap_or_default();
        ImportError::Emit(format!("{} diagnostics, first {first}", ds.len()))
    };
    let p = recant_syntax::parse_checked(src).map_err(show)?;
    let (m, map) = recant_mir::lower::lower_mapped(&p).map_err(show)?;
    let c = recant_mir::wf::check(&m).map_err(|e| ImportError::Emit(format!("R-MIR: {e:?}")))?;
    let ds = recant_mir::park::diagnostics(&c, &map);
    match ds.is_empty() {
        true => Ok(()),
        false => Err(show(ds)),
    }
}
