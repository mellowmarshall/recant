//! Exact moment reduction, reversible bitwise square root and affine lookup.

use crate::ImportError;
use crate::emit::{Bases, MAX_ROM_WORDS, ProcWriter};
use crate::emit_linear::write_requant_proc;
use crate::emit_multi_head::{Writer, layout};
use crate::norm::{Kind, Norm, NormProgram};
use crate::requant::{STEPS, thresholds_by};
use std::collections::HashMap;

fn stats(out: &mut String, tag: &str, norm: &Norm, tok: usize, row: &[String]) {
    let mut pw = ProcWriter::start(out, format_args!("{tag}_stats_{tok}"));
    let d = row.len();
    let p = norm.precision();
    for v in row {
        let z = norm.input.zero;
        let x = format!("({v} - ({z}))");
        if norm.kind == Kind::Layer {
            pw.stmt(format_args!("nsum += {x}"));
        }
        pw.stmt(format_args!("nsq += {x} * {x}"));
    }
    pw.stmt(format_args!(
        "nvar += ((nsq * {d}) - (nsum * nsum)) * {} + {}",
        p * p,
        norm.floor()
    ));
    pw.finish();
}

/// The candidate fits in u16, so its square fits an unsigned word.
/// Each exit bit records the decision needed to undo that step.
fn reciprocal(out: &mut String, tag: &str) {
    let mut pw = ProcWriter::start(out, format_args!("{tag}_recip"));
    for b in (0..16).rev() {
        let bit = 1 << b;
        pw.stmt(format_args!("if ((nroot + {bit}) * (nroot + {bit}) <= nvar) then nroot += {bit} else skip fi (nroot & {bit})"));
    }
    pw.stmt(format_args!("ninv += 16777216 / nroot"));
    pw.finish();
}

impl Writer {
    pub(crate) fn normalize(
        &mut self,
        tag: &str,
        norm: &Norm,
        src: &[String],
        dst: &[String],
    ) -> Result<(), ImportError> {
        let d = norm.gain.len();
        let p = norm.precision();
        let mut tables = HashMap::new();
        let mut columns = vec![];
        for j in 0..d {
            let key = (norm.gain[j].abs().to_bits(), norm.bias[j].to_bits());
            if let Some(&idx) = tables.get(&key) {
                columns.push(idx);
                continue;
            }
            let next = self.rom.words.len() + STEPS;
            if next > MAX_ROM_WORDS {
                return Err(ImportError::RomSize(next));
            }
            let t = self.rom.words.len() as u32;
            let table = thresholds_by(|v| norm.affine(j, v), (-i32::MAX, i32::MAX - 1));
            self.rom.words.extend(table.iter().map(|&v| v as u32));
            self.rom.stages.push(Some(Bases { w: t, b: t, t }));
            self.rom.tables.push(table);
            write_requant_proc(&mut self.macs, &format!("{tag}_affine_{j}"), "q", t);
            columns.push(j);
            tables.insert(key, j);
        }
        reciprocal(&mut self.macs, tag);
        let mut pw = ProcWriter::start(&mut self.procs, format_args!("{tag}_norm"));
        for (tok, (row, out)) in src.chunks_exact(d).zip(dst.chunks_exact(d)).enumerate() {
            stats(&mut self.macs, tag, norm, tok, row);
            pw.stmt(format_args!("call {tag}_stats_{tok}"));
            pw.stmt(format_args!("call {tag}_recip"));
            for (j, (v, y)) in row.iter().zip(out).enumerate() {
                let z = norm.input.zero;
                let term = format!("((({v} - ({z})) * {d}) - nsum) * {p} * ninv");
                let (add, sub) = if norm.gain[j] < 0.0 {
                    ("-", "+")
                } else {
                    ("+", "-")
                };
                let idx = columns[j];
                pw.stmt(format_args!("acc {add}= {term}"));
                pw.stmt(format_args!("call {tag}_affine_{idx}"));
                pw.stmt(format_args!("{y} += q"));
                pw.stmt(format_args!("uncall {tag}_affine_{idx}"));
                pw.stmt(format_args!("acc {sub}= {term}"));
            }
            pw.stmt(format_args!("uncall {tag}_recip"));
            pw.stmt(format_args!("uncall {tag}_stats_{tok}"));
        }
        pw.finish();
        self.steps.push(format!("call {tag}_norm"));
        Ok(())
    }
}

pub(crate) fn lower(norm: &Norm) -> Result<NormProgram, ImportError> {
    norm.validate()?;
    let layout = layout(norm.tokens * norm.gain.len(), 0, 0, false, true);
    let mut writer = Writer::new();
    writer.normalize(
        "n",
        norm,
        &layout.vars[layout.input.clone()],
        &layout.vars[layout.output.clone()],
    )?;
    let (source, rom) = writer.finish(&layout)?;
    Ok(NormProgram {
        source,
        rom,
        layout,
        norm: norm.clone(),
    })
}
