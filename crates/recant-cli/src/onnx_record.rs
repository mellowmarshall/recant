//! An ONNX Runtime record (`crates/recant-onnx/data/*_ort.tsv`) as
//! `recant onnx --verify-ort` reads it: `#` lines are its provenance and
//! are skipped; the first other line names the tab-separated columns,
//! `kind id label x T0 .. Tn logits`, where `x` is the float input, `T0`
//! ORT's `QuantizeLinear` of it, `T1 .. Tn` each stage's int8 output and
//! `logits` the float `DequantizeLinear` output; every later line is one
//! row, each tensor a comma-separated list.

/// One row of a record.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The float input.
    pub x: Vec<f32>,
    /// ORT's int8 tensors: the input's `QuantizeLinear`, then each stage's
    /// output.
    pub q: Vec<Vec<i32>>,
    /// ORT's float output.
    pub y: Vec<f32>,
}

/// A record read against a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// The int8 tensor columns' names, in order (`T0 .. Tn`).
    pub tensors: Vec<String>,
    /// The rows, in file order.
    pub rows: Vec<Row>,
}

/// The columns before the int8 tensors.
const HEAD: [&str; 4] = ["kind", "id", "label", "x"];
/// The last column.
const TAIL: &str = "logits";

/// Read the record `text` against a model whose values have the lengths
/// `lens` (the input, then each stage's output); `Err` says what does not
/// fit, by row (from 0) and column.
pub fn read(text: &str, lens: &[usize]) -> Result<Record, String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let header: Vec<&str> = lines
        .next()
        .ok_or("no column header")?
        .split('\t')
        .collect();
    let n = header.len();
    if n < HEAD.len() + 2 || header[..HEAD.len()] != HEAD || header[n - 1] != TAIL {
        return Err(format!(
            "the column header is not `kind id label x T0 .. Tn logits`: {:?}",
            header.join(" ")
        ));
    }
    let tensors: Vec<String> = header[HEAD.len()..n - 1]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if tensors.len() != lens.len() {
        return Err(format!(
            "{} int8 tensor columns; the model has {} values (its input and {} stages)",
            tensors.len(),
            lens.len(),
            lens.len() - 1
        ));
    }
    let mut rows = Vec::new();
    for (r, line) in lines.enumerate() {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() != n {
            return Err(format!("row {r}: {} columns, not {n}", c.len()));
        }
        let at = |i: usize, want: usize| -> Result<&str, String> {
            let got = c[i].split(',').count();
            match got == want {
                true => Ok(c[i]),
                false => Err(format!(
                    "row {r} column {}: {got} values, not {want}",
                    header[i]
                )),
            }
        };
        let floats = |i: usize, want: usize| -> Result<Vec<f32>, String> {
            let parse = |v: &str| {
                v.parse::<f32>()
                    .map_err(|e| format!("row {r} column {}: {v:?}: {e}", header[i]))
            };
            at(i, want)?.split(',').map(parse).collect()
        };
        let mut q = Vec::new();
        for (k, len) in lens.iter().enumerate() {
            let i = HEAD.len() + k;
            let parse = |v: &str| match v.parse::<i32>() {
                Ok(q) if (-128..=127).contains(&q) => Ok(q),
                _ => Err(format!(
                    "row {r} column {}: {v:?} is not an int8",
                    header[i]
                )),
            };
            q.push(
                at(i, *len)?
                    .split(',')
                    .map(parse)
                    .collect::<Result<_, _>>()?,
            );
        }
        rows.push(Row {
            x: floats(3, lens[0])?,
            q,
            y: floats(n - 1, lens[lens.len() - 1])?,
        });
    }
    match rows.is_empty() {
        true => Err("no data row".into()),
        false => Ok(Record { tensors, rows }),
    }
}
