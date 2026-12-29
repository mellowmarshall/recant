//! CLI argument parser and entry point for `recant-packings`.

use std::env;
use std::path::PathBuf;

use crate::photonic::{MAX_TRIALS, Receiver};
use crate::report::{build_report, to_json_pretty, write_csv};

const USAGE: &str = "\
usage: recant-packings [--size 4|8] [--trials N] [--seed S] [--csv PATH]

Prove dyadic bilinear tile circuits and print CPU simulation results as JSON.
  --size 4|8    Tile size to run (default runs both 4 and 8)
  --trials N    Monte Carlo trials per configuration (default 512, must be >= 1)
  --seed S      PRNG seed (default 314159)
  --csv PATH    Also write one CSV row per tile, scheme, and input width";

/// Parsed command-line options for `recant-packings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliArgs {
    /// Selected tile sizes (`[4]`, `[8]`, or `[4, 8]`).
    pub sizes: Vec<usize>,
    /// Number of Monte Carlo trials (`>= 1`).
    pub trials: usize,
    /// Deterministic PRNG seed.
    pub seed: u64,
    /// Optional CSV output path.
    pub csv: Option<PathBuf>,
    /// True if `--help` / `-h` was requested.
    pub help: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            sizes: vec![4, 8],
            trials: 512,
            seed: 314_159,
            csv: None,
            help: false,
        }
    }
}

/// Parse command-line arguments (excluding `argv[0]`).
pub fn parse_args<I, S>(iter: I) -> Result<CliArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw: Vec<String> = iter.into_iter().map(|s| s.as_ref().to_string()).collect();
    let mut args = CliArgs::default();
    let mut i = 0usize;
    while i < raw.len() {
        let token = raw[i].as_str();
        let (flag, inline_val) = match token.split_once('=') {
            Some((f, v)) => (f, Some(v)),
            None => (token, None),
        };
        let next_val = |idx: &mut usize, name: &str| -> Result<String, String> {
            if let Some(v) = inline_val {
                Ok(v.to_string())
            } else if *idx + 1 < raw.len() {
                *idx += 1;
                Ok(raw[*idx].clone())
            } else {
                Err(format!("missing value for {name}\n{USAGE}"))
            }
        };
        match flag {
            "-h" | "--help" => {
                args.help = true;
                return Ok(args);
            }
            "--size" => {
                let v = next_val(&mut i, "--size")?;
                let n: usize = v
                    .parse()
                    .map_err(|_| format!("invalid --size {v:?}; expected 4 or 8"))?;
                if n != 4 && n != 8 {
                    return Err(format!("invalid --size {n}; expected 4 or 8"));
                }
                args.sizes = vec![n];
            }
            "--trials" => {
                let v = next_val(&mut i, "--trials")?;
                let t: i128 = v
                    .parse()
                    .map_err(|_| format!("invalid --trials {v:?}; expected positive integer"))?;
                if t < 1 {
                    return Err("trials must be positive".to_string());
                }
                if t > MAX_TRIALS as i128 {
                    return Err(format!(
                        "trials {t} exceeds maximum supported value {MAX_TRIALS}"
                    ));
                }
                args.trials = t as usize;
            }
            "--seed" => {
                let v = next_val(&mut i, "--seed")?;
                args.seed = v
                    .parse()
                    .map_err(|_| format!("invalid --seed {v:?}; expected non-negative integer"))?;
            }
            "--csv" => {
                let v = next_val(&mut i, "--csv")?;
                args.csv = Some(PathBuf::from(v));
            }
            other => return Err(format!("unrecognized argument: {other}\n{USAGE}")),
        }
        i += 1;
    }
    Ok(args)
}

/// Execute the `recant-packings` CLI using process arguments.
pub fn run() -> Result<(), String> {
    let args = parse_args(env::args().skip(1))?;
    if args.help {
        println!("{USAGE}");
        return Ok(());
    }
    let report = build_report(&args.sizes, args.trials, args.seed, Receiver::default())?;
    if let Some(path) = &args.csv {
        write_csv(path, &report)?;
    }
    println!("{}", to_json_pretty(&report)?);
    Ok(())
}
