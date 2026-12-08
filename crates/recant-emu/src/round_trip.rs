//! `--round-trip`: run until a step stops, flip the direction, back-run
//! as many steps, and check that the initial machine comes back.

use recant_emu::machine::Machine;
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

/// Run the round trip from `m`; print the result. True if the initial
/// machine came back.
pub fn round_trip(o: &Opts, mut m: Machine) -> bool {
    let initial = m.clone();
    let mut tracer = Tracer::of(o);
    let fwd = run(&mut m, o.steps, tracer.as_mut(), o.stats);
    let back = fwd.trap.is_some().then(|| {
        m.dir = m.dir.flip();
        let back = run(&mut m, o.steps, tracer.as_mut(), o.stats);
        m.dir = initial.dir;
        back
    });
    let mismatch = match &back {
        None => Some(format!("forward run {}", fwd.text())),
        Some(b) => match b.trap {
            None => Some(format!("backward run {}", b.text())),
            Some(t) if b.steps != fwd.steps => Some(format!(
                "backward run stopped with {t} after {} of {} steps",
                b.steps, fwd.steps
            )),
            Some(_) => first_difference(&initial, &m),
        },
    };
    if o.json {
        print_json(&fwd, back.as_ref(), mismatch.as_deref(), tracer.as_ref());
    } else {
        print_text(
            &fwd,
            back.as_ref(),
            mismatch.as_deref(),
            tracer.as_ref(),
            &m,
        );
    }
    mismatch.is_none()
}

fn print_json(
    fwd: &Outcome,
    back: Option<&Outcome>,
    mismatch: Option<&str>,
    tracer: Option<&Tracer>,
) {
    let stop = |r: &Outcome| json::stop(r.trap, r.steps);
    let ok = mismatch.is_none();
    let mut obj = Obj::default()
        .str("mode", "round-trip")
        .raw("ok", ok)
        .raw("restored", ok)
        .raw("forward", stop(fwd))
        .raw("backward", back.map_or_else(|| "null".to_string(), stop))
        .raw(
            "mismatch",
            mismatch.map_or_else(|| "null".to_string(), json::string),
        );
    if let Some(t) = tracer {
        obj = t.json(obj);
    }
    if let Some(s) = &fwd.stats {
        let back = back.and_then(|b| b.stats.as_ref());
        let stats = Obj::default().raw("forward", s.json()).raw(
            "backward",
            back.map_or_else(|| "null".to_string(), |s| s.json()),
        );
        obj = obj.raw("stats", stats.end());
    }
    println!("{}", obj.end());
}

fn print_text(
    fwd: &Outcome,
    back: Option<&Outcome>,
    mismatch: Option<&str>,
    tracer: Option<&Tracer>,
    m: &Machine,
) {
    if let Some(t) = tracer {
        t.print();
    }
    let back_text = back.map_or_else(|| "not run".to_string(), Outcome::text);
    println!(
        "round-trip: forward run {}; backward run {back_text}",
        fwd.text()
    );
    match mismatch {
        None => println!("ok: initial machine restored"),
        Some(why) => {
            println!("failed: {why}");
            print!("{}", trace::state(m));
        }
    }
    if let Some(s) = &fwd.stats {
        print!("{}", s.human("stats (forward)"));
    }
    if let Some(s) = back.and_then(|b| b.stats.as_ref()) {
        print!("{}", s.human("stats (backward)"));
    }
}
