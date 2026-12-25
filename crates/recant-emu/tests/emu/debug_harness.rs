use std::convert::Infallible;
use std::fs;
use std::io::Cursor;

use recant_emu::asm::{Program, assemble};
use recant_emu::debug::{RunReport, Session, Stop, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

use crate::cli_harness::programs_dir;

const PROMPT: &str = "recant-emu> ";

pub(crate) type Observed = (Machine, i128, String, String, u64);

pub(crate) fn load_program(name: &str) -> Program {
    let path = programs_dir().join(name);
    let source = fs::read_to_string(&path).unwrap();
    assemble(&source).unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub(crate) fn inline(source: &str, max_steps: u64) -> Session {
    let program = assemble(source).unwrap_or_else(|error| panic!("{error}"));
    Session::from_program(program, max_steps)
}

pub(crate) fn fixture(name: &str, max_steps: u64) -> Session {
    Session::from_program(load_program(name), max_steps)
}

pub(crate) fn run(session: &mut Session, commands: &str) -> Result<String, String> {
    let mut out = Vec::new();
    run_command_string(session, commands, &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

pub(crate) fn ok(session: &mut Session, commands: &str) -> String {
    run(session, commands).unwrap_or_else(|error| panic!("{commands}: {error}"))
}

pub(crate) fn err_raw(session: &mut Session, commands: &str) -> String {
    run(session, commands).expect_err(commands)
}

pub(crate) fn err(session: &mut Session, commands: &str) -> String {
    let error = err_raw(session, commands);
    error.strip_prefix("--commands:1: ").unwrap().to_string()
}

pub(crate) fn report(steps: u64, stop: Stop) -> RunReport {
    RunReport { steps, stop }
}

pub(crate) fn trapped(steps: u64, pc: u32, trap: Trap) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Trap { pc, trap },
    }
}

pub(crate) fn halt(pc: u32) -> Stop {
    Stop::Trap {
        pc,
        trap: Trap::THalt,
    }
}

pub(crate) fn step(session: &mut Session, count: u64) -> RunReport {
    session.step(count, |_| Ok::<_, Infallible>(())).unwrap()
}

pub(crate) fn step_back(session: &mut Session, count: u64) -> RunReport {
    session
        .step_back(count, |_| Ok::<_, Infallible>(()))
        .unwrap()
}

pub(crate) fn snapshot(session: &Session) -> (Machine, i128) {
    (session.machine().clone(), session.position())
}

pub(crate) fn observed(session: &mut Session) -> Observed {
    (
        session.machine().clone(),
        session.position(),
        ok(session, "status"),
        ok(session, "diff prev"),
        session.totals().executed(),
    )
}

pub(crate) fn interactive(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "stdin", true).unwrap();
    String::from_utf8(out).unwrap()
}

pub(crate) fn batch(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "script", false).unwrap();
    String::from_utf8(out).unwrap()
}

pub(crate) fn prompted(parts: &[&str]) -> String {
    parts.iter().map(|part| format!("{PROMPT}{part}")).collect()
}

pub(crate) fn invalid(command: &str) -> String {
    format!("invalid command or arguments for '{command}' (see help)")
}
