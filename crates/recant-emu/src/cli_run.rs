//! Runs for the command line: the step loop with its bounded trace and
//! statistics, and the output of a plain run.

use recant_emu::asm::Program;
use recant_emu::disasm::word_text;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::profile::ProfileConfig;
use recant_emu::profile_stack::profile_stack_program;
use recant_emu::step::{run_counted, step};
use recant_emu::trace;

use crate::cli_args::Opts;
use crate::cli_flame;
use crate::cli_json::{self as json, Obj};
use crate::stats::{Stats, StepCapture};

/// The trace events of one or more runs, each as a text line or a JSON
/// object. Only the first `limit` are kept; the rest are counted.
pub struct Tracer {
    limit: Option<u64>,
    json: bool,
    lines: Vec<String>,
    events: u64,
}

impl Tracer {
    /// A tracer for the options, if they ask for a trace.
    pub fn of(o: &Opts) -> Option<Tracer> {
        o.trace.then(|| Tracer {
            limit: o.trace_limit,
            json: o.json,
            lines: Vec::new(),
            events: 0,
        })
    }

    fn captures(&self) -> bool {
        self.limit.is_none_or(|l| (self.lines.len() as u64) < l)
    }

    fn skip(&mut self) {
        self.events += 1;
    }

    fn record(&mut self, n: u64, before: &Machine, outcome: Result<&Machine, Trap>) {
        self.events += 1;
        if !self.captures() {
            return;
        }
        self.lines.push(if self.json {
            event(n, before, outcome)
        } else {
            trace::line(n, before, outcome)
        });
    }

    fn truncated(&self) -> bool {
        self.events > self.lines.len() as u64
    }

    /// Print the text lines and, if events were dropped, a notice.
    pub fn print(&self) {
        for l in &self.lines {
            println!("{l}");
        }
        if self.truncated() {
            println!(
                "... (trace truncated at {} of {} events)",
                self.lines.len(),
                self.events
            );
        }
    }

    /// Add `trace` and `trace_truncated` to `o`.
    pub fn json(&self, o: Obj) -> Obj {
        o.raw("trace", json::array(&self.lines))
            .raw("trace_truncated", self.truncated())
    }
}

/// One trace event as a JSON object.
fn event(n: u64, before: &Machine, outcome: Result<&Machine, Trap>) -> String {
    let pc = trace::step_pc(before);
    let instr = before
        .prog
        .get(pc as usize)
        .map_or_else(|| "-".to_string(), |&w| word_text(w));
    let (changes, stop) = match outcome {
        Ok(after) => (trace::changes(before, after), None),
        Err(t) => (Vec::new(), Some(t)),
    };
    let dir = match before.dir {
        Dir::Forward => "F",
        Dir::Backward => "B",
    };
    Obj::default()
        .raw("step", n)
        .str("dir", dir)
        .raw("pc", pc)
        .str("instr", &instr)
        .raw(
            "changes",
            json::array(changes.iter().map(|c| json::string(c))),
        )
        .raw("stop", json::trap(stop))
        .end()
}

/// How a run ended.
pub struct Outcome {
    /// The trap of the stopping step; `None` at the step limit.
    pub trap: Option<Trap>,
    /// Completed steps; the stopping step does not count.
    pub steps: u64,
    /// Statistics, if asked for.
    pub stats: Option<Stats>,
}

impl Outcome {
    /// The text of the stop: `stops with T after N steps`.
    pub fn text(&self) -> String {
        match self.trap {
            Some(t) => format!("stops with {t} after {} steps", self.steps),
            None => format!("reaches the step limit after {} steps", self.steps),
        }
    }
}

fn run_plain(m: &mut Machine, limit: u64) -> Outcome {
    let initial = std::mem::replace(m, Machine::new(Vec::new(), 0, 0));
    let (res, attempted) = run_counted(limit, Res::Run(initial));
    let (trap, end) = match res {
        Res::Run(end) => (None, end),
        Res::Stop(t, end) => (Some(t), end),
    };
    *m = end;
    let steps = if trap.is_some() {
        attempted - 1
    } else {
        attempted
    };
    Outcome {
        trap,
        steps,
        stats: None,
    }
}

/// Step `m` in its direction until a step stops, at most `limit` attempts.
pub fn run(m: &mut Machine, limit: u64, mut tracer: Option<&mut Tracer>, stats: bool) -> Outcome {
    if tracer.is_none() && !stats {
        return run_plain(m, limit);
    }
    let mut stats = stats.then(|| Stats::new(m));
    let mut n = 0;
    let trap = loop {
        if n == limit {
            break None;
        }
        let before = tracer
            .as_deref()
            .is_some_and(Tracer::captures)
            .then(|| m.clone());
        let captured = stats.as_ref().map(|_| StepCapture::of(m));
        let r = step(m);
        n += 1;
        if let Some(t) = tracer.as_deref_mut() {
            match &before {
                Some(b) => t.record(n, b, r.map(|()| &*m)),
                None => t.skip(),
            }
        }
        if let (Ok(()), Some(s), Some(c)) = (r, stats.as_mut(), captured) {
            s.commit(c, m);
        }
        if let Err(t) = r {
            break Some(t);
        }
    };
    let steps = if trap.is_some() { n - 1 } else { n };
    Outcome { trap, steps, stats }
}

/// A profile supplies the run's stop and machine, so each step is charged once.
pub fn run_mode(o: &Opts, program: Program) -> Result<(), String> {
    let mut tracer = Tracer::of(o);
    let (m, out, profile) = if o.profiling() {
        cli_flame::check_paths(o)?;
        let config = ProfileConfig::default().with_step_limit(o.steps);
        let run = profile_stack_program(&program, &config);
        cli_flame::export(o, &run.report)?;
        let (Res::Run(m) | Res::Stop(_, m)) = run.result;
        let out = Outcome {
            trap: run.report.stop_trap,
            steps: run.report.total_steps,
            stats: None,
        };
        (m, out, o.stack_profile.then_some(run.report))
    } else {
        let mut m = program.machine;
        let out = run(&mut m, o.steps, tracer.as_mut(), o.stats);
        (m, out, None)
    };
    if o.json {
        let status = if out.trap.is_some() {
            "stopped"
        } else {
            "running"
        };
        let mut obj = Obj::default()
            .str("mode", "run")
            .str("status", status)
            .raw("trap", json::trap(out.trap))
            .raw("steps", out.steps);
        obj = json::machine(obj, &m);
        if let Some(t) = &tracer {
            obj = t.json(obj);
        }
        if let Some(s) = &out.stats {
            obj = obj.raw("stats", s.json());
        }
        if let Some(p) = &profile {
            obj = obj.raw("stack_profile", json::stack_profile(p));
        }
        println!("{}", obj.end());
        return Ok(());
    }
    if let Some(t) = &tracer {
        t.print();
    }
    match out.trap {
        Some(t) => println!(
            "stopped: {t} at step {} ({} steps ran)",
            out.steps + 1,
            out.steps
        ),
        None => println!("running: step limit {} reached", out.steps),
    }
    print!("{}", trace::state(&m));
    if let Some(s) = &out.stats {
        print!("{}", s.human("stats"));
    }
    if let Some(p) = &profile {
        cli_flame::print(p);
    }
    Ok(())
}
