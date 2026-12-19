//! `recant-netlist --sim OUT.md CACHE.tsv [SEL|report]` |
//! `recant-netlist --emit DIR` |
//! `recant-netlist --emit-rc FILE.rc [--width W] [--zero v1,v2] [--top NAME] [--verify] [-o OUT.v]`
//!
//! `--sim` runs the kernels' generated netlists in ngspice at the 1 MHz
//! pick (`recant_netlist::report`) and writes the report
//! (`recant_netlist::report_tables`) to OUT.md; finished runs are kept in
//! CACHE.tsv, keyed by each deck's text. SEL
//! (`KERNEL[:CORNER[:FIRST-LAST]]`, e.g. `adder4:SS:0-3`, chunks 0 to 3, `recant_netlist::report::Sel`) runs a
//! part, so processes with their own caches can run side by side (join
//! the caches after); `report` simulates nothing and reports from the
//! cache. The exit status is 0 when every planned run is there and
//! functional.
//!
//! `--emit` writes each kernel's structural Verilog (`DIR/<kernel>.v`) and
//! SPICE deck body over all its vectors at the pick, TT 25 °C, with the
//! wire (`DIR/<kernel>.sp`).
//!
//! `--emit-rc` compiles a straight-line `.rc` file (with optional acyclic
//! `call`/`uncall`) directly to scheduled 2LAL structural Verilog and exact
//! structural counts without needing ngspice or ASAP7 PDK files.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use recant_netlist::emit_rc::{emit_rc, parse_emit_rc_args};
use recant_netlist::kernels::KERNELS;
use recant_netlist::report::{self, Sel, WIRE, pick, plan, waves};
use recant_netlist::report_tables::render;
use recant_netlist::schedule::{chain, output_names};
use recant_netlist::verilog::verilog;
use recant_spice::asap7;
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run::deck;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self, Cond};

const USAGE: &str = "usage: recant-netlist --sim OUT.md CACHE.tsv [KERNEL[:CORNER[:FIRST-LAST]]|report] | recant-netlist --emit DIR | recant-netlist --emit-rc FILE.rc [--width W] [--zero v1,v2] [--top NAME] [--verify] [-o OUT.v]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("--sim") if (3..=4).contains(&args.len()) => sim(&args[1], &args[2], args.get(3)),
        Some("--emit") if args.len() == 2 => emit(Path::new(&args[1])),
        Some("--emit-rc") => run_emit_rc(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn sim(path: &str, cache: &str, sel: Option<&String>) -> Result<bool, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    let sel = match sel.map(String::as_str) {
        Some("report") => {
            c.freeze();
            Sel::default()
        }
        Some(s) => Sel::parse(s)?,
        None => Sel::default(),
    };
    let log = |line: &str| eprintln!("{line}");
    let (runs, planned) = report::run_all(&asap7::tools_dir(), &mut c, &sel, &log)?;
    std::fs::write(path, render(&runs)).map_err(|e| format!("{path}: {e}"))?;
    Ok(runs.len() == planned && report::failures(&runs) == 0)
}

fn emit(dir: &Path) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = pick();
    let mut cache = Cache::open(None)?;
    let b = vdd_flavor::bench(&asap7::tools_dir(), &mut cache, p.flavor, Cond::TYPICAL)?;
    let w = wiring(WIRE)?;
    for k in KERNELS {
        let pl = plan(&k)?;
        let v = (k.vectors)();
        let ch = chain(&pl.net, &pl.sched, &waves(&v, 0, v.len(), &pl.sched));
        ch.check()?;
        let outs = output_names(&pl.net, &pl.sched, &pl.net.outputs());
        let write = |ext: &str, text: String| {
            let f = dir.join(format!("{}.{ext}", k.name));
            std::fs::write(&f, text).map_err(|e| format!("{}: {e}", f.display()))
        };
        write("v", verilog(&ch, k.name, &outs))?;
        let body = deck(&ch, &b.setup.pair, &Timing::new(p.vdd, p.ramp), Some(&w));
        write(
            "sp",
            format!("* {} (issue #37): 2LAL chain deck body\n{body}", k.name),
        )?;
    }
    Ok(true)
}

fn run_emit_rc(args: &[String]) -> Result<bool, String> {
    let opts = parse_emit_rc_args(args)?;
    let out = emit_rc(&opts)?;
    let mut summary = out.stats.render_summary(&out.top);
    if opts.verify {
        summary += &format!(" verified={}", out.verified_vectors);
    }
    match &opts.out {
        Some(dest) => {
            std::fs::write(dest, &out.verilog).map_err(|e| format!("{}: {e}", dest.display()))?;
            println!("{summary}");
        }
        None => {
            print!("{}", out.verilog);
            eprintln!("{summary}");
        }
    }
    Ok(true)
}
