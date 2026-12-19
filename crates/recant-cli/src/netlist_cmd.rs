//! `recant netlist`: tool-free `.rc` -> scheduled 2LAL structural Verilog
//! subcommand backed by [`recant_netlist::emit_rc::emit_rc`].
//!
//! Outputs either raw Verilog (stdout, summary on stderr; or written to `-o`
//! with summary on stdout) or one `recant.netlist.v1` JSON object on stdout
//! (`verilog` is `null` when written to `-o`).

use std::path::PathBuf;

use recant_netlist::emit_rc::{EmitOpts, EmitOutput, emit_rc};
use recant_syntax::render::string;

use crate::args_netlist::NetlistCmd;
use crate::exit::Exit;
use crate::stages;

/// JSON schema identifier for `recant netlist --json`.
pub const SCHEMA: &str = "recant.netlist.v1";

/// Format `out` as one RFC 8259 JSON line (`verilog` omitted as `null` when
/// written to `dest`).
pub fn render_json(file: &str, out: &EmitOutput, dest: Option<&str>) -> String {
    let s = &out.stats;
    let out_field = match dest {
        Some(p) => string(p),
        None => "null".to_string(),
    };
    let verilog_field = match dest {
        Some(_) => "null".to_string(),
        None => string(&out.verilog),
    };
    format!(
        "{{\"schema\":{},\"file\":{},\"top\":{},\"width\":{},\"depth\":{},\"stages\":{},\"gates\":{{\"buf\":{},\"and\":{},\"xor\":{},\"mux\":{}}},\"halves\":{{\"forward\":{},\"reverse\":{}}},\"inputs\":{},\"end_copies\":{},\"outputs\":{},\"verified_vectors\":{},\"out\":{},\"verilog\":{}}}",
        string(SCHEMA),
        string(file),
        string(&out.top),
        s.width,
        s.depth,
        s.total_stages(),
        s.buf_stages,
        s.and_stages,
        s.xor_stages,
        s.mux_stages,
        s.forward_stages,
        s.reverse_stages,
        s.inputs,
        s.end_copies,
        s.outputs,
        out.verified_vectors,
        out_field,
        verilog_field,
    )
}

/// Run `recant netlist`.
pub fn command(c: &NetlistCmd) -> Result<Exit, Exit> {
    let _ = stages::read(&c.file)?;
    let opts = EmitOpts {
        path: PathBuf::from(&c.file),
        width: c.width,
        zero: c.zero.clone(),
        top: c.top.clone(),
        out: c.out.as_ref().map(PathBuf::from),
        verify: c.verify,
    };
    let out = emit_rc(&opts).map_err(|e| stages::fail(Exit::Diagnostics, e))?;
    if let Some(dest) = &c.out {
        std::fs::write(dest, &out.verilog)
            .map_err(|e| stages::fail(Exit::Io, format!("{dest}: {e}")))?;
    }
    if c.json {
        stages::say(&format!(
            "{}\n",
            render_json(&c.file, &out, c.out.as_deref())
        ))?;
        return Ok(Exit::Ok);
    }
    let mut summary = out.stats.render_summary(&out.top);
    if c.verify {
        summary += &format!(" verified={}", out.verified_vectors);
    }
    match &c.out {
        Some(_) => stages::say(&format!("{summary}\n"))?,
        None => {
            stages::say(&out.verilog)?;
            warn!("{summary}");
        }
    }
    Ok(Exit::Ok)
}
