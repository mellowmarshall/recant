//! `recant onnx FILE.onnx` (#977, slice 4 of #47): a QDQ-quantized ONNX
//! model through `recant_onnx::import`, which matches it and emits the
//! `.rc` program and its ROM (and checks the program through the
//! toolchain); then the program parsed, checked and lowered again here and
//! its R-MIR checked well formed (`recant_mir::wf`), so every report is of
//! a program this run checked.
//!
//! The report: the graph's input and output (shape, quantization, store
//! words), each stage ([`crate::onnx_fields::stage`]), the ROM's words and
//! the store's layout. `--emit-rc PATH` writes the checked source to PATH.
//! `--verify-ort RECORD` checks the model against an ONNX Runtime record
//! ([`crate::onnx_verify`]). `--json` is `crate::onnx_json`'s form.
//!
//! Exits: 0 when every check passes; 1 when a check against the record
//! fails, or the model is refused (the importer's reason); 2 for a record
//! that does not fit the model or a `--row` outside it; 7 for a file that
//! cannot be read or written; 8 when the emitted program fails a check (a
//! bug).

use crate::args_onnx::OnnxCmd;
use crate::exit::Exit;
use crate::onnx_fields::{Fields, io, pairs, stage};
use crate::onnx_record;
use crate::onnx_verify::{Verified, infer_alone, verify};
use crate::stages::{fail, say};
use recant_mir::wf::{self, Checked};
use recant_onnx::Imported;
use recant_onnx::proto::Value;

/// What `recant onnx` reports.
pub struct Report<'a> {
    /// The model file.
    pub file: &'a str,
    /// The graph input's fields.
    pub input: Fields,
    /// The graph output's fields.
    pub output: Fields,
    /// The imported model.
    pub m: &'a Imported,
    /// Where the source was written.
    pub emit_rc: Option<&'a str>,
    /// The verdict against the record.
    pub verified: Option<Verified>,
}

impl Report<'_> {
    /// Every check passed.
    pub fn ok(&self) -> bool {
        self.verified.as_ref().is_none_or(Verified::ok)
    }
}

/// The emitted program's R-MIR, checked: refused as a compiler bug.
fn checked<T>(file: &str, what: &str, r: Result<T, String>) -> Result<T, Exit> {
    r.map_err(|e| fail(Exit::Internal, format!("{file}: {what}: {e}")))
}

/// The graph's input (the one that is not an initializer) and output.
fn ends(m: &recant_onnx::proto::Model) -> Option<(&Value, &Value)> {
    let g = &m.graph;
    let init = |v: &&Value| g.initializers.iter().any(|t| t.name == v.name);
    let input = g.inputs.iter().find(|v| !init(v))?;
    Some((input, g.outputs.first()?))
}

/// `recant onnx`.
pub fn command(c: &OnnxCmd) -> Result<Exit, Exit> {
    let file = c.file.as_str();
    let bytes = std::fs::read(file).map_err(|e| fail(Exit::Io, format!("{file}: {e}")))?;
    let refused = |e: recant_onnx::ImportError| {
        fail(
            Exit::Diagnostics,
            format!("{file}: the model is refused: {e}"),
        )
    };
    let model = recant_onnx::proto::model(&bytes).map_err(refused)?;
    let m = recant_onnx::import(&bytes).map_err(refused)?;
    let (x, y) = checked(
        file,
        "the graph",
        ends(&model).ok_or("no input or output".into()),
    )?;
    let diags = |ds: Vec<recant_syntax::diag::Diagnostic>| format!("{} diagnostics", ds.len());
    let p = checked(
        file,
        "the emitted program",
        recant_syntax::parse_checked(&m.source).map_err(diags),
    )?;
    let md = checked(
        file,
        "the lowering",
        recant_mir::lower::lower(&p).map_err(diags),
    )?;
    let alone = checked(
        file,
        "infer",
        infer_alone(&md).ok_or("no procedure infer".into()),
    )?;
    let wf_err = |es: Vec<wf::WfError>| es.first().map(ToString::to_string).unwrap_or_default();
    let cm = checked(file, "R-MIR", wf::check(&md).map_err(wf_err))?;
    let ca = checked(
        file,
        "R-MIR of infer alone",
        wf::check(&alone).map_err(wf_err),
    )?;
    if let Some(out) = &c.emit_rc {
        std::fs::write(out, &m.source).map_err(|e| fail(Exit::Io, format!("{out}: {e}")))?;
    }
    let verified = match &c.verify_ort {
        Some(rec) => Some(against(&m, (&cm, &ca), rec, c.row)?),
        None => None,
    };
    let lay = &m.layout;
    let r = Report {
        file,
        input: io(x, m.net.input, lay.input.len()),
        output: io(y, m.net.output, lay.output.len()),
        m: &m,
        emit_rc: c.emit_rc.as_deref(),
        verified,
    };
    let text = match c.json {
        true => crate::onnx_json::json(&r),
        false => table(&r),
    };
    say(&text)?;
    Ok([Exit::Diagnostics, Exit::Ok][usize::from(r.ok())])
}

/// `m` against the record file `rec`, row `row` on R-MIR.
fn against(
    m: &Imported,
    (cm, ca): (&Checked, &Checked),
    rec: &str,
    row: usize,
) -> Result<Verified, Exit> {
    let text = crate::stages::read(rec)?;
    let mut lens = vec![m.layout.input.len()];
    lens.extend(m.net.stages.iter().map(|s| s.outputs()));
    let record =
        onnx_record::read(&text, &lens).map_err(|e| fail(Exit::Usage, format!("{rec}: {e}")))?;
    let n = record.rows.len();
    if row >= n {
        let last = n - 1;
        return Err(fail(
            Exit::Usage,
            format!("--row {row}: {rec} has {n} data rows, 0 to {last}"),
        ));
    }
    Ok(verify(m, cm, ca, rec, &record, row))
}

/// The report as the table.
fn table(r: &Report) -> String {
    let (m, lay) = (r.m, &r.m.layout);
    let mut o = format!(
        "{}: {} stages, ROM {} words, store {} words ({} input, {} hidden, {} output, {} scratch), R-MIR well formed\n",
        r.file,
        m.net.stages.len(),
        m.rom.words.len(),
        lay.vars.len(),
        lay.input.len(),
        lay.hidden.len(),
        lay.output.len(),
        lay.scratch.len()
    );
    o += &format!("  input   {}\n", pairs(&r.input));
    o += &format!("  output  {}\n", pairs(&r.output));
    for (i, s) in m.net.stages.iter().enumerate() {
        let (op, f) = stage(s);
        o += &format!("  stage {i}  {op}  {}\n", pairs(&f));
    }
    if let Some(out) = r.emit_rc {
        o += &format!("{}: wrote {out} ({} bytes)\n", r.file, m.source.len());
    }
    if let Some(v) = &r.verified {
        o += &format!(
            "{}: golden: {} rows, {} values; R-MIR row {}: forward {} steps, backward {} steps\n",
            v.record, v.rows, v.values, v.row, v.steps.0, v.steps.1
        );
        for x in &v.misses {
            o += &format!(
                "  row {} {} {}[{}]: want {}, got {} ({} differ)\n",
                x.row, x.check, x.what, x.index, x.want, x.got, x.count
            );
        }
    }
    let verdict = ["FAILED", "ok"][usize::from(r.ok())];
    o += &format!("{}: {verdict}\n", r.file);
    o
}
