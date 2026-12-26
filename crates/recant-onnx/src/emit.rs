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
//! An average pool sums its window into `acc` and searches its step table
//! the same way, or reads a window of 1 or 2 taps from its table by the
//! taps; a residual `Add` reads each output from its 65,536-word table by
//! both inputs (the private `emit_pool` module).
//!
//! **Values.** Value 0 is the input `x*`, value `v` stage `v - 1`'s
//! output: a buffer `h<v-1>_*`, or `y*` for the last stage. A stage reads
//! the value before it, and a residual `Add` an earlier one too, so a
//! skip's buffer has two readers; the layout ops have no stage and no
//! word (`crate::view`).
//!
//! **Bennett.** `infer` calls each stage in order, then uncalls every
//! stage but the last in reverse order: each stage's inputs are unchanged
//! until its own uncall (a skip's buffer stays until the stage that wrote
//! it is uncalled, after the `Add`), so the hidden buffers are 0 again and
//! only `x` and `y` hold values. It parks every hidden buffer and both
//! scratch words NullZero (`parkz`, which stops with `SNull` on a nonzero
//! word), so its park summary states them zero. `main` runs `infer` and
//! wakes them (`wakez`), as `main` must end with every word live.

use crate::ImportError;
use crate::emit_conv::{write_mac, write_select};
use crate::emit_pool::{write_lut2, write_pool};
use crate::graph::{Net, Stage};
use crate::requant::{STEPS, acc_range, folded, thresholds};
use crate::residual::TABLE;
use std::fmt::{Arguments, Write};
use std::ops::Range;

/// Where one stage's data sits in the ROM. A pool or a residual `Add`
/// has no weights or biases: its `w` and `b` equal its `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bases {
    /// The first of `n * k` weights `w - zw`, row-major.
    pub w: u32,
    /// The first of `n` folded biases.
    pub b: u32,
    /// The first of the 255 step-table thresholds (of a pool, its first
    /// block; of an `Add`, its 65,536-word table).
    pub t: u32,
}

/// The ROM image: the data memory of every run, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rom {
    /// The words (i32 values as two's-complement words).
    pub words: Vec<u32>,
    /// Each stage's bases (`None` for a MaxPool, which reads no ROM).
    pub stages: Vec<Option<Bases>>,
    /// Each stage's tables as signed words: a layer's 255 thresholds, a
    /// pool's blocks one after another (`crate::pool::AvgPool::blocks`),
    /// an `Add`'s 65,536 outputs; empty for a MaxPool.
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
    let mut pool_blocks = Vec::with_capacity(net.stages.len());
    let mut words = 0usize;
    for (i, s) in net.stages.iter().enumerate() {
        let mut built = None;
        words += match s {
            Stage::Layer(l) => l.w.len() + l.n + STEPS,
            Stage::MaxPool(_) => 0,
            Stage::AvgPool(p) => {
                let bs = p.blocks(i)?;
                let len = bs.iter().map(Vec::len).sum();
                built = (words.saturating_add(len) <= MAX_ROM_WORDS).then_some(bs);
                len
            }
            Stage::Add(_) => TABLE,
        };
        pool_blocks.push(built);
    }
    if words > MAX_ROM_WORDS {
        return Err(ImportError::RomSize(words));
    }
    let mut r = Rom {
        words: Vec::with_capacity(words),
        stages: Vec::with_capacity(net.stages.len()),
        tables: Vec::with_capacity(net.stages.len()),
    };
    for (i, (s, built)) in net.stages.iter().zip(pool_blocks).enumerate() {
        let at = r.words.len() as u32;
        let words = match s {
            Stage::Layer(_) => None,
            Stage::MaxPool(_) => Some(Vec::new()),
            Stage::AvgPool(_) => Some(built.unwrap_or_default().concat()),
            Stage::Add(a) => Some(a.table()),
        };
        if let Some(t) = words {
            r.words.extend(t.iter().map(|v| *v as u32));
            let b = Bases {
                w: at,
                b: at,
                t: at,
            };
            r.stages.push((!t.is_empty()).then_some(b));
            r.tables.push(t);
            continue;
        }
        let Stage::Layer(l) = s else { continue };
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

/// The word names of value `v`: the input `x*` (0), a hidden buffer
/// `h<v-1>_*`, or the output `y*` (the last stage's).
fn value(net: &Net, v: usize) -> Vec<String> {
    let last = net.stages.len();
    let (prefix, n) = match v {
        0 => ("x".to_string(), net.stages[0].inputs()),
        v if v == last => ("y".to_string(), net.stages[v - 1].outputs()),
        v => (format!("h{}_", v - 1), net.stages[v - 1].outputs()),
    };
    (0..n).map(|i| format!("{prefix}{i}")).collect()
}

/// The store layout of `net`.
pub fn layout(net: &Net) -> Layout {
    let last = net.stages.len() - 1;
    let mut vars = value(net, 0);
    let input = 0..vars.len();
    for l in 0..last {
        vars.extend(value(net, l + 1));
    }
    let hidden = input.end..vars.len();
    vars.extend(value(net, last + 1));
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

pub(crate) struct ProcWriter<'a> {
    out: &'a mut String,
    first: bool,
}

impl<'a> ProcWriter<'a> {
    pub(crate) fn start(out: &'a mut String, name: Arguments<'_>) -> Self {
        let _ = write!(out, "\nprocedure {name}\n  ");
        Self { out, first: true }
    }

    pub(crate) fn next_stmt(&mut self) -> &mut String {
        if !self.first {
            self.out.push_str(";\n  ");
        }
        self.first = false;
        self.out
    }

    pub(crate) fn stmt(&mut self, args: Arguments<'_>) {
        let _ = self.next_stmt().write_fmt(args);
    }

    pub(crate) fn finish(self) {
        self.out.push('\n');
    }
}

/// The requantization of `acc` into the zero word `o` by the table at `t`.
pub(crate) fn write_requant(pw: &mut ProcWriter<'_>, o: &str, t: u32) {
    for s in (0..8).rev().map(|s| 1u32 << s) {
        let addr = t + s - 1;
        pw.stmt(format_args!("t ^= m[{o} + {addr}]"));
        pw.stmt(format_args!(
            "if !((acc ^ 0x80000000) < (t ^ 0x80000000)) then t ^= m[{o} + {addr}]; {o} += {s} else t ^= m[{o} + {addr}] fi {o} & {s}"
        ));
    }
    pw.stmt(format_args!("{o} -= 128"));
}

/// The `.rc` source of `net` over `rom`.
pub fn source(net: &Net, rom: &Rom, lay: &Layout) -> String {
    let mut cursor = net.stages[0].inputs();
    let mut starts = Vec::with_capacity(net.stages.len() + 2);
    starts.extend([0, cursor]);
    let mut mac_taps = 0usize;
    for s in &net.stages {
        cursor += s.outputs();
        starts.push(cursor);
        if let Stage::Layer(l) = s {
            let mult = l.conv.as_ref().map_or(1, |w| l.n / w.c_out.max(1));
            mac_taps = mac_taps.saturating_add(l.w.len().saturating_mul(mult));
        }
    }
    let layers_cap = (cursor - starts[1]).saturating_mul(1400).min(16 << 20);
    let mac_cap = mac_taps.saturating_mul(48);
    let mut out = String::with_capacity(layers_cap.saturating_add(mac_cap).min(64 << 20));
    let _ = writeln!(
        out,
        "// Generated by recant-onnx (issue #934) from an ONNX QDQ model; do not edit."
    );
    let _ = write!(out, "// Stages {}", net.stages[0].inputs());
    for s in &net.stages {
        let kind = match s {
            Stage::Layer(l) if l.conv.is_some() => "conv",
            Stage::Layer(_) => "dense",
            Stage::MaxPool(_) => "maxpool",
            Stage::AvgPool(p) if p.global => "globalavgpool",
            Stage::AvgPool(_) => "avgpool",
            Stage::Add(_) => "add",
        };
        let _ = write!(out, " -> {kind} {}", s.outputs());
    }
    out.push_str("; int8 words are two's complement.\n");
    let _ = writeln!(
        out,
        "// Tier 2 ROM (data memory, {} words, read only by `^= m[a]`):",
        rom.words.len()
    );
    for (i, b) in rom.stages.iter().enumerate() {
        match (b, &net.stages[i]) {
            (Some(b), Stage::Layer(_)) => {
                let _ = writeln!(
                    out,
                    "//   stage {i}: weights at {}, biases at {}, {STEPS}-step table at {}",
                    b.w, b.b, b.t
                );
            }
            (Some(b), _) => {
                let words = rom.tables[i].len();
                let _ = writeln!(out, "//   stage {i}: {words}-word table at {}", b.t);
            }
            (None, _) => {}
        }
    }
    out.push('\n');
    for chunk in lay.vars.chunks(16) {
        for (i, v) in chunk.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(v);
        }
        out.push('\n');
    }
    let mut layers = String::with_capacity(layers_cap);
    for (l, (stage, b)) in net.stages.iter().zip(&rom.stages).enumerate() {
        let ins = &lay.vars[starts[l]..starts[l + 1]];
        let outs = &lay.vars[starts[l + 1]..starts[l + 2]];
        let mut layer_pw = ProcWriter::start(&mut layers, format_args!("layer{l}"));
        match (stage, b) {
            (Stage::Layer(layer), Some(b)) => {
                let w = &rom.words[b.w as usize..b.w as usize + layer.w.len()];
                for (j, o) in outs.iter().enumerate() {
                    let mut mac_pw = ProcWriter::start(&mut out, format_args!("mac{l}_{j}"));
                    write_mac(&mut mac_pw, layer, j, w, *b, ins);
                    mac_pw.finish();
                    layer_pw.stmt(format_args!("call mac{l}_{j}"));
                    write_requant(&mut layer_pw, o, b.t);
                    layer_pw.stmt(format_args!("uncall mac{l}_{j}"));
                }
            }
            (Stage::MaxPool(win), _) => {
                let mut taps = Vec::with_capacity(win.kernel.iter().product());
                let mut cond = String::new();
                for (j, o) in outs.iter().enumerate() {
                    taps.clear();
                    win.for_each_pool_tap(j, |i| taps.push(ins[i].as_str()));
                    write_select(&mut layer_pw, o, &taps, &mut cond);
                }
            }
            (Stage::AvgPool(p), Some(b)) => {
                write_pool(&mut out, &mut layer_pw, p, (l, *b), ins, outs);
            }
            (Stage::Add(t), Some(b)) => {
                let [a, c] = t.inputs.map(|(v, _)| &lay.vars[starts[v]..starts[v + 1]]);
                for (j, o) in outs.iter().enumerate() {
                    write_lut2(&mut layer_pw, o, b.t, &a[j], &c[j]);
                }
            }
            // `rom` gives every layer, pool and Add its bases
            (_, None) => {}
        }
        layer_pw.finish();
    }
    out.push_str(&layers);
    let last = net.stages.len() - 1;
    let parked = || {
        lay.vars[lay.hidden.start..lay.hidden.end]
            .iter()
            .chain(&lay.vars[lay.scratch.clone()])
    };
    let mut infer = ProcWriter::start(&mut out, format_args!("infer"));
    for l in 0..=last {
        infer.stmt(format_args!("call layer{l}"));
    }
    for l in (0..last).rev() {
        infer.stmt(format_args!("uncall layer{l}"));
    }
    for v in parked() {
        infer.stmt(format_args!("parkz {v}"));
    }
    infer.finish();
    let mut main = ProcWriter::start(&mut out, format_args!("main"));
    main.stmt(format_args!("call infer"));
    for v in parked() {
        main.stmt(format_args!("wakez {v}"));
    }
    main.finish();
    out
}

/// Check `src` as the toolchain does: parse and check, lower to R-MIR,
/// R-MIR well-formedness and the park-flag check.
pub fn verify(src: &str) -> Result<(), ImportError> {
    let show = |ds: Vec<recant_ast::diag::Diagnostic>| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conv::Window;
    use crate::graph::{QLayer, QParams};
    use crate::pool::AvgPool;
    use crate::residual::QAdd;

    fn win1d() -> Window {
        Window {
            c_in: 1,
            c_out: 1,
            input: vec![2],
            output: vec![2],
            kernel: vec![2],
            strides: vec![1],
            pads: vec![1],
        }
    }

    fn qp(scale: f32, zero: i32) -> QParams {
        QParams { scale, zero }
    }

    #[test]
    fn streaming_source_matches_exact_rc_format_across_all_stage_kinds() {
        let p_step = AvgPool {
            window: win1d(),
            x: qp(0.25, 0),
            y: qp(0.25, 0),
            include_pad: false,
            global: false,
        };
        let p_lut = AvgPool {
            window: win1d(),
            x: qp(0.3, 0),
            y: qp(0.3, 0),
            include_pad: false,
            global: false,
        };
        let net = Net {
            input: qp(0.25, 0),
            stages: vec![
                Stage::Layer(QLayer {
                    w: vec![1, 0, -2, 3],
                    n: 2,
                    k: 2,
                    bias: vec![1, -1],
                    za: 0,
                    zw: 0,
                    zy: 0,
                    s_f32: 0.5,
                    relu: false,
                    conv: None,
                }),
                Stage::MaxPool(win1d()),
                Stage::AvgPool(p_step),
                Stage::AvgPool(p_lut.clone()),
                Stage::Add(QAdd {
                    inputs: [(4, qp(0.3, 0)), (1, qp(0.25, 0))],
                    y: qp(0.5, 0),
                    n: 2,
                }),
            ],
            output: qp(0.5, 0),
        };
        let r = rom(&net).expect("rom");
        let expected = p_lut.blocks(3).expect("blocks").concat();
        assert_eq!(r.tables[3], expected);
        let lay = layout(&net);
        let src = source(&net, &r, &lay);
        verify(&src).expect("valid");
        let checks = [
            "// Stages 2 -> dense 2 -> maxpool 2 -> avgpool 2 -> avgpool 2 -> add 2;",
            "\nprocedure mac0_0\n  acc ^= m[4];\n  t ^= m[0]; acc += x0 * t; t ^= m[0]\n",
            "\nprocedure mac0_1\n  acc ^= m[5];\n  t ^= m[2]; acc += x0 * t; t ^= m[2];\n  t ^= m[3]; acc += x1 * t; t ^= m[3]\n",
            "\nprocedure mac2_0\n  acc += h1_0\n",
            "\nprocedure mac2_1\n  acc += h1_0;\n  acc += h1_1\n",
            "\nprocedure layer1\n  h1_0 += h0_0;\n  if (h0_0 >=$ h0_1) then h1_1 += h0_0 else skip fi (h0_0 >=$ h0_1);\n  if (h0_1 >$ h0_0) then h1_1 += h0_1 else skip fi (h0_1 >$ h0_0)\n",
            "\nprocedure layer3\n  h3_0 ^= m[899 + h2_0];\n  h3_1 ^= m[33923 + h2_0 * 256 + h2_1]\n",
            "\nprocedure layer4\n  y0 ^= m[99459 + h3_0 * 256 + h0_0];\n  y1 ^= m[99459 + h3_1 * 256 + h0_1]\n",
            "\nprocedure infer\n  call layer0;\n  call layer1;\n  call layer2;\n  call layer3;\n  call layer4;\n  uncall layer3;\n  uncall layer2;\n  uncall layer1;\n  uncall layer0;\n  parkz h0_0;",
            "\nprocedure main\n  call infer;\n  wakez h0_0;",
        ];
        for needle in checks {
            assert!(src.contains(needle), "missing {needle:?}");
        }
        let m2 = src.find("\nprocedure mac2_1\n").expect("mac2_1");
        let l0 = src.find("\nprocedure layer0\n").expect("layer0");
        let inf = src.find("\nprocedure infer\n").expect("infer");
        let main = src.find("\nprocedure main\n").expect("main");
        assert!(m2 < l0 && l0 < inf && inf < main);
    }
}
