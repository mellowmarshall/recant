#![doc = "Four-phase periodic steady-state simulator."]
mod bdf2;
mod circuit;
#[doc = "Couple a driven GF180 Fredkin orbit to physical four-phase resonators."]
pub mod codesign;
mod corners;
mod deck;
mod discover;
mod external;
mod ledger;
#[cfg(test)]
#[cfg(feature = "opt-in")]
mod live;
mod lut;
mod ordering;
#[doc = "Fast analytical and harmonic-balance autonomous LC oscillator margin screener."]
pub mod osc_screen;
mod parity;
mod pex;
mod reference;
mod report;
mod search;
mod shooting;
#[doc = "Couple post-layout recant.asta.v1 silicon reports into exact EM3D coils and oscillator screening."]
pub mod silicon_codesign;
mod sizing;
mod sparse_lu;
mod waveform;

use circuit::Circuit;
pub use discover::{Discovery, discover};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

type Result<T> = std::result::Result<T, String>;

struct Run {
    corner: Option<corners::Corner>,
    root: PathBuf,
    kind: String,
    cell: Circuit,
    steps: usize,
    cycles: usize,
    expanded: bool,
    live: bool,
    cold: bool,
    intervals: usize,
    asta: Option<PathBuf>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Run> {
    let root = PathBuf::from(args.next().ok_or("expected workspace")?)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let kind = args
        .next()
        .ok_or("expected fredkin, sram, array, asap7, xor, weak, mac-a, mac-b or row")?;
    let mut low = 0.;
    let mut n = 500;
    let mut columns = None;
    let mut copies = 1;
    let mut tank = false;
    let mut steps = if matches!(kind.as_str(), "sram" | "xor" | "weak") {
        576
    } else {
        192
    };
    let mut cycles = None;
    let mut path = None;
    let mut seeds = vec![5];
    let mut expanded = false;
    let mut live = false;
    let mut cold = false;
    let mut intervals = if matches!(kind.as_str(), "xor" | "weak" | "mac-a" | "mac-b") {
        48
    } else {
        32
    };
    let mut asta = None;
    while let Some(opt) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("missing {opt} argument"));
        match opt.as_str() {
            "--trough" => low = value()?.parse().map_err(|_| "invalid trough")?,
            "--mos" => n = value()?.parse().map_err(|_| "invalid MOS count")?,
            "--columns" => columns = Some(value()?.parse().map_err(|_| "invalid column count")?),
            "--copies" => copies = value()?.parse().map_err(|_| "invalid copies")?,
            "--tank" => tank = true,
            "--live" => live = true,
            "--expanded" => expanded = true,
            "--cold" => cold = true,
            "--asta" => asta = Some(PathBuf::from(value()?)),
            "--steps" => steps = value()?.parse().map_err(|_| "invalid steps")?,
            "--cycles" => cycles = Some(value()?.parse().map_err(|_| "invalid cycles")?),
            "--intervals" => intervals = value()?.parse().map_err(|_| "invalid intervals")?,
            "--deck" => path = Some(PathBuf::from(value()?)),
            "--seeds" => {
                seeds = value()?
                    .split(',')
                    .map(|v| v.parse().map_err(|_| "invalid seed"))
                    .collect::<std::result::Result<_, _>>()?
            }
            _ => return Err(format!("unexpected option {opt}")),
        }
    }
    if !(12..=80).contains(&intervals)
        || !(-0.25..=0.).contains(&low)
        || !(64..=2048).contains(&steps)
        || steps % 4 != 0
        || !(1..=512).contains(&copies)
        || !(1..=100000).contains(&n)
        || columns.is_some_and(|w| kind != "array" || !(1..=n).contains(&w))
        || seeds
            .iter()
            .enumerate()
            .any(|(i, s)| *s > 7 || seeds[..i].contains(s))
    {
        return Err("invalid voltage, steps, seeds or device count".into());
    }
    if (path.is_some() && !matches!(kind.as_str(), "row" | "mac-a" | "mac-b" | "xor"))
        || (asta.is_some()
            && (!live || !matches!(kind.as_str(), "fredkin" | "asap7") || seeds.len() != 1))
    {
        return Err(
            "invalid deck or A-STA request: --asta requires a single live Fredkin tile".into(),
        );
    }
    let mut cell = match kind.as_str() {
        "fredkin" | "sram" | "asap7" => circuit::fredkin(&seeds, kind == "asap7"),
        "array" => circuit::array(n, columns.unwrap_or(n)),
        "xor" | "weak" if path.is_none() => circuit::xor(low, kind == "weak"),
        _ => pex::extracted(
            &kind,
            &path.ok_or("expected --deck for extracted circuit")?,
            low,
        )?,
    };
    if kind == "sram" {
        circuit::read_ports(&mut cell);
    }
    if cell.low != low
        || (tank && (low != 0. || !matches!(kind.as_str(), "fredkin" | "sram" | "row")))
    {
        return Err("unsupported clock configuration".into());
    }
    if cell.mos.len() * copies > 110_000
        || ((expanded || kind == "asap7") && live && cell.mos.len() * copies > 52_000)
    {
        return Err("device budget exceeded".into());
    }
    cell.copies = copies;
    if tank {
        cell.add_tank();
    }
    cell.sort_models();
    let cycles = cycles.unwrap_or(if tank {
        (3 * cell.orbit).max(36)
    } else {
        2 * cell.orbit
    });
    if cycles < 2 * cell.orbit || cycles % cell.orbit != 0 || cycles > 96 {
        return Err("expected 2 or more complete orbits up to 96 cycles".into());
    }
    Ok(Run {
        corner: None,
        root,
        kind,
        cell,
        steps,
        cycles,
        expanded,
        live,
        cold,
        intervals,
        asta,
    })
}

fn run(opts: Run) -> Result<shooting::Orbit> {
    let start = Instant::now();
    let c = &opts.cell;
    let name = match opts.kind.as_str() {
        "mac-a" | "mac-b" => "mac",
        "asap7" => "asap",
        "xor" if c.models.len() == 3 => "xor-cell-extended",
        "xor" => "xor-extended",
        "weak" => "weak-extended",
        s => s,
    };
    let extended = matches!(opts.kind.as_str(), "xor" | "weak" | "mac-a" | "mac-b");
    let out = opts.root.join(format!("{name}-{}.lut", opts.intervals));
    let models = opts.root.join(format!("{name}-{}.models", opts.intervals));
    if opts.cold || !out.exists() {
        fs::write(&models, c.models.join("\n")).map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new("python3");
        cmd.arg(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/spice/resonant/extract.py"),
        )
        .arg(&opts.root)
        .arg(if name == "asap" { "asap7" } else { "gf180" })
        .arg(&models)
        .arg(&out)
        .arg("--intervals")
        .arg(opts.intervals.to_string());
        if extended {
            cmd.arg("--extended");
        }
        let output = cmd.output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into());
        }
    }
    let tables = lut::load(&out, &c.models, opts.intervals, extended, "TT")?;
    let setup = start.elapsed().as_secs_f64();
    let ready = Instant::now();
    let r = shooting::solve(c, &tables, opts.steps)?;
    let solve = ready.elapsed().as_secs_f64();
    let bits = parity::bits(c, &r.trace)?;
    if opts.live {
        let (raw, t) = deck::simulate(&opts)?;
        let golden = reference::measure(&opts, &raw, t)?;
        let parity = parity::compare(&opts, &r, &golden)?;
        if let Some(path) = &opts.asta {
            fs::write(path, report::asta(&opts, &r, &parity)?).map_err(|e| e.to_string())?;
        }
        println!(
            "{}",
            report::json(&opts, &r, setup, solve, bits, Some((&golden, &parity)))
        );
    } else {
        if opts.asta.is_some() {
            return Err("A-STA requires --live".into());
        }
        println!("{}", report::json(&opts, &r, setup, solve, bits, None));
    }
    Ok(r)
}

#[doc = "Run a simulation with the supplied command arguments, excluding the program name."]
pub fn simulate(mut args: impl Iterator<Item = String>) -> std::result::Result<(), String> {
    let first = args.next().ok_or("expected workspace")?;
    let mut rest = args.peekable();
    match first.as_str() {
        "discover" => println!("{}", discover::cli(rest)?),
        "codesign" if rest.peek().is_none_or(|s| s.starts_with('-')) => {
            println!("{}", codesign::cli(rest)?);
        }
        "osc-screen" if rest.peek().is_none_or(|s| s.starts_with('-')) => {
            println!("{}", osc_screen::cli(rest)?);
        }
        "silicon-codesign" if rest.peek().is_none_or(|s| s.starts_with('-')) => {
            println!("{}", silicon_codesign::cli(rest)?);
        }
        _ => {
            run(parse(std::iter::once(first).chain(rest))?)?;
        }
    }
    Ok(())
}
