//! The `--json` form of `recant onnx` (`crate::onnx`): one object on one
//! line, keys in this order, every string escaped by
//! `recant_syntax::render::string`, every scale an f32 in shortest
//! round-trip exponent form:
//!
//! `{"ok", "file", "input": IO, "output": IO, "stages": [{"index", "op",
//! "inputs", "outputs", ...}], "rom_words", "store": {"vars", "input",
//! "hidden", "output", "scratch"}, "wf_ok", "emit_rc": PATH | null,
//! "verify": null | {"record", "rows", "values", "row", "steps":
//! {"forward", "backward"}, "ok", "misses": [{"row", "check", "what",
//! "index", "want", "got", "count"}]}}`
//!
//! `IO` is `{"name", "shape": [N | "SYMBOL"] | null, "quant": {"scale",
//! "zero"}, "words"}`. A stage's further keys are its op's
//! (`crate::onnx_fields::stage`): a `Conv`, `MaxPool` or `AvgPool` its
//! window (`c_in`, `c_out`, `input`, `output`, `kernel`, `strides`,
//! `pads`); a `Conv` or `Gemm` `weights`, `za`, `zw`, `zy`, `scale` (the
//! requantization scale) and `relu`; an `AvgPool` `x`, `y`, `include_pad`
//! and `global`; an `Add` `a`, `b` (`{"value", "scale", "zero"}`) and `y`.
//! A miss's `want` and `got` are strings (`crate::onnx_verify::Miss`).
//! `ok` is false exactly when `verify.ok` is.

use crate::onnx::Report;
use crate::onnx_fields::{Field, object, stage};
use crate::onnx_verify::{Miss, Verified};
use recant_syntax::render::string;

fn miss(m: &Miss) -> String {
    format!(
        "{{\"row\":{},\"check\":{},\"what\":{},\"index\":{},\"want\":{},\"got\":{},\"count\":{}}}",
        m.row,
        string(m.check),
        string(&m.what),
        m.index,
        string(&m.want),
        string(&m.got),
        m.count
    )
}

fn verified(v: &Verified) -> String {
    let misses: Vec<String> = v.misses.iter().map(miss).collect();
    format!(
        "{{\"record\":{},\"rows\":{},\"values\":{},\"row\":{},\"steps\":{{\"forward\":{},\"backward\":{}}},\"ok\":{},\"misses\":[{}]}}",
        string(&v.record),
        v.rows,
        v.values,
        v.row,
        v.steps.0,
        v.steps.1,
        v.ok(),
        misses.join(",")
    )
}

/// The report as one JSON line.
pub fn json(r: &Report) -> String {
    let stages: Vec<String> = (r.m.net.stages.iter().enumerate())
        .map(|(i, s)| {
            let (op, fields) = stage(s);
            let mut all = vec![
                ("index", Field::Int(i as i64)),
                ("op", Field::Text(op.into())),
            ];
            all.extend(fields);
            object(&all)
        })
        .collect();
    let lay = &r.m.layout;
    let store = format!(
        "{{\"vars\":{},\"input\":{},\"hidden\":{},\"output\":{},\"scratch\":{}}}",
        lay.vars.len(),
        lay.input.len(),
        lay.hidden.len(),
        lay.output.len(),
        lay.scratch.len()
    );
    format!(
        "{{\"ok\":{},\"file\":{},\"input\":{},\"output\":{},\"stages\":[{}],\"rom_words\":{},\"store\":{store},\"wf_ok\":true,\"emit_rc\":{},\"verify\":{}}}\n",
        r.ok(),
        string(r.file),
        object(&r.input),
        object(&r.output),
        stages.join(","),
        r.m.rom.words.len(),
        r.emit_rc.map_or("null".into(), string),
        r.verified.as_ref().map_or("null".into(), verified)
    )
}
