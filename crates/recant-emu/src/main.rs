//! `recant-emu`: assemble a PISA-T `.s` file and run it.

use std::fs::File;
use std::io::{self, BufReader, IsTerminal, Write};
use std::process::ExitCode;

use recant_emu::asm::{Program, assemble};
use recant_emu::check::check;
use recant_emu::debug::{Session, run_command_string, run_commands};
use recant_emu::disasm::{disassemble, word_text};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::Dir;

mod cli_args;
mod cli_flame;
mod cli_json;
mod cli_run;
mod overrides;
mod round_trip;
mod stats;

use cli_args::{Input, Opts, Script, parse, usage};
use cli_json::Obj;

fn open_script(path: &str) -> Result<File, String> {
    let file = File::open(path).map_err(|error| format!("{path}: {error}"))?;
    if file.metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(format!(
            "{path}: {}",
            io::Error::from(io::ErrorKind::IsADirectory)
        ));
    }
    Ok(file)
}

fn debug(o: &Opts, p: Program, script: Option<(&str, File)>) -> Result<(), String> {
    let mut session = Session::from_program(p, o.steps);
    let mut output = io::stdout().lock();
    if let Some(text) = &o.commands {
        run_command_string(&mut session, text, &mut output)?;
    } else if let Some((path, file)) = script {
        run_commands(&mut session, BufReader::new(file), &mut output, path, false)?;
    } else if let Some(Script::File(path)) = &o.script {
        let file = open_script(path)?;
        run_commands(&mut session, BufReader::new(file), &mut output, path, false)?;
    } else if let Some(Script::Stdin) = &o.script {
        run_commands(
            &mut session,
            io::stdin().lock(),
            &mut output,
            "stdin",
            false,
        )?;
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

/// `--check`: print the report, or the failure as JSON. True on success.
fn check_mode(o: &Opts, p: &Program) -> Result<bool, String> {
    let r = match check(p, o.steps) {
        Ok(r) => r,
        Err(e) if o.json => {
            let error = format!("{}: {e}", o.source_name());
            let obj = Obj::default().str("mode", "check").raw("ok", false);
            println!("{}", obj.str("error", &error).end());
            return Ok(false);
        }
        Err(e) => return Err(format!("{}: {e}", o.source_name())),
    };
    if o.json {
        let obj = Obj::default()
            .str("mode", "check")
            .raw("ok", true)
            .raw("run", cli_json::stop(Some(r.run.0), r.run.1))
            .raw("back", cli_json::stop(Some(r.back.0), r.back.1));
        println!("{}", obj.end());
    } else {
        println!(
            "ok: run stops with {} after {} steps; back run stops with {} after {} steps",
            r.run.0, r.run.1, r.back.0, r.back.1
        );
    }
    Ok(true)
}

/// `--disasm`: the listing, as text or JSON.
fn disasm_mode(o: &Opts, prog: &[u32]) {
    if !o.json {
        print!("{}", disassemble(prog));
        return;
    }
    let instructions = prog.iter().enumerate().map(|(pc, &w)| {
        Obj::default()
            .raw("pc", pc)
            .raw("word", w)
            .str("hex", &format!("{w:#010x}"))
            .str("text", &word_text(w))
            .end()
    });
    let obj = Obj::default().str("mode", "disasm");
    println!(
        "{}",
        obj.raw("instructions", cli_json::array(instructions)).end()
    );
}

/// `--zero-burn`: refuse a program that contains any BURN instruction.
fn zero_burn(o: &Opts, prog: &[u32]) -> Result<(), String> {
    let mut burns = prog
        .iter()
        .enumerate()
        .filter(|&(_, &w)| matches!(decode(w), Instr::Burn { .. }))
        .map(|(pc, _)| pc);
    let Some(first) = burns.next() else {
        return Ok(());
    };
    let count = 1 + burns.count();
    Err(format!(
        "{}: --zero-burn failed: program contains {count} BURN instruction(s) (first at pc={first})",
        o.source_name()
    ))
}

/// Run the mode the options name. True on success; false when a check or
/// round trip failed after printing its result.
fn main_inner(o: &Opts) -> Result<bool, String> {
    let script = match (&o.input, &o.script) {
        (Input::Stdin, Some(Script::File(path))) => Some((path.as_str(), open_script(path)?)),
        _ => None,
    };
    let src = match &o.input {
        Input::File(path) => std::fs::read_to_string(path),
        Input::Stdin => io::read_to_string(io::stdin().lock()),
    }
    .map_err(|e| format!("{}: {e}", o.source_name()))?;
    let mut p = assemble(&src).map_err(|e| format!("{}: {e}", o.source_name()))?;
    o.overrides.apply(&mut p.machine)?;
    if o.zero_burn {
        zero_burn(o, &p.machine.prog)?;
    }
    if o.debug {
        return debug(o, p, script).map(|()| true);
    }
    if o.disasm {
        disasm_mode(o, &p.machine.prog);
        return Ok(true);
    }
    if o.backward {
        p.machine.dir = Dir::Backward;
    }
    if o.check {
        return check_mode(o, &p);
    }
    if o.round_trip {
        return Ok(round_trip::round_trip(o, p.machine));
    }
    cli_run::run_mode(o, p)?;
    Ok(true)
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
            println!("{}", cli_args::help());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("recant-emu: {e}\n{}", usage());
            return ExitCode::FAILURE;
        }
    };
    match main_inner(&o) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("recant-emu: {e}");
            ExitCode::FAILURE
        }
    }
}
