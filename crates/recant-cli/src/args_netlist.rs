//! Arguments for `recant netlist` (`crate::netlist_cmd`), parsed through
//! `crate::args::parse`: each flag at most once, one `.rc` input file, and
//! `-o` guarded against overwriting the input.

use recant_netlist::verilog::is_top_module_name;

/// Usage line for `recant --help`.
pub const USAGE: &str = "  recant netlist FILE.rc [--width W] [--zero v1,v2] [--top NAME] [--verify] [--json] [-o OUT.v]\n";

/// Flags accepted by `recant netlist`; a trailing `=` marks a value flag.
pub const FLAGS: &[&str] = &["--width=", "--zero=", "--top=", "--verify", "--json", "-o="];

/// Parsed `recant netlist` command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetlistCmd {
    /// Input `.rc` source path.
    pub file: String,
    /// Word width in bits (`1..=32`, default `32`).
    pub width: usize,
    /// Store variables fixed to 0 at start (ancillas).
    pub zero: Vec<String>,
    /// Optional explicit Verilog top module name (defaults to file stem).
    pub top: Option<String>,
    /// Verify forward and reverse netlist outputs against `// run:` vectors.
    pub verify: bool,
    /// Emit one `recant.netlist.v1` JSON object on stdout.
    pub json: bool,
    /// Optional output `.v` file path (defaults to stdout).
    pub out: Option<String>,
}

/// Build a [`NetlistCmd`] from its input file and parsed flag values.
pub fn parse<'a>(
    file: String,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<NetlistCmd, String> {
    let width = match val("--width") {
        Some(raw) => {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "--width: invalid value {raw:?} (expected integer 1..=32)"
                ));
            }
            let w: usize = raw
                .parse()
                .map_err(|_| format!("--width: invalid value {raw:?} (expected integer 1..=32)"))?;
            if w == 0 || w > 32 {
                return Err(format!("--width: {w} is out of range 1..=32"));
            }
            w
        }
        None => 32,
    };
    let mut zero = Vec::new();
    if let Some(raw) = val("--zero") {
        if raw.is_empty() {
            return Err("--zero value cannot be empty".into());
        }
        for name in raw.split(',') {
            if name.is_empty() {
                return Err(format!("empty variable name in --zero {raw:?}"));
            }
            if zero.iter().any(|existing: &String| existing == name) {
                return Err(format!("duplicate --zero variable {name:?}"));
            }
            zero.push(name.to_string());
        }
    }
    let top = match val("--top") {
        Some(name) => {
            if !is_top_module_name(name) {
                return Err(format!("invalid Verilog top module name {name:?}"));
            }
            Some(name.to_string())
        }
        None => None,
    };
    let out = match val("-o") {
        Some("") => return Err("-o needs a file path".into()),
        Some(p) => Some(p.to_string()),
        None => None,
    };
    Ok(NetlistCmd {
        file,
        width,
        zero,
        top,
        verify: get("--verify").is_some(),
        json: get("--json").is_some(),
        out,
    })
}
