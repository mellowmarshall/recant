//! `recant onnx --verify-ort`: an imported model against an ONNX Runtime
//! record ([`crate::onnx_record`]), bit for bit.
//!
//! - **The golden, every row**: `recant_onnx::requant::quantize` of the
//!   float input against ORT's `QuantizeLinear` (`T0`), then
//!   `recant_onnx::requant::values` (each stage from the golden's own
//!   previous value) against each stage's int8 output (`T1 .. Tn`), and
//!   `dequantize` of the last against ORT's float output, compared as f32
//!   bits.
//! - **R-MIR, one row** (`--row N`, from ORT's `T0`): the emitted program
//!   (`main`) forward, then backward from its end, on the R-MIR
//!   interpreter: the output words are ORT's last tensor, the input and the
//!   ROM are kept, every hidden and scratch word is 0, the backward run
//!   gives back the start store in as many steps; and `infer` alone as the
//!   entry, forward and back: it ends with every hidden and scratch word
//!   parked NullZero and every other word live, and its backward run wakes
//!   them and gives back the start.
//!
//! Each disagreement is a [`Miss`]: its row, its check, the tensor or
//! word, the first index that differs, both values and how many differ.

use crate::onnx_record::{Record, Row};
use recant_mir::interp::{self, State};
use recant_mir::ir::{Dir, Module, Proc};
use recant_mir::wf::Checked;
use recant_onnx::Imported;
use recant_onnx::requant::{dequantize, quantize, values};
use recant_syntax::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};

/// One disagreement with the record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Miss {
    /// The record's data row, from 0.
    pub row: usize,
    /// The check: `golden`, or `rmir_` and what the R-MIR run states.
    pub check: &'static str,
    /// The tensor column, or the store word's variable (`m[i]`, a ROM word).
    pub what: String,
    /// The first index that differs.
    pub index: usize,
    /// What the record (or the start store) has there.
    pub want: String,
    /// What recant gives there.
    pub got: String,
    /// How many indices differ.
    pub count: usize,
}

/// The verdict against a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    /// The record file.
    pub record: String,
    /// Its data rows, each checked by the golden.
    pub rows: usize,
    /// The values the golden compared: every int8 tensor and float output.
    pub values: usize,
    /// The row run on R-MIR.
    pub row: usize,
    /// The forward and backward steps of `main` on that row.
    pub steps: (u64, u64),
    /// Every disagreement; none when the model matches the record.
    pub misses: Vec<Miss>,
}

impl Verified {
    /// No disagreement.
    pub fn ok(&self) -> bool {
        self.misses.is_empty()
    }
}

/// Push the disagreement of `got` with `want` (rendered by `show`), when
/// they differ anywhere (a longer side differs at each extra index).
fn diff<T: PartialEq>(
    out: &mut Vec<Miss>,
    (row, check): (usize, &'static str),
    what: &str,
    want: &[T],
    got: &[T],
    show: impl Fn(Option<&T>) -> String,
) {
    let n = want.len().max(got.len());
    let differs = |i: &usize| want.get(*i) != got.get(*i);
    let Some(index) = (0..n).find(differs) else {
        return;
    };
    out.push(Miss {
        row,
        check,
        what: what.to_string(),
        index,
        want: show(want.get(index)),
        got: show(got.get(index)),
        count: (0..n).filter(differs).count(),
    });
}

fn int(v: Option<&i32>) -> String {
    v.map_or("none".into(), i32::to_string)
}

fn float(v: Option<&u32>) -> String {
    v.map_or("none".into(), |b| format!("{:e}", f32::from_bits(*b)))
}

/// The golden on row `r`; the values compared.
fn golden(m: &Imported, rec: &Record, r: usize, row: &Row, out: &mut Vec<Miss>) -> usize {
    let net = &m.net;
    let quantized = row
        .x
        .iter()
        .map(|x| quantize(*x, net.input.scale, net.input.zero));
    let vals = values(net, &quantized.collect::<Vec<_>>());
    for (k, (got, want)) in vals.iter().zip(&row.q).enumerate() {
        diff(out, (r, "golden"), &rec.tensors[k], want, got, int);
    }
    let last = vals.last().map_or(&[][..], Vec::as_slice);
    let deq = |q: &i32| dequantize(*q, net.output.scale, net.output.zero).to_bits();
    let got: Vec<u32> = last.iter().map(deq).collect();
    let want: Vec<u32> = row.y.iter().map(|y| y.to_bits()).collect();
    diff(out, (r, "golden"), "logits", &want, &got, float);
    row.q.iter().map(Vec::len).sum::<usize>() + row.y.len()
}

/// `m`'s module with `infer` as its entry: `main` without its `wakez`s,
/// which the park check refuses (`main` must end live) and the
/// interpreter runs.
pub fn infer_alone(md: &Module) -> Option<Module> {
    let infer = md.procs.iter().find(|p| p.name == "infer")?;
    let mut alone = md.clone();
    alone.main = Proc {
        borrowed: Vec::new(),
        name: md.main.name.clone(),
        blocks: infer.blocks.clone(),
    };
    Some(alone)
}

/// A store word's name: its variable, or `m[i]` for a ROM word.
fn word_name(vars: &[String], i: usize) -> String {
    let n = vars.len();
    vars.get(i)
        .cloned()
        .unwrap_or_else(|| format!("m[{}]", i - n))
}

/// Run `c` from `start` in `dir`; its end state and steps, or a miss
/// naming the stop.
fn run(
    c: &Checked,
    dir: Dir,
    start: State,
    at: (usize, &'static str),
) -> Result<(State, u64), Miss> {
    let mut steps = 0u64;
    let end = interp::run_seen(c, dir, DEFAULT_FUEL, DEFAULT_BUDGET, start, |_| steps += 1);
    end.map(|s| (s, steps)).map_err(|e| Miss {
        row: at.0,
        check: at.1,
        what: "the run".into(),
        index: 0,
        want: "a finished run".into(),
        got: format!("stop {}", e.name()),
        count: 1,
    })
}

/// Push the first store word where `got` differs from `want`, with
/// indices offset by `base` in the flat store.
fn words_from(
    vars: &[String],
    out: &mut Vec<Miss>,
    at: (usize, &'static str),
    base: usize,
    want: &[u32],
    got: &[u32],
) {
    let n = want.len().max(got.len());
    let differs = |i: &usize| want.get(*i) != got.get(*i);
    if let Some(i) = (0..n).find(differs) {
        let show = |v: Option<&u32>| v.map_or("none".into(), u32::to_string);
        out.push(Miss {
            row: at.0,
            check: at.1,
            what: word_name(vars, base + i),
            index: base + i,
            want: show(want.get(i)),
            got: show(got.get(i)),
            count: (0..n).filter(differs).count(),
        });
    }
}

/// Push the first store word where `got` differs from `want`.
fn words(m: &Imported, out: &mut Vec<Miss>, at: (usize, &'static str), want: &[u32], got: &[u32]) {
    words_from(&m.layout.vars, out, at, 0, want, got);
}

/// Row `r` on R-MIR: `main` (`c`) and `infer` alone (`alone`), each
/// forward and back; the forward and backward steps of `main`.
fn on_rmir(
    m: &Imported,
    c: &Checked,
    alone: &Checked,
    r: usize,
    row: &Row,
    out: &mut Vec<Miss>,
) -> (u64, u64) {
    let lay = &m.layout;
    let start = lay.store(&row.q[0], &m.rom);
    let n = lay.vars.len();
    let state = || State::flat(n, &start).expect("the store has every variable");
    let (end, f) = match run(c, Dir::Forward, state(), (r, "rmir_forward")) {
        Ok(x) => x,
        Err(e) => {
            out.push(e);
            return (0, 0);
        }
    };
    let w = end.words();
    let want: Vec<i32> = row.q.last().cloned().unwrap_or_default();
    let got: Vec<i32> = w[lay.output.clone()].iter().map(|v| *v as i32).collect();
    diff(out, (r, "rmir_output"), "output", &want, &got, int);
    words_from(
        &lay.vars,
        out,
        (r, "rmir_kept"),
        lay.input.start,
        &start[lay.input.clone()],
        &w[lay.input.clone()],
    );
    words_from(&lay.vars, out, (r, "rmir_kept"), n, &m.rom.words, &w[n..]);
    let zeroed: Vec<usize> = lay.hidden.clone().chain(lay.scratch.clone()).collect();
    let zero_words = |w: &[u32]| zeroed.iter().map(|i| w[*i]).collect::<Vec<_>>();
    let nonzero = zeroed.iter().find(|i| w[**i] != 0);
    if let Some(i) = nonzero {
        let count = zero_words(&w).iter().filter(|v| **v != 0).count();
        out.push(Miss {
            row: r,
            check: "rmir_zero",
            what: word_name(&lay.vars, *i),
            index: *i,
            want: "0".into(),
            got: w[*i].to_string(),
            count,
        });
    }
    let b = match run(c, Dir::Backward, end, (r, "rmir_backward")) {
        Ok((back, b)) => {
            words(m, out, (r, "rmir_backward"), &start, &back.words());
            if b != f {
                let (want, got) = (f.to_string(), b.to_string());
                let what = "steps".to_string();
                let (index, count, check) = (0, 1, "rmir_backward");
                out.push(Miss {
                    row: r,
                    check,
                    what,
                    index,
                    want,
                    got,
                    count,
                });
            }
            b
        }
        Err(e) => {
            out.push(e);
            0
        }
    };
    parked(m, alone, r, state(), &start, out);
    (f, b)
}

/// `infer` alone on row `r` from `start`: it parks exactly the hidden and
/// scratch words NullZero, and its backward run wakes them and gives back
/// the start.
fn parked(
    m: &Imported,
    alone: &Checked,
    r: usize,
    state: State,
    start: &[u32],
    out: &mut Vec<Miss>,
) {
    let lay = &m.layout;
    let Ok((end, _)) = run(alone, Dir::Forward, state, (r, "rmir_park")).map_err(|e| out.push(e))
    else {
        return;
    };
    let should = |v: usize| (lay.hidden.contains(&v) || lay.scratch.contains(&v)).then_some(true);
    let want: Vec<Option<bool>> = (0..lay.vars.len()).map(should).collect();
    let park = |p: Option<&Option<bool>>| match p {
        Some(Some(true)) => "parked NullZero".to_string(),
        Some(Some(false)) => "parked".to_string(),
        Some(None) => "live".to_string(),
        None => "none".to_string(),
    };
    let got = end.parks();
    let mut ms = Vec::new();
    diff(&mut ms, (r, "rmir_park"), "parks", &want, &got, park);
    for mut miss in ms {
        miss.what = word_name(&lay.vars, miss.index);
        out.push(miss);
    }
    if let Ok((back, _)) = run(alone, Dir::Backward, end, (r, "rmir_park")).map_err(|e| out.push(e))
    {
        words(m, out, (r, "rmir_park"), start, &back.words());
        let live = vec![None; lay.vars.len()];
        diff(
            out,
            (r, "rmir_park"),
            "parks after backward",
            &live,
            &back.parks(),
            park,
        );
    }
}

/// `m` against the record `rec` (from the file `record`): the golden on
/// every row, and row `row` on R-MIR (`c` the emitted program, `alone`
/// with `infer` as its entry).
pub fn verify(
    m: &Imported,
    c: &Checked,
    alone: &Checked,
    record: &str,
    rec: &Record,
    row: usize,
) -> Verified {
    let mut misses = Vec::new();
    let mut values = 0;
    for (r, data) in rec.rows.iter().enumerate() {
        values += golden(m, rec, r, data, &mut misses);
    }
    let steps = on_rmir(m, c, alone, row, &rec.rows[row], &mut misses);
    Verified {
        record: record.to_string(),
        rows: rec.rows.len(),
        values,
        row,
        steps,
        misses,
    }
}

#[cfg(test)]
mod tests {
    use super::{word_name, words_from};

    #[test]
    fn word_name_handles_var_and_rom_indices_without_underflow() {
        let vars = vec!["x0".into(), "y0".into(), "acc".into()];
        assert_eq!(word_name(&vars, 0), "x0");
        assert_eq!(word_name(&vars, 2), "acc");
        assert_eq!(word_name(&vars, 3), "m[0]");
        assert_eq!(word_name(&vars, 6), "m[3]");
    }

    #[test]
    fn words_from_names_var_and_rom_misses_at_flat_store_index() {
        let vars = vec!["x0".into(), "y0".into(), "acc".into()];
        let mut misses = Vec::new();
        words_from(&vars, &mut misses, (0, "rmir_kept"), 0, &[10], &[11]);
        words_from(&vars, &mut misses, (0, "rmir_kept"), 3, &[5, 6], &[5, 9]);
        assert_eq!(misses.len(), 2);
        assert_eq!(misses[0].what, "x0");
        assert_eq!(misses[0].index, 0);
        assert_eq!(misses[1].what, "m[1]");
        assert_eq!(misses[1].index, 4);
    }
}
