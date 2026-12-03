//! `recant-emu`: assemble a PISA-T `.s` file and run it.

use std::fs::File;
use std::io::{self, BufReader, IsTerminal, Write};
use std::process::ExitCode;

use recant_emu::asm::{Program, assemble};
use recant_emu::check::check;
use recant_emu::debug::{Session, run_commands};
use recant_emu::disasm::disassemble;
use recant_emu::machine::Dir;
use recant_emu::step::{DEFAULT_STEPS, step};
use recant_emu::trace;

fn usage() -> String {
    format!(
        "usage: recant-emu [--trace] [--backward] [--steps N] [--check | --disasm] FILE.s
       recant-emu --debug [--script FILE] [--steps N] FILE.s

  --trace      print one line per step
  --backward   start in the backward direction (overrides .dir)
  --steps N    stop after at most N steps (default {DEFAULT_STEPS})
  --check      run, back-run, and check the file's .expect directives
  --disasm     print the assembled program and exit
  --debug      read debugger commands from stdin
  --script     read debugger commands from FILE (implies --debug)

In debug mode, --steps sets the limit per execution command."
    )
}

/// Command-line options.
struct Opts {
    trace: bool,
    backward: bool,
    steps: u64,
    check: bool,
    disasm: bool,
    debug: bool,
    script: Option<String>,
    file: String,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        trace: false,
        backward: false,
        steps: DEFAULT_STEPS,
        check: false,
        disasm: false,
        debug: false,
        script: None,
        file: String::new(),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--trace" => o.trace = true,
            "--backward" => o.backward = true,
            "--check" => o.check = true,
            "--disasm" => o.disasm = true,
            "--debug" => o.debug = true,
            "--script" => {
                if o.script.is_some() {
                    return Err("--script can only be given once".into());
                }
                o.script = Some(
                    it.next()
                        .filter(|path| !path.starts_with('-'))
                        .ok_or("--script needs a file")?
                        .clone(),
                );
                o.debug = true;
            }
            "--steps" => {
                let n = it.next().ok_or("--steps needs a number")?;
                o.steps = n.parse().map_err(|_| format!("bad step count `{n}`"))?;
            }
            "-h" | "--help" => return Err(String::new()),
            f if !f.starts_with('-') && o.file.is_empty() => o.file = f.to_string(),
            f => return Err(format!("unexpected argument `{f}`")),
        }
    }
    if o.debug && (o.check || o.disasm || o.trace || o.backward) {
        return Err("--debug conflicts with --check, --disasm, --trace, and --backward".into());
    }
    if o.file.is_empty() {
        return Err("no input file".into());
    }
    Ok(o)
}

fn debug(o: &Opts, p: Program) -> Result<(), String> {
    let mut session = Session::from_program(p, o.steps);
    let mut output = io::stdout().lock();
    if let Some(path) = &o.script {
        let file = File::open(path).map_err(|error| format!("{path}: {error}"))?;
        run_commands(&mut session, BufReader::new(file), &mut output, path, false)?;
    } else {
        let input = io::stdin();
        let interactive = input.is_terminal();
        run_commands(
            &mut session,
            input.lock(),
            &mut output,
            "stdin",
            interactive,
        )?;
    }
    output.flush().map_err(|error| error.to_string())
}

fn main_inner(o: &Opts) -> Result<(), String> {
    let src = std::fs::read_to_string(&o.file).map_err(|e| format!("{}: {e}", o.file))?;
    let mut p = assemble(&src).map_err(|e| format!("{}: {e}", o.file))?;
    if o.debug {
        return debug(o, p);
    }
    if o.disasm {
        print!("{}", disassemble(&p.machine.prog));
        return Ok(());
    }
    if o.backward {
        p.machine.dir = Dir::Backward;
    }
    if o.check {
        let r = check(&p, o.steps).map_err(|e| format!("{}: {e}", o.file))?;
        println!(
            "ok: run stops with {} after {} steps; back run stops with {} after {} steps",
            r.run.0, r.run.1, r.back.0, r.back.1
        );
        return Ok(());
    }
    let mut m = p.machine;
    let mut n = 0;
    let stop = loop {
        if n == o.steps {
            break None;
        }
        let before = o.trace.then(|| m.clone());
        let r = step(&mut m);
        n += 1;
        if let Some(b) = &before {
            println!("{}", trace::line(n, b, r.map(|()| &m)));
        }
        if let Err(t) = r {
            break Some(t);
        }
    };
    match stop {
        Some(t) => println!("stopped: {t} at step {n} ({} steps ran)", n - 1),
        None => println!("running: step limit {n} reached"),
    }
    print!("{}", trace::state(&m));
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("recant-emu {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let o = match parse(&args) {
        Ok(o) => o,
        Err(e) if e.is_empty() => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("recant-emu: {e}\n{}", usage());
            return ExitCode::FAILURE;
        }
    };
    match main_inner(&o) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("recant-emu: {e}");
            ExitCode::FAILURE
        }
    }
}
