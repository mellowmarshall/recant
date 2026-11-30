//! `recant-viz [-o OUT.html] [--cycles N] [--samples N] [--columns N]`
//! `recant-viz --arch [--root DIR] [--crate NAME] [--unclustered] [-o OUT.html]`
//! `recant-viz --trace FILE.rc [--store W,W,...] [--max-steps N] [-o OUT.html]`
//!
//! Default mode runs the report kernels on the engine model, prices them,
//! runs the charge-map programs on the emulator, reads the SPICE records,
//! and writes the self-contained HTML page of `recant_viz::page::html` to
//! OUT.html, or to stdout without `-o`.
//!
//! `--arch` mode scans a Cargo workspace's crates and internal Rust module
//! trees directly and writes the self-contained code architecture DAG page
//! (`recant_viz::arch_page::html`, or `crate_html` with `--crate NAME`).
//!
//! `--trace` mode compiles a `.rc` program, captures its forward and
//! backward PISA-T execution on `recant-emu`, and writes the self-contained
//! interactive time-travel debugger (`recant_viz::trace_page::html`).

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use recant_viz::arch_page;
use recant_viz::arch_scan::{find_workspace_root, scan_workspace};
use recant_viz::report::{Options, Report};
use recant_viz::trace_page;
use recant_viz::trace_run::{TraceOptions, parse_store, trace_file};

const USAGE: &str = concat!(
    "usage: recant-viz [-o OUT.html] [--cycles N] [--samples N] [--columns N]\n",
    "       recant-viz --arch [--root DIR] [--crate NAME] [--unclustered] [-o OUT.html]\n",
    "       recant-viz --trace FILE.rc [--store W,W,...] [--max-steps N] [-o OUT.html]",
);

enum Mode {
    Report(Options),
    Arch {
        root: Option<PathBuf>,
        krate: Option<String>,
        unclustered: bool,
    },
    Trace {
        file: PathBuf,
        options: TraceOptions,
    },
}

/// The parsed command line: execution mode and output path.
fn parse(args: &[String]) -> Result<(Mode, Option<String>), String> {
    let mut o = Options::default();
    let mut out = None;
    let mut arch = false;
    let mut root = None;
    let mut krate = None;
    let mut unclustered = false;
    let mut trace: Option<PathBuf> = None;
    let mut store: Option<Vec<u32>> = None;
    let mut max_steps: Option<usize> = None;
    let mut report_flags = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or(format!("{a} needs a value"));
        let count = |v: &String| match v.parse::<usize>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(format!("{a}: not a positive count: {v}")),
        };
        match a.as_str() {
            "-o" => out = Some(value()?.clone()),
            "--cycles" => {
                o.window = count(value()?)?;
                report_flags = true;
            }
            "--samples" => {
                o.samples = count(value()?)?;
                report_flags = true;
            }
            "--columns" => {
                o.columns = count(value()?)?;
                report_flags = true;
            }
            "--arch" => arch = true,
            "--root" => root = Some(PathBuf::from(value()?)),
            "--crate" => krate = Some(value()?.clone()),
            "--unclustered" => unclustered = true,
            "--trace" => trace = Some(PathBuf::from(value()?)),
            "--store" => store = Some(parse_store(value()?)?),
            "--max-steps" => max_steps = Some(count(value()?)?),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    let arch_flags = root.is_some() || krate.is_some() || unclustered;
    let trace_flags = store.is_some() || max_steps.is_some();

    if arch && trace.is_some() {
        return Err("--arch and --trace cannot be combined".to_string());
    }
    if arch {
        if report_flags || trace_flags {
            return Err("--arch cannot be combined with report or --trace flags".to_string());
        }
        Ok((
            Mode::Arch {
                root,
                krate,
                unclustered,
            },
            out,
        ))
    } else if let Some(file) = trace {
        if report_flags || arch_flags {
            return Err("--trace cannot be combined with report or --arch flags".to_string());
        }
        let mut options = TraceOptions {
            store,
            ..TraceOptions::default()
        };
        if let Some(m) = max_steps {
            options.max_steps = m;
        }
        Ok((Mode::Trace { file, options }, out))
    } else {
        if arch_flags {
            return Err("--root/--crate/--unclustered require --arch".to_string());
        }
        if trace_flags {
            return Err("--store/--max-steps require --trace".to_string());
        }
        Ok((Mode::Report(o), out))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (mode, out) = match parse(&args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("recant-viz: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let html_res = match mode {
        Mode::Report(options) => Report::gather(options).and_then(|r| recant_viz::page::html(&r)),
        Mode::Arch {
            root,
            krate,
            unclustered,
        } => {
            let ws_root = match root {
                Some(dir) => Ok(dir),
                None => std::env::current_dir()
                    .map_err(|e| format!("current dir: {e}"))
                    .and_then(|d| find_workspace_root(&d)),
            };
            ws_root.and_then(|r| {
                let arch = scan_workspace(&r, unclustered)?;
                match krate {
                    Some(name) => arch_page::crate_html(&arch, &name),
                    None => arch_page::html(&arch),
                }
            })
        }
        Mode::Trace { file, options } => {
            trace_file(&file, &options).and_then(|t| trace_page::html(&t))
        }
    };
    let html = match html_res {
        Ok(h) => h,
        Err(e) => {
            eprintln!("recant-viz: {e}");
            return ExitCode::from(1);
        }
    };
    let written = match &out {
        Some(path) => std::fs::write(path, html).map_err(|e| format!("{path}: {e}")),
        None => std::io::stdout()
            .lock()
            .write_all(html.as_bytes())
            .map_err(|e| format!("stdout: {e}")),
    };
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("recant-viz: {e}");
            ExitCode::from(1)
        }
    }
}
