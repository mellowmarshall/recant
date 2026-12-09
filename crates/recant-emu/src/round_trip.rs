//! `--round-trip`: run until a step stops, flip the direction, back-run
//! as many steps, and check that the initial machine comes back. The first
//! run goes in the machine's direction (backward after `.dir bwd` or
//! `--backward`); the JSON keys `forward` and `backward` name the first and
//! the return run, and each run object's `dir` says which way it went.

use recant_emu::machine::{Dir, Machine};
use recant_emu::trace;

use crate::cli_args::Opts;
use crate::cli_json::{self as json, Obj};
use crate::cli_run::{Outcome, Tracer, run};

/// The first word where `a` and `b` differ, as `name: expected X found Y`.
fn first_word(name: impl Fn(usize) -> String, a: &[u32], b: &[u32]) -> Option<String> {
    let (k, (x, y)) = a.iter().zip(b).enumerate().find(|(_, (x, y))| x != y)?;
    Some(format!(
        "{}: expected {} found {}",
        name(k),
        *x as i32,
        *y as i32
    ))
}

/// The first difference between the initial machine `a` and `b`.
fn first_difference(a: &Machine, b: &Machine) -> Option<String> {
    let list = |v: &mut dyn Iterator<Item = &u32>| {
        let words: Vec<String> = v.map(|x| (*x as i32).to_string()).collect();
        format!("[{}]", words.join(" "))
    };
    if a.pc != b.pc {
        return Some(format!("pc: expected {} found {}", a.pc, b.pc));
    }
    if a.br != b.br {
        return Some(format!(
            "br: expected {} found {}",
            a.br as i32, b.br as i32
        ));
    }
    let reg = |k| format!("r{k}");
    first_word(reg, &a.regs, &b.regs)
        .or_else(|| first_word(|k| format!("park r{k}"), &a.park, &b.park))
        .or_else(|| first_word(|k| format!("mem[{k}]"), &a.mem, &b.mem))
        .or_else(|| {
            (a.input != b.input).then(|| {
                let (x, y) = (list(&mut a.input.iter()), list(&mut b.input.iter()));
                format!("input: expected {x} found {y}")
            })
        })
        .or_else(|| {
            (a.output != b.output).then(|| {
                let (x, y) = (list(&mut a.output.iter()), list(&mut b.output.iter()));
                format!("output: expected {x} found {y}")
            })
        })
}

/// The direction of a run, as the text output names it.
fn word(d: Dir) -> &'static str {
    match d {
        Dir::Forward => "forward",
        Dir::Backward => "backward",
    }
}

/// The direction of a run, as the trace names it.
fn letter(d: Dir) -> &'static str {
    match d {
        Dir::Forward => "F",
        Dir::Backward => "B",
    }
}

/// The text of the return run's end: it is bounded by the first run's
/// steps, so running all of them is completion, not a step limit.
fn return_text(b: &Outcome) -> String {
    match b.trap {
        Some(_) => b.text(),
        None => format!("completes {} steps", b.steps),
    }
}

/// Run the round trip from `m`; print the result. True if the initial
/// machine came back.
pub fn round_trip(o: &Opts, mut m: Machine) -> bool {
    let initial = m.clone();
    let dirs = [initial.dir, initial.dir.flip()];
    let mut tracer = Tracer::of(o);
    let fwd = run(&mut m, o.steps, tracer.as_mut(), o.stats);
    let back = fwd.trap.is_some().then(|| {
        m.dir = dirs[1];
        let back = run(&mut m, fwd.steps, tracer.as_mut(), o.stats);
        m.dir = initial.dir;
        back
    });
    let mismatch = match &back {
        None => Some(format!("{} run {}", word(dirs[0]), fwd.text())),
        Some(b) => match b.trap {
            Some(t) => Some(format!(
                "{} run stopped with {t} after {} of {} steps",
                word(dirs[1]),
                b.steps,
                fwd.steps
            )),
            None => first_difference(&initial, &m),
        },
    };
    let runs = Runs { fwd, back, dirs };
    if o.json {
        print_json(&runs, mismatch.as_deref(), tracer.as_ref());
    } else {
        print_text(&runs, mismatch.as_deref(), tracer.as_ref(), &m);
    }
    mismatch.is_none()
}

/// The first run, the return run if there was one, and their directions.
struct Runs {
    fwd: Outcome,
    back: Option<Outcome>,
    dirs: [Dir; 2],
}

fn print_json(r: &Runs, mismatch: Option<&str>, tracer: Option<&Tracer>) {
    let stop = |o: &Outcome, d: Dir| {
        Obj::default()
            .str("dir", letter(d))
            .raw("trap", json::trap(o.trap))
            .raw("steps", o.steps)
            .end()
    };
    let null = || "null".to_string();
    let ok = mismatch.is_none();
    let mut obj = Obj::default()
        .str("mode", "round-trip")
        .raw("ok", ok)
        .raw("restored", ok)
        .raw("forward", stop(&r.fwd, r.dirs[0]))
        .raw(
            "backward",
            r.back.as_ref().map_or_else(null, |b| stop(b, r.dirs[1])),
        )
        .raw("mismatch", mismatch.map_or_else(null, json::string));
    if let Some(t) = tracer {
        obj = t.json(obj);
    }
    if let Some(s) = &r.fwd.stats {
        let back = r.back.as_ref().and_then(|b| b.stats.as_ref());
        let stats = Obj::default()
            .raw("forward", s.json())
            .raw("backward", back.map_or_else(null, |s| s.json()));
        obj = obj.raw("stats", stats.end());
    }
    println!("{}", obj.end());
}

fn print_text(r: &Runs, mismatch: Option<&str>, tracer: Option<&Tracer>, m: &Machine) {
    if let Some(t) = tracer {
        t.print();
    }
    let [first, second] = r.dirs.map(word);
    let back_text = r
        .back
        .as_ref()
        .map_or_else(|| "not run".to_string(), return_text);
    println!(
        "round-trip: {first} run {}; {second} run {back_text}",
        r.fwd.text()
    );
    match mismatch {
        None => println!("ok: initial machine restored"),
        Some(why) => {
            println!("failed: {why}");
            print!("{}", trace::state(m));
        }
    }
    if let Some(s) = &r.fwd.stats {
        print!("{}", s.human(&format!("stats ({first})")));
    }
    if let Some(s) = r.back.as_ref().and_then(|b| b.stats.as_ref()) {
        print!("{}", s.human(&format!("stats ({second})")));
    }
}
