//! `recant-clockgen OUT.md [CACHE.tsv]` | `recant-clockgen --chain FINS [pmos]` |
//! `recant-clockgen --inductor Q FINS_T FINS_C [C_LOAD]` | `recant-clockgen --stepwise N FINS [C_LOAD]` |
//! `recant-clockgen --breakeven OUT.md [CACHE.tsv]` |
//! `recant-clockgen --breakeven-point VDD RAMP_NS Q FINS_T FINS_C [resonant]`
//!
//! Runs the power-clock experiments of issue #105 (see
//! `recant_spice::clockgen_sweep`), one ngspice run at a time, and writes the
//! markdown report of `recant_spice::clockgen_report` to OUT.md. With
//! CACHE.tsv, finished runs are kept there and a stopped run resumes (delete
//! the file after changing the code). The other forms run one gate-driver
//! chain or one generator on a linear load (LVT, 0.7 V, 1 ns ramps) and
//! print the result (with the slowest gate edge of its own switch sizes,
//! so it can differ slightly from the sweep's, which uses all sizes).
//!
//! `--breakeven` runs the break-even map of issue #130
//! (`recant_spice::breakeven_sweep`, cached like the first form) and writes
//! `recant_spice::breakeven_report`; `--breakeven-point` runs one of its
//! points (in memory) and prints it.
//! Needs the tools of `scripts/spice/setup.sh` (`RECANT_TOOLS`, default
//! `/data/Dev/recant-tools`).

use std::path::PathBuf;
use std::process::ExitCode;

use recant_spice::asap7::{self, Flavor};
use recant_spice::breakeven::Drive;
use recant_spice::clockgen::{Generator, Inductor, Stepwise};
use recant_spice::clockgen_report;
use recant_spice::clockgen_run::{self, Sim};
use recant_spice::clockgen_sweep::{self, LOAD, RAMP, TANK_RATIO, VDD};
use recant_spice::clocks::Timing;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::{breakeven_report, breakeven_sweep};

const USAGE: &str = "usage: recant-clockgen OUT.md [CACHE.tsv] | --chain FINS [pmos] | --inductor Q FINS_T FINS_C [C_LOAD] | --stepwise N FINS [C_LOAD] | --breakeven OUT.md [CACHE.tsv] | --breakeven-point VDD RAMP_NS Q FINS_T FINS_C [resonant]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("--breakeven") if (2..=3).contains(&args.len()) => breakeven(&args[1], args.get(2)),
        Some("--breakeven-point") if (6..=7).contains(&args.len()) => breakeven_point(&args[1..]),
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

fn breakeven(path: &str, cache: Option<&String>) -> Result<(), String> {
    let mut c = Cache::open(cache.map(PathBuf::from))?;
    eprintln!("{} cached results", c.len());
    let r = breakeven_sweep::run_all(&asap7::tools_dir(), &mut c, |line| eprintln!("{line}"))?;
    std::fs::write(path, breakeven_report::render(&r)).map_err(|e| format!("{path}: {e}"))
}

fn breakeven_point(a: &[String]) -> Result<(), String> {
    let num = |k: usize| -> Result<f64, String> {
        a[k].parse::<f64>().map_err(|e| format!("{}: {e}", a[k]))
    };
    let resonant = match a.get(5).map(String::as_str) {
        None => false,
        Some("resonant") => true,
        Some(_) => return Err(USAGE.into()),
    };
    let start = std::time::Instant::now();
    let point = (
        num(0)?,
        num(1)? * 1e-9,
        num(2)?,
        num(3)? as u32,
        num(4)? as u32,
    );
    let mut c = Cache::open(None)?;
    let (s, p) = breakeven_sweep::probe(&asap7::tools_dir(), &mut c, point, resonant, |line| {
        eprintln!("{line}")
    })?;
    for d in [Drive::Ideal, Drive::Chain, Drive::Resonant] {
        if let Some(l) = p.loss(d) {
            println!(
                "{}: eta {:.4}, total {:.2} aJ, CMOS {:.2} aJ",
                d.name(),
                p.eta(d).unwrap_or(f64::NAN),
                s.total(l) * 1e18,
                s.cmos * 1e18
            );
        }
    }
    println!("{:?}", p.run);
    for t in &p.tanks {
        println!("{t:?}");
    }
    eprintln!("{:.1} s", start.elapsed().as_secs_f64());
    Ok(())
}
