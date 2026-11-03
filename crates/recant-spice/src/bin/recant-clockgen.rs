//! `recant-clockgen OUT.md [CACHE.tsv]` | `recant-clockgen --chain FINS [pmos]` |
//! `recant-clockgen --inductor Q FINS_T FINS_C [C_LOAD]` | `recant-clockgen --stepwise N FINS [C_LOAD]`
//!
//! Runs the power-clock experiments of issue #105 (see
//! `recant_spice::clockgen_sweep`), one ngspice run at a time, and writes the
//! markdown report of `recant_spice::clockgen_report` to OUT.md. With
//! CACHE.tsv, finished runs are kept there and a stopped run resumes (delete
//! the file after changing the code). The other forms run one gate-driver
//! chain or one generator on a linear load (LVT, 0.7 V, 1 ns ramps) and
//! print the result (with the slowest gate edge of its own switch sizes,
//! so it can differ slightly from the sweep's, which uses all sizes).
//! Needs the tools of `scripts/spice/setup.sh` (`RECANT_TOOLS`, default
//! `/data/Dev/recant-tools`).

use std::path::PathBuf;
use std::process::ExitCode;

use recant_spice::asap7::{self, Flavor};
use recant_spice::clockgen::{Generator, Inductor, Stepwise};
use recant_spice::clockgen_report;
use recant_spice::clockgen_run::{self, Sim};
use recant_spice::clockgen_sweep::{self, LOAD, RAMP, TANK_RATIO, VDD};
use recant_spice::clocks::Timing;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;

const USAGE: &str = "usage: recant-clockgen OUT.md [CACHE.tsv] | --chain FINS [pmos] | --inductor Q FINS_T FINS_C [C_LOAD] | --stepwise N FINS [C_LOAD]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some(m) if m.starts_with("--") => probe(&args),
        Some(p) if args.len() <= 2 => report(p, args.get(1)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn probe(a: &[String]) -> Result<(), String> {
    let num = |k: usize| -> Result<f64, String> {
        let s = a.get(k).ok_or(USAGE)?;
        s.parse::<f64>().map_err(|e| format!("{s}: {e}"))
    };
    let b = Bench::load(&asap7::tools_dir(), Flavor::Lvt)?;
    let sim = Sim {
        tools: b.tools(),
        pair: &b.setup.pair,
        temp: b.setup.temp,
    };
    let t = Timing::new(VDD, RAMP);
    let start = std::time::Instant::now();
    let load = |k: usize| if a.len() > k { num(k) } else { Ok(LOAD) };
    match a[0].as_str() {
        "--chain" => {
            let c = clockgen_run::chain(
                &sim,
                VDD,
                num(1)? as u32,
                a.get(2).is_some_and(|x| x == "pmos"),
            )?;
            println!("{c:?}");
        }
        "--inductor" => {
            let c = load(4)?;
            let g = Inductor {
                c_nom: c,
                q: num(1)?,
                fins_t: num(2)? as u32,
                fins_c: num(3)? as u32,
                t_on: RAMP,
            };
            let edge = slowest(&sim, &[g.fins_t, g.fins_c])?;
            let (cal, r) = clockgen_run::calibrate(&sim, &t, g, c, edge)?;
            println!(
                "t_on {:e} s, L {:e} H, R_L {:.3} Ω\n{r:?}",
                cal.t_on,
                g.l(RAMP),
                g.r(RAMP)
            );
            println!("eta (ideal gate drive) {:.4}", r.eta(r.gate_ideal));
        }
        "--stepwise" => {
            let c = load(3)?;
            let g = Stepwise {
                steps: num(1)? as usize,
                fins: num(2)? as u32,
                tank: TANK_RATIO * c,
            };
            let edge = slowest(&sim, &[g.fins])?;
            let r = clockgen_run::standalone(&sim, &t, &Generator::Stepwise(g), c, edge)?.run;
            println!("{r:?}\neta (ideal gate drive) {:.4}", r.eta(r.gate_ideal));
        }
        _ => return Err(USAGE.into()),
    }
    eprintln!("{:.1} s", start.elapsed().as_secs_f64());
    Ok(())
}

/// The gate edge of the sweep's rule over the switch sizes `fins` only:
/// the slowest chain edge (NMOS and PMOS gates) as a linear edge.
fn slowest(sim: &Sim, fins: &[u32]) -> Result<f64, String> {
    let mut e: f64 = 0.0;
    for &f in fins {
        for pmos in [false, true] {
            e = e.max(clockgen_run::chain(sim, VDD, f, pmos)?.pwl_edge());
        }
    }
    Ok(e)
}

fn report(path: &str, cache: Option<&String>) -> Result<(), String> {
    let mut c = Cache::open(cache.map(PathBuf::from))?;
    eprintln!("{} cached results", c.len());
    let r = clockgen_sweep::run_all(&asap7::tools_dir(), &mut c, |line| eprintln!("{line}"))?;
    std::fs::write(path, clockgen_report::render(&r)).map_err(|e| format!("{path}: {e}"))
}
