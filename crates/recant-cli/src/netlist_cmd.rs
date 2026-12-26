//! `recant netlist`: tool-free `.rc` -> scheduled 2LAL structural Verilog
//! subcommand backed by [`recant_netlist::emit_rc::emit_rc`].
//!
//! Outputs either raw Verilog (stdout, summary on stderr; or written to `-o`
//! with summary on stdout) or one `recant.netlist.v1` JSON object on stdout
//! (`verilog` is `null` when written to `-o`).

use std::path::PathBuf;

use recant_netlist::emit_rc::{EmitOpts, EmitOutput, emit_rc};
use recant_netlist::optical::{
    CROSSING_LOSS_DB, MZI_LOSS_DB, MZI_PITCH_CM, WAVEGUIDE_LOSS_DB_PER_CM,
};
use recant_netlist::optical_emit::{OpticalEmitOutput, emit_optical_rc};
use recant_syntax::render::string;

use crate::args_netlist::{NetlistCmd, Target};
use crate::exit::Exit;
use crate::stages;

#[doc = "JSON schema identifier for `recant netlist --json` (`cmos` target)."]
pub const SCHEMA: &str = "recant.netlist.v1";

#[doc = "JSON schema identifier for `recant netlist --target optical --json`."]
pub const OPTICAL_SCHEMA: &str = "recant.netlist.optical.v1";

#[doc = "Format CMOS `out` as one RFC 8259 JSON line (`verilog` omitted as `null` when written to `dest`)."]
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

#[doc = "Format optical Clements MZI output as one RFC 8259 JSON line."]
pub fn render_optical_json(file: &str, out: &OpticalEmitOutput, dest: Option<&str>) -> String {
    let m = &out.mesh.metrics;
    let g = &m.gate_counts;
    let out_field = match dest {
        Some(p) => string(p),
        None => "null".to_string(),
    };
    let mesh_field = match dest {
        Some(_) => "null".to_string(),
        None => string(&out.mesh.render_mesh(&out.top)),
    };
    format!(
        "{{\"schema\":{},\"target\":\"optical\",\"file\":{},\"top\":{},\"width\":{},\"metrics\":{{\"waveguide_count\":{},\"data_waveguides\":{},\"ancilla_waveguides\":{},\"mzi_count\":{},\"phase_shifter_count\":{},\"optical_depth\":{},\"crossing_count\":{},\"waveguide_propagation_db\":{:.9},\"insertion_loss_db\":{:.9},\"garbage_bits\":{},\"oeo_absorptions\":{}}},\"constants\":{{\"mzi_loss_db\":{},\"crossing_loss_db\":{},\"waveguide_loss_db_per_cm\":{},\"mzi_pitch_cm\":{}}},\"gates\":{{\"not\":{},\"swap\":{},\"cnot\":{},\"toffoli\":{},\"fredkin\":{},\"oeo_absorb\":{}}},\"zero_garbage\":{},\"verified_vectors\":{},\"reverse_verified\":{},\"max_roundtrip_amp_err\":{:.3e},\"out\":{},\"mesh\":{}}}",
        string(OPTICAL_SCHEMA),
        string(file),
        string(&out.top),
        out.mesh.width,
        m.waveguide_count,
        m.data_waveguides,
        m.ancilla_waveguides,
        m.mzi_count,
        m.phase_shifter_count,
        m.optical_depth,
        m.crossing_count,
        m.waveguide_propagation_db,
        m.insertion_loss_db,
        m.garbage_bits,
        m.oeo_absorptions,
        MZI_LOSS_DB,
        CROSSING_LOSS_DB,
        WAVEGUIDE_LOSS_DB_PER_CM,
        MZI_PITCH_CM,
        g.not,
        g.swap,
        g.cnot,
        g.toffoli,
        g.fredkin,
        g.oeo_absorb,
        out.mesh.is_zero_garbage(),
        out.verified_vectors,
        out.reverse_verified,
        out.max_roundtrip_amp_err,
        out_field,
        mesh_field,
    )
}

#[doc = "Run `recant netlist`."]
pub fn command(c: &NetlistCmd) -> Result<Exit, Exit> {
    let src = stages::read(&c.file)?;
    if c.opt || c.report || c.target == Target::S2lal {
        return crate::netlist_arch::command(c, &src);
    }
    let opts = EmitOpts {
        path: PathBuf::from(&c.file),
        width: c.width,
        zero: c.zero.clone(),
        top: c.top.clone(),
        out: c.out.as_ref().map(PathBuf::from),
        verify: c.verify,
    };
    match c.target {
        Target::Cmos => run_cmos(c, emit_rc(&opts).map_err(diagnostic)?),
        Target::Optical => run_optical(c, emit_optical_rc(&opts).map_err(diagnostic)?),
        Target::S2lal => Err(Exit::Internal),
    }
}

pub(crate) fn diagnostic(error: impl std::fmt::Display) -> Exit {
    stages::fail(Exit::Diagnostics, error)
}

pub(crate) fn run_cmos(c: &NetlistCmd, out: EmitOutput) -> Result<Exit, Exit> {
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

pub(crate) fn run_optical(c: &NetlistCmd, out: OpticalEmitOutput) -> Result<Exit, Exit> {
    if let Some(dest) = &c.out {
        let rendered = out.mesh.render_mesh(&out.top);
        std::fs::write(dest, &rendered)
            .map_err(|e| stages::fail(Exit::Io, format!("{dest}: {e}")))?;
    }
    if c.json {
        stages::say(&format!(
            "{}\n",
            render_optical_json(&c.file, &out, c.out.as_deref())
        ))?;
        return Ok(Exit::Ok);
    }
    let mut summary = out.mesh.render_summary(&out.top);
    if c.verify {
        summary += &format!(
            " verified={} reverse_verified={}",
            out.verified_vectors, out.reverse_verified
        );
    }
    stages::say(&format!("{summary}\n"))?;
    Ok(Exit::Ok)
}
