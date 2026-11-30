//! What `recant onnx` reports of a matched stage and of the graph's input
//! and output, as named [`Field`]s, which the table and the JSON
//! (`crate::onnx_json`) both render, in one order.

use recant_onnx::conv::Window;
use recant_onnx::graph::{QParams, Stage};
use recant_onnx::proto::{Dim, Value};
use recant_syntax::render::string;

/// One reported value.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    /// A count, an index or a zero point.
    Int(i64),
    /// A scale (f32, shortest round-trip, in exponent form).
    Float(f32),
    /// A flag.
    Bool(bool),
    /// Dims, strides or pads.
    Ints(Vec<usize>),
    /// A name.
    Text(String),
    /// A graph value's shape: each dim fixed or symbolic; `None` when the
    /// value states no shape.
    Shape(Option<Vec<Dim>>),
    /// A quantization: scale and zero point.
    Params(QParams),
    /// One input of a residual `Add`: its value (0 the int8 input, `v`
    /// stage `v - 1`'s output) and its params.
    Value(usize, QParams),
}

fn float_json(x: f32) -> String {
    match x.is_finite() {
        true => format!("{x:e}"),
        false => "null".into(),
    }
}

fn dim_json(d: &Dim) -> String {
    match d {
        Dim::Fixed(n) => n.to_string(),
        Dim::Symbolic(s) => string(s),
    }
}

fn dim_text(d: &Dim) -> String {
    match d {
        Dim::Fixed(n) => n.to_string(),
        Dim::Symbolic(s) if s.is_empty() => "?".into(),
        Dim::Symbolic(s) => s.clone(),
    }
}

fn list<T>(v: &[T], f: impl Fn(&T) -> String, sep: &str) -> String {
    v.iter().map(f).collect::<Vec<_>>().join(sep)
}

impl Field {
    /// As JSON.
    pub fn json(&self) -> String {
        match self {
            Field::Int(n) => n.to_string(),
            Field::Float(x) => float_json(*x),
            Field::Bool(b) => b.to_string(),
            Field::Ints(v) => format!("[{}]", list(v, usize::to_string, ",")),
            Field::Text(s) => string(s),
            Field::Shape(None) => "null".into(),
            Field::Shape(Some(d)) => format!("[{}]", list(d, dim_json, ",")),
            Field::Params(q) => {
                format!("{{\"scale\":{},\"zero\":{}}}", float_json(q.scale), q.zero)
            }
            Field::Value(v, q) => format!(
                "{{\"value\":{v},\"scale\":{},\"zero\":{}}}",
                float_json(q.scale),
                q.zero
            ),
        }
    }

    /// As the table writes it.
    pub fn text(&self) -> String {
        match self {
            Field::Int(n) => n.to_string(),
            Field::Float(x) => format!("{x:e}"),
            Field::Bool(b) => b.to_string(),
            Field::Ints(v) => format!("[{}]", list(v, usize::to_string, ", ")),
            Field::Text(s) => s.clone(),
            Field::Shape(None) => "unknown".into(),
            Field::Shape(Some(d)) => format!("[{}]", list(d, dim_text, ", ")),
            Field::Params(q) => format!("scale {:e} zero {}", q.scale, q.zero),
            Field::Value(v, q) => format!("value {v} scale {:e} zero {}", q.scale, q.zero),
        }
    }
}

/// Named fields.
pub type Fields = Vec<(&'static str, Field)>;

fn count(n: usize) -> Field {
    Field::Int(n as i64)
}

/// A window's fields: channels, spatial dims, kernel, strides and begin
/// pads.
fn window(w: &Window, out: &mut Fields) {
    out.extend([
        ("c_in", count(w.c_in)),
        ("c_out", count(w.c_out)),
        ("input", Field::Ints(w.input.clone())),
        ("output", Field::Ints(w.output.clone())),
        ("kernel", Field::Ints(w.kernel.clone())),
        ("strides", Field::Ints(w.strides.clone())),
        ("pads", Field::Ints(w.pads.clone())),
    ]);
}

/// A stage's op (`Conv`, `Gemm`, `MaxPool`, `AvgPool`, `Add`) and its
/// fields: its value counts, then its window and quantization.
pub fn stage(s: &Stage) -> (&'static str, Fields) {
    let mut f: Fields = vec![
        ("inputs", count(s.inputs())),
        ("outputs", count(s.outputs())),
    ];
    let op = match s {
        Stage::Layer(l) => {
            if let Some(w) = &l.conv {
                window(w, &mut f);
            }
            f.extend([
                ("weights", count(l.w.len())),
                ("za", Field::Int(l.za.into())),
                ("zw", Field::Int(l.zw.into())),
                ("zy", Field::Int(l.zy.into())),
                ("scale", Field::Float(l.s_f32)),
                ("relu", Field::Bool(l.relu)),
            ]);
            match l.conv {
                Some(_) => "Conv",
                None => "Gemm",
            }
        }
        Stage::MaxPool(w) => {
            window(w, &mut f);
            "MaxPool"
        }
        Stage::AvgPool(p) => {
            window(&p.window, &mut f);
            f.extend([
                ("x", Field::Params(p.x)),
                ("y", Field::Params(p.y)),
                ("include_pad", Field::Bool(p.include_pad)),
                ("global", Field::Bool(p.global)),
            ]);
            "AvgPool"
        }
        Stage::Add(a) => {
            let [(i, x), (k, y)] = a.inputs;
            f.extend([
                ("a", Field::Value(i, x)),
                ("b", Field::Value(k, y)),
                ("y", Field::Params(a.y)),
            ]);
            "Add"
        }
    };
    (op, f)
}

/// The graph value `v`'s fields: its name, its shape, the quantization
/// at that end of the chain and its store words.
pub fn io(v: &Value, q: QParams, words: usize) -> Fields {
    vec![
        ("name", Field::Text(v.name.clone())),
        ("shape", Field::Shape(v.shape.clone())),
        ("quant", Field::Params(q)),
        ("words", count(words)),
    ]
}

/// `fields` as one JSON object.
pub fn object(fields: &[(&str, Field)]) -> String {
    let kv = |(k, v): &(&str, Field)| format!("{}:{}", string(k), v.json());
    format!("{{{}}}", list(fields, kv, ","))
}

/// `fields` as the table's `key value` pairs.
pub fn pairs(fields: &[(&str, Field)]) -> String {
    list(fields, |(k, v)| format!("{k} {}", v.text()), "  ")
}
