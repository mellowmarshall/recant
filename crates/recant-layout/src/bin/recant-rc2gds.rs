#![doc = "`recant-rc2gds`: compile a `.rc` or `.onnx` model to checked GF180MCU GDSII, post-route SPICE, and A-STA; export the cell library; or characterize it on ngspice."]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use recant_layout::r4lal::characterize::{
    CORNERS, CharCorner, cycle_energy, deck, engine1_json, runs,
};
use recant_layout::r4lal::compile::{compile_netlist, compile_onnx};
use recant_layout::r4lal::library::CellLibrary;
use recant_layout::r4lal::signoff::SignoffSetup;
use recant_netlist::emit_rc::load_module;
use recant_netlist::r4lal_lower::lower_rc_module_r4lal;
use recant_onnx::silicon::{
    SiliconLowering, SiliconOptions, SiliconOverflow, SiliconTarget, TransformerPart,
};
use recant_spice::asap7::tools_dir;
use recant_spice::gf180_r4lal::Gf180Pdk;
use recant_spice::ngspice;

const USAGE: &str = "usage: recant-rc2gds FILE.{rc,onnx} --width BITS --out DIR [--zero VAR]... [--emit-rc FILE.rc] [--onnx-target auto|linear|revnet|rev-attention|rev-transformer-block|transformer:BLOCK:PART] [--modular-wrap] [--no-csd] [--input-range LO:HI] [--cells LIBRARY.json] [--char ENGINE1.json]...
       recant-rc2gds FILE.onnx --width BITS --emit-rc FILE.rc [--onnx-target ...] [--modular-wrap] [--no-csd] [--input-range LO:HI]
       recant-rc2gds --export-cells DIR
       recant-rc2gds --characterize DIR [--cells LIBRARY.json]";
const WORKERS: usize = 4;

#[derive(Default)]
struct Args {
    source: Option<PathBuf>,
    width: usize,
    out: Option<PathBuf>,
    emit_rc: Option<PathBuf>,
    onnx_target: Option<SiliconTarget>,
    modular_wrap: bool,
    no_csd: bool,
    input_range: Option<(i32, i32)>,
    zero: Vec<String>,
    cells: Option<PathBuf>,
    chars: Vec<PathBuf>,
    export: Option<PathBuf>,
    characterize: Option<PathBuf>,
}

fn parse_onnx_target(raw: &str) -> Result<SiliconTarget, String> {
    match raw {
        "auto" => Ok(SiliconTarget::Auto),
        "linear" => Ok(SiliconTarget::Linear),
        "revnet" => Ok(SiliconTarget::RevNet),
        "rev-attention" | "rev_attention" => Ok(SiliconTarget::RevAttention),
        "rev-transformer-block" | "rev_transformer_block" => Ok(SiliconTarget::RevTransformerBlock),
        other => {
            let mut parts = other.split(':');
            if parts.next() == Some("transformer")
                && let (Some(blk), Some(part), None) = (parts.next(), parts.next(), parts.next())
            {
                let block = blk
                    .parse::<usize>()
                    .map_err(|_| format!("bad transformer block index {blk:?}"))?;
                let part = TransformerPart::parse_name(part)
                    .ok_or_else(|| format!("unknown transformer part {part:?}"))?;
                return Ok(SiliconTarget::Transformer { block, part });
            }
            Err(format!("bad --onnx-target {raw:?}\n{USAGE}"))
        }
    }
}

fn parse_input_range(raw: &str) -> Result<(i32, i32), String> {
    let Some((lo_s, hi_s)) = raw.split_once(':') else {
        return Err(format!(
            "bad --input-range {raw:?}, expected LO:HI\n{USAGE}"
        ));
    };
    let lo = lo_s
        .parse::<i32>()
        .map_err(|_| format!("bad --input-range low {lo_s:?}"))?;
    let hi = hi_s
        .parse::<i32>()
        .map_err(|_| format!("bad --input-range high {hi_s:?}"))?;
    Ok((lo, hi))
}

#[derive(Debug, PartialEq, Eq)]
enum CliError {
    ConflictingFlags(&'static str),
    InvalidArg(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConflictingFlags(msg) => write!(f, "{msg}\n{USAGE}"),
            Self::InvalidArg(msg) => write!(f, "{msg}"),
        }
    }
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, CliError> {
    let mut a = Args::default();
    let mut it = args;
    while let Some(arg) = it.next() {
        if !arg.starts_with("--") {
            if a.source.replace(arg.into()).is_some() {
                return Err(CliError::InvalidArg(format!(
                    "one source file only\n{USAGE}"
                )));
            }
            continue;
        }
        match arg.as_str() {
            "--modular-wrap" => {
                a.modular_wrap = true;
                continue;
            }
            "--no-csd" => {
                a.no_csd = true;
                continue;
            }
            _ => {}
        }
        let v = it
            .next()
            .ok_or_else(|| CliError::InvalidArg(format!("{arg} needs a value\n{USAGE}")))?;
        match arg.as_str() {
            "--width" => {
                a.width = v
                    .parse()
                    .map_err(|_| CliError::InvalidArg(format!("bad --width {v:?}")))?
            }
            "--out" => a.out = Some(v.into()),
            "--emit-rc" => a.emit_rc = Some(v.into()),
            "--onnx-target" => {
                a.onnx_target = Some(parse_onnx_target(&v).map_err(CliError::InvalidArg)?)
            }
            "--input-range" => {
                a.input_range = Some(parse_input_range(&v).map_err(CliError::InvalidArg)?)
            }
            "--zero" => a.zero.push(v),
            "--cells" => a.cells = Some(v.into()),
            "--char" => a.chars.push(v.into()),
            "--export-cells" => a.export = Some(v.into()),
            "--characterize" => a.characterize = Some(v.into()),
            _ => {
                return Err(CliError::InvalidArg(format!(
                    "unknown option {arg}\n{USAGE}"
                )));
            }
        }
    }
    if a.modular_wrap && a.input_range.is_some() {
        return Err(CliError::ConflictingFlags(
            "--input-range cannot be combined with --modular-wrap (input_range applies only to Exact mode)",
        ));
    }
    Ok(a)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn characterize_corner(
    lib: &CellLibrary,
    corner: &CharCorner,
    tool: &Path,
    pdk: &Gf180Pdk,
) -> Result<String, String> {
    let header = format!(
        ".include {}\n.param sw_stat_global=0 sw_stat_mismatch=0\n.lib {} {}\n",
        pdk.design.display(),
        pdk.models.display(),
        corner.section
    );
    let jobs = runs();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Ok(BTreeMap::new()));
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(recant_meter::carry(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let got = deck(lib, job, corner, &header).and_then(|text| {
                        let out = ngspice::run(tool, &tools_dir(), &text)
                            .map_err(|e| format!("{job:?}: {e}"))?;
                        cycle_energy(&ngspice::values(&out)).map_err(|e| format!("{job:?}: {e}"))
                    });
                    let mut slot = done.lock().unwrap_or_else(|e| e.into_inner());
                    match (got, slot.as_mut()) {
                        (Ok(e), Ok(map)) => {
                            map.insert(*job, e);
                        }
                        (Err(e), Ok(_)) => *slot = Err(e),
                        _ => return,
                    }
                }
            }));
        }
    });
    engine1_json(
        corner,
        &done.into_inner().unwrap_or_else(|e| e.into_inner())?,
    )
}

fn characterize(lib: &CellLibrary, dir: &Path) -> Result<(), String> {
    let tool = tools_dir().join("bin/ngspice");
    if !tool.is_file() {
        return Err(format!("missing ngspice at {}", tool.display()));
    }
    let pdk = Gf180Pdk::locate().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for corner in &CORNERS {
        let json = characterize_corner(lib, corner, &tool, &pdk)?;
        let path = dir.join(format!(
            "engine1_{}.json",
            corner.corner.as_str().to_lowercase()
        ));
        std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}

fn is_onnx(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("onnx"))
}

fn main() -> Result<(), String> {
    let a = parse(std::env::args().skip(1)).map_err(|e| e.to_string())?;
    let external = a.cells.as_deref().map(CellLibrary::load).transpose()?;
    let lib = match &external {
        Some(lib) => lib,
        None => CellLibrary::builtin()?,
    };
    if let Some(dir) = &a.export {
        return lib.export(dir);
    }
    if let Some(dir) = &a.characterize {
        return characterize(lib, dir);
    }
    let Some(path) = &a.source else {
        return Err(USAGE.into());
    };
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("bad source file name")?;
    let zero: Vec<&str> = a.zero.iter().map(String::as_str).collect();
    if is_onnx(path) {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut opts = SiliconOptions::new(a.width)
            .with_target(a.onnx_target.unwrap_or(SiliconTarget::Auto))
            .with_lowering(if a.no_csd {
                SiliconLowering::GeneralMul
            } else {
                SiliconLowering::Csd
            })
            .with_overflow(if a.modular_wrap {
                SiliconOverflow::ModularWrap
            } else {
                SiliconOverflow::Exact
            });
        if let Some((lo, hi)) = a.input_range {
            opts = opts.with_input_range(lo, hi);
        }
        let Some(out) = &a.out else {
            let Some(rc_path) = &a.emit_rc else {
                return Err(USAGE.into());
            };
            let prog = recant_onnx::silicon::import(&bytes, opts).map_err(|e| e.to_string())?;
            write_text(rc_path, &prog.source)?;
            let regime = prog.stats.classify_regime().as_str();
            println!(
                "{name}: onnx->rc width={} arith={} regime={regime} taps={} (zero={} unit={} shift={} csd={}/{} mul={} dyn_mul={}) zero=[{}] -> {}",
                prog.width,
                prog.arithmetic_label(),
                prog.stats.total_taps,
                prog.stats.zero_taps,
                prog.stats.unit_taps,
                prog.stats.shift_taps,
                prog.stats.csd_taps,
                prog.stats.csd_terms,
                prog.stats.mul_taps,
                prog.stats.dynamic_mul_ops,
                prog.zero_vars.join(","),
                rc_path.display()
            );
            return Ok(());
        };
        let chars = a
            .chars
            .iter()
            .map(|p| read(p))
            .collect::<Result<Vec<_>, _>>()?;
        let setup = if chars.is_empty() && external.is_none() {
            SignoffSetup::measured()?
        } else {
            SignoffSetup::from_engine1(&chars)?
        };
        let (prog, build) = compile_onnx(name, &bytes, opts, &zero, lib, &setup)?;
        build.write_to(out)?;
        write_text(&out.join(format!("{name}.rc")), &prog.source)?;
        if let Some(rc_path) = &a.emit_rc {
            write_text(rc_path, &prog.source)?;
        }
        let regime = prog.stats.classify_regime().as_str();
        println!(
            "{} onnx(arith={} regime={regime} unit={} shift={} csd={}/{} mul={} dyn_mul={} zero_vars=[{}])",
            build.summary(),
            prog.arithmetic_label(),
            prog.stats.unit_taps,
            prog.stats.shift_taps,
            prog.stats.csd_taps,
            prog.stats.csd_terms,
            prog.stats.mul_taps,
            prog.stats.dynamic_mul_ops,
            prog.zero_vars.join(",")
        );
        return build.verdict();
    }
    if a.onnx_target.is_some()
        || a.emit_rc.is_some()
        || a.modular_wrap
        || a.no_csd
        || a.input_range.is_some()
    {
        return Err(
            "--onnx-target, --emit-rc, --modular-wrap, --no-csd, and --input-range apply only to .onnx inputs"
                .into(),
        );
    }
    let Some(out) = &a.out else {
        return Err(USAGE.into());
    };
    let chars = a
        .chars
        .iter()
        .map(|p| read(p))
        .collect::<Result<Vec<_>, _>>()?;
    let setup = if chars.is_empty() && external.is_none() {
        SignoffSetup::measured()?
    } else {
        SignoffSetup::from_engine1(&chars)?
    };
    let (_, module) = load_module(path)?;
    let net = lower_rc_module_r4lal(name, &module, a.width, &zero).map_err(|e| e.to_string())?;
    let build = compile_netlist(net, lib, &setup)?;
    build.write_to(out)?;
    println!("{}", build.summary());
    build.verdict()
}
