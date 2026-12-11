//! The flags of `recant onnx` (`crate::onnx`), read by `crate::args::parse`
//! like every other command's: each at most once, a value flag with its
//! value. `--row` needs `--verify-ort`.

use recant_ast::runs::word;

/// The flags `onnx` takes; those that take a value end in `=`.
pub const FLAGS: &[&str] = &["--json", "--emit-rc=", "--verify-ort=", "--row="];

/// `onnx FILE.onnx ...` (`crate::onnx`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnnxCmd {
    /// The ONNX model.
    pub file: String,
    /// The report as JSON on stdout.
    pub json: bool,
    /// Where to write the emitted `.rc` source.
    pub emit_rc: Option<String>,
    /// The ONNX Runtime record to check the model against.
    pub verify_ort: Option<String>,
    /// The record's data row (from 0) to run on R-MIR.
    pub row: usize,
}

/// The `onnx` command from its file and flag values (`val`, `None` when a
/// flag is not given; `json`, whether `--json` is).
pub fn onnx<'a>(
    file: String,
    json: bool,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<OnnxCmd, String> {
    let row = match (val("--row"), val("--verify-ort")) {
        (Some(_), None) => return Err("`--row` is for --verify-ort".into()),
        (Some(v), Some(_)) => word(v).map_err(|e| format!("--row: {e}"))? as usize,
        (None, _) => 0,
    };
    let emit_rc = val("--emit-rc").map(String::from);
    if let Some(out) = &emit_rc {
        for (input, what) in [
            (Some(file.as_str()), "the model"),
            (val("--verify-ort"), "the record"),
        ] {
            if input.is_some_and(|i| crate::args_path::same_file(out, i)) {
                return Err(format!("`--emit-rc {out}` would overwrite {what}"));
            }
        }
    }
    Ok(OnnxCmd {
        file,
        json,
        emit_rc,
        verify_ort: val("--verify-ort").map(String::from),
        row,
    })
}
