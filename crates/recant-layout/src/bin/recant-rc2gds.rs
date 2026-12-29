#![doc = "`recant-rc2gds`: compile a `.rc` program to checked GF180MCU GDSII, post-route SPICE, and A-STA; export the cell library; or characterize it on ngspice."]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use recant_layout::r4lal::characterize::{
    CORNERS, CharCorner, cycle_energy, deck, engine1_json, runs,
};
use recant_layout::r4lal::compile::compile_netlist;
use recant_layout::r4lal::library::CellLibrary;
use recant_layout::r4lal::signoff::SignoffSetup;
use recant_netlist::emit_rc::load_module;
use recant_netlist::r4lal_lower::lower_rc_module_r4lal;
use recant_spice::asap7::tools_dir;
use recant_spice::gf180_r4lal::Gf180Pdk;
use recant_spice::ngspice;

const USAGE: &str = "usage: recant-rc2gds FILE.rc --width BITS --out DIR [--zero VAR]... [--cells LIBRARY.json] [--char ENGINE1.json]...
       recant-rc2gds --export-cells DIR
       recant-rc2gds --characterize DIR [--cells LIBRARY.json]";
const WORKERS: usize = 4;

#[derive(Default)]
struct Args {
    source: Option<PathBuf>,
    width: usize,
    out: Option<PathBuf>,
    zero: Vec<String>,
    cells: Option<PathBuf>,
    chars: Vec<PathBuf>,
    export: Option<PathBuf>,
    characterize: Option<PathBuf>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args;
    while let Some(arg) = it.next() {
        if !arg.starts_with("--") {
            if a.source.replace(arg.into()).is_some() {
                return Err(format!("one source file only\n{USAGE}"));
            }
            continue;
        }
        let v = it
            .next()
            .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))?;
        match arg.as_str() {
            "--width" => a.width = v.parse().map_err(|_| format!("bad --width {v:?}"))?,
            "--out" => a.out = Some(v.into()),
            "--zero" => a.zero.push(v),
            "--cells" => a.cells = Some(v.into()),
            "--char" => a.chars.push(v.into()),
            "--export-cells" => a.export = Some(v.into()),
            "--characterize" => a.characterize = Some(v.into()),
            _ => return Err(format!("unknown option {arg}\n{USAGE}")),
        }
    }
    Ok(a)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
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

fn main() -> Result<(), String> {
    let a = parse(std::env::args().skip(1))?;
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
    let (Some(path), Some(out)) = (&a.source, &a.out) else {
        return Err(USAGE.into());
    };
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("bad source file name")?;
    let chars = a
        .chars
        .iter()
        .map(|p| read(p))
        .collect::<Result<Vec<_>, _>>()?;
    let zero: Vec<&str> = a.zero.iter().map(String::as_str).collect();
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
