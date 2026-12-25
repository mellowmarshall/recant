//! `recant run --round-trip` and `recant run --engine both`: a run checked
//! by its inverse, or by the other engine, and the verdict as its exit.

use crate::args::{Engine, RunOpts};
use crate::exit::Exit;
use crate::run_trace::Flags;
use crate::stages;
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_syntax::host_layout::Layout;
use recant_syntax::render::string;

#[doc = "The checks `recant run` adds to a run."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    #[doc = "Run backward from the final store and require the start store."]
    pub round_trip: bool,
    #[doc = "Run on both engines and require equal results."]
    pub both: bool,
}

pub(crate) fn mode<'a>(get: &impl Fn(&str) -> Option<Option<&'a str>>) -> Result<Mode, String> {
    let m = Mode {
        round_trip: get("--round-trip").is_some(),
        both: get("--engine") == Some(Some("both")),
    };
    let traced = get("--trace").is_some() || get("--trace-limit").is_some();
    if m.round_trip && get("--backward").is_some() {
        return Err("--round-trip cannot be combined with --backward".into());
    }
    if m.round_trip && traced {
        return Err("--round-trip cannot be combined with --trace".into());
    }
    if m.both && traced {
        return Err("--engine both cannot be combined with --trace".into());
    }
    Ok(m)
}

struct Leg {
    line: String,
    store: Option<Vec<u32>>,
    output: Vec<u32>,
}

struct Report {
    engine: &'static str,
    run: Leg,
    back: Option<Result<Leg, String>>,
}

impl Report {
    fn round_trip(&self) -> Option<Result<(), String>> {
        let back = self.back.as_ref()?;
        Some(match (&self.run.store, back) {
            (None, _) => Err(format!("forward: {}", self.run.line)),
            (Some(_), Err(why)) => Err(why.clone()),
            (Some(_), Ok(_)) => Ok(()),
        })
    }

    fn passed(&self) -> bool {
        self.run.store.is_some() && self.round_trip().is_none_or(|r| r.is_ok())
    }
}

fn leg_prepared(
    c: &wf::Checked,
    prep: &mut stages::Prepared,
    o: &RunOpts,
    backward: bool,
    store: &[u32],
    input: &[u32],
) -> Result<Leg, Exit> {
    let (line, exit, end, output) = stages::execute_prepared(c, prep, o, backward, store, input)?;
    let store = end.filter(|_| exit == Exit::Ok);
    Ok(Leg {
        line,
        store,
        output,
    })
}

fn verify_back(b: Leg, start: &[u32]) -> Result<Leg, String> {
    match b.store.as_deref() {
        None => Err(format!("backward: {}", b.line)),
        Some(s) if s != start => Err(format!("backward: store mismatch: got {s:?}")),
        Some(_) => Ok(b),
    }
}

fn report_prepared(
    c: &wf::Checked,
    prep: &mut stages::Prepared,
    o: &RunOpts,
    start: &[u32],
    input: &[u32],
    rt: bool,
) -> Result<Report, Exit> {
    let engine = match prep {
        stages::Prepared::Mir => "mir",
        stages::Prepared::Emu(_) => "emu",
        stages::Prepared::Native(_) => "native",
    };
    let run = leg_prepared(c, prep, o, o.backward, start, input)?;
    let back = match (&run.store, rt) {
        (Some(end), true) => {
            let back = leg_prepared(c, prep, o, true, end, &[])?;
            Some(verify_back(back, start))
        }
        (None, true) => Some(Err(format!("forward: {}", run.line))),
        (_, false) => None,
    };
    Ok(Report { engine, run, back })
}

fn run_reports(
    m: &Module,
    opts: &RunOpts,
    start: &[u32],
    input: &[u32],
    mode: Mode,
) -> Result<Vec<Report>, Exit> {
    let engines: &[Engine] = match mode.both {
        true => &[Engine::Mir, Engine::Emu],
        false => &[opts.engine],
    };
    let msize = crate::native_run::store_memory(m, start);
    stages::checked(m, |c| {
        engines
            .iter()
            .map(|&e| {
                let mut prep = stages::prepare(c, e, msize)?;
                report_prepared(c, &mut prep, opts, start, input, mode.round_trip)
            })
            .collect()
    })
}

struct Named<'a> {
    layout: Option<&'a Layout>,
    vars: &'a [String],
}

impl Named<'_> {
    fn json(&self, store: Option<&[u32]>) -> Result<String, Exit> {
        match self.layout {
            None => Ok(String::new()),
            Some(l) => crate::named_store_render::report(l, self.vars, store, true),
        }
    }

    fn human(&self, store: Option<&[u32]>) -> Result<String, Exit> {
        match self.layout {
            None => Ok(String::new()),
            Some(l) => crate::named_store_render::report(l, self.vars, store, false),
        }
    }
}

fn words(ws: Option<&[u32]>) -> String {
    ws.map_or("null".into(), |w| format!("{w:?}"))
}

fn reason(r: Option<&str>) -> String {
    r.map_or("null".into(), string)
}

fn rt_human(r: &Report) -> String {
    match r.round_trip() {
        None => String::new(),
        Some(Ok(())) => "roundtrip: ok\n".into(),
        Some(Err(why)) => format!("roundtrip: failed ({why})\n"),
    }
}

fn body(r: &Report, named: &Named<'_>) -> Result<String, Exit> {
    let outcome = match r.run.store {
        Some(_) => "ok",
        None => r.run.line.as_str(),
    };
    let mut text = format!(
        "\"outcome\":{},\"store\":{},\"output\":{:?}{}",
        string(outcome),
        words(r.run.store.as_deref()),
        r.run.output,
        named.json(r.run.store.as_deref())?
    );
    if let Some(rt) = r.round_trip() {
        let back = r.back.as_ref().and_then(|b| b.as_ref().ok());
        text += &format!(
            ",\"roundtrip\":{{\"ok\":{},\"reason\":{},\"store\":{}}}",
            rt.is_ok(),
            reason(rt.as_ref().err().map(String::as_str)),
            words(back.and_then(|b| b.store.as_deref()))
        );
    }
    Ok(text)
}

fn compare(mir: &Report, emu: &Report) -> (bool, bool, Option<String>) {
    let matched = mir.run.line == emu.run.line
        && mir.run.store == emu.run.store
        && mir.run.output == emu.run.output
        && mir.round_trip() == emu.round_trip();
    let failed_runs: Vec<String> = [mir, emu]
        .into_iter()
        .filter(|r| r.run.store.is_none())
        .map(|r| format!("{}: {}", r.engine, r.run.line))
        .collect();
    if !failed_runs.is_empty() {
        let why = match matched {
            true => format!("both: {}", mir.run.line),
            false => failed_runs.join("; "),
        };
        return (matched, false, Some(why));
    }
    if mir.run.store != emu.run.store {
        return (false, false, Some("stores differ".into()));
    }
    if mir.run.output != emu.run.output {
        return (false, false, Some("outputs differ".into()));
    }
    let failed_rt: Vec<String> = [mir, emu]
        .into_iter()
        .filter_map(|r| match r.round_trip() {
            Some(Err(why)) => Some(format!("{} roundtrip: {why}", r.engine)),
            _ => None,
        })
        .collect();
    if !failed_rt.is_empty() {
        let why = match (matched, mir.round_trip()) {
            (true, Some(Err(w))) => format!("both roundtrip: {w}"),
            _ => failed_rt.join("; "),
        };
        return (matched, false, Some(why));
    }
    (true, true, None)
}

pub(crate) fn command(
    m: &Module,
    opts: &RunOpts,
    input: &[u32],
    opt: bool,
    layout: Option<&Layout>,
    (
        mode,
        Flags {
            json,
            pebbled,
            parked,
            scheduled,
            ..
        },
    ): (Mode, Flags),
) -> Result<Exit, Exit> {
    let named = Named {
        layout,
        vars: &m.vars,
    };
    let start = stages::start(m, opts)?;
    let reports = run_reports(m, opts, &start, input, mode)?;
    let direction = if opts.backward { "backward" } else { "forward" };
    let head = format!(
        "{{\"schema\":\"recant.run.v1\",\"engine\":{},\"direction\":\"{direction}\",\"opt\":{opt},{}{}{}\"start\":{start:?}",
        string(match mode.both {
            true => "both",
            false => reports[0].engine,
        }),
        match pebbled {
            true => "\"opt_pebble\":true,",
            false => "",
        },
        match parked {
            true => "\"opt_park\":true,",
            false => "",
        },
        match scheduled {
            true => "\"opt_sched\":true,",
            false => "",
        }
    );
    let (text, passed) = match reports.as_slice() {
        [mir, emu] => {
            let (matched, passed, why) = compare(mir, emu);
            let text = match json {
                true => format!(
                    "{head},\"match\":{matched},\"passed\":{passed},\"reason\":{},\"mir\":{{{}}},\"emu\":{{{}}}}}\n",
                    reason(why.as_deref()),
                    body(mir, &named)?,
                    body(emu, &named)?
                ),
                false => {
                    let mut t = String::new();
                    for r in [mir, emu] {
                        let out = stages::output_suffix(&r.run.output);
                        t += &format!("{}: {}{out}\n{}", r.engine, r.run.line, rt_human(r));
                    }
                    match (matched, &why) {
                        (true, None) => t += "engines: match\n",
                        (true, Some(w)) => t += &format!("engines: match\ncheck: failed ({w})\n"),
                        (false, Some(w)) => t += &format!("engines: diverge ({w})\n"),
                        (false, None) => t += "engines: diverge\n",
                    }
                    t + &named.human(mir.run.store.as_deref().filter(|_| passed))?
                }
            };
            (text, passed)
        }
        [r] => {
            let text = match json {
                true => format!("{head},{}}}\n", body(r, &named)?),
                false => format!(
                    "{}{}\n{}{}",
                    r.run.line,
                    stages::output_suffix(&r.run.output),
                    named.human(r.run.store.as_deref())?,
                    rt_human(r)
                ),
            };
            (text, r.passed())
        }
        _ => return Err(Exit::Internal),
    };
    stages::say(&text)?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
    use recant_emu::step::DEFAULT_STEPS;
    use recant_meter::{Unit, measure};

    const KERNEL: &str = "\
edition \"2027\"
x: u32
y: u32
fn main() { x += 1; y += x }
";

    const ASSERT_FAIL: &str = "\
edition \"2027\"
x: u32
fn main() { assert x == 1; x += 1 }
";

    const BURN: &str = "\
a b
procedure main
  if a == 0 then
    skip
  else
    b += a;
    burn a
  fi b == 0
";

    fn parse(src: &str) -> Module {
        let diag = stages::diagnose(src).expect("diagnose");
        diag.expect("valid module")
    }

    fn opts(engine: Engine, backward: bool) -> RunOpts {
        RunOpts {
            store: None,
            backward,
            engine,
            fuel: DEFAULT_FUEL,
            budget: DEFAULT_BUDGET,
            steps: DEFAULT_STEPS,
        }
    }

    fn leg(line: &str, store: Option<Vec<u32>>) -> Leg {
        Leg {
            line: line.into(),
            store,
            output: Vec::new(),
        }
    }

    #[test]
    fn round_trip_both_compiles_emu_once() {
        let m = parse(KERNEL);
        let (compiled, one) = measure(|| stages::checked(&m, |c| stages::build_mem(c, 0)));
        assert!(compiled.is_ok());
        let single_compile = one.get(Unit::Compile);
        assert!(single_compile > 0);
        let mode = Mode {
            round_trip: true,
            both: true,
        };
        let fwd = opts(Engine::Mir, false);
        let (reports, rt_work) = measure(|| run_reports(&m, &fwd, &[4, 0], &[], mode));
        let reports = reports.expect("reports");
        assert_eq!(rt_work.get(Unit::Compile), single_compile);
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].engine, "mir");
        assert_eq!(reports[1].engine, "emu");
        assert_eq!(compare(&reports[0], &reports[1]), (true, true, None));
        for r in &reports {
            assert!(r.passed());
            assert_eq!(r.run.store.as_deref(), Some(&[5, 5][..]));
            let back = r.back.as_ref().expect("roundtrip");
            let back = back.as_ref().expect("back ok");
            assert_eq!(back.store.as_deref(), Some(&[4, 0][..]));
        }
    }

    #[test]
    fn round_trip_reports_forward_stop_horizon_and_store_mismatch() {
        let mode = Mode {
            round_trip: true,
            both: true,
        };
        let fwd = opts(Engine::Mir, false);
        let m_assert = parse(ASSERT_FAIL);
        let reports = run_reports(&m_assert, &fwd, &[0], &[], mode).expect("reports");
        let got = compare(&reports[0], &reports[1]);
        let why = Some(String::from("both: stop SAssert"));
        assert_eq!(got, (true, false, why));
        for r in &reports {
            assert!(!r.passed());
            let want = Some(Err(String::from("forward: stop SAssert")));
            assert_eq!(r.round_trip(), want);
        }
        let m_burn = parse(BURN);
        let reports = run_reports(&m_burn, &fwd, &[3, 0], &[], mode).expect("reports");
        let got = compare(&reports[0], &reports[1]);
        let why = Some(String::from("both roundtrip: backward: stop SHorizon"));
        assert_eq!(got, (true, false, why));
        for r in &reports {
            assert!(!r.passed());
            assert_eq!(r.run.store.as_deref(), Some(&[0, 3][..]));
            let want = Some(Err(String::from("backward: stop SHorizon")));
            assert_eq!(r.round_trip(), want);
        }
        let mismatch = verify_back(leg("[9, 9]", Some(vec![9, 9])), &[4, 0]);
        let want = Some("backward: store mismatch: got [9, 9]");
        assert_eq!(mismatch.err().as_deref(), want);
        assert!(verify_back(leg("[4, 0]", Some(vec![4, 0])), &[4, 0]).is_ok());
    }

    #[test]
    fn both_engines_backward_without_round_trip() {
        let m = parse(KERNEL);
        let mode = Mode {
            round_trip: false,
            both: true,
        };
        let back = opts(Engine::Mir, true);
        let reports = run_reports(&m, &back, &[5, 5], &[], mode).expect("reports");
        assert_eq!(compare(&reports[0], &reports[1]), (true, true, None));
        for r in &reports {
            assert!(r.passed());
            assert!(r.back.is_none());
            assert_eq!(r.run.store.as_deref(), Some(&[4, 0][..]));
        }
    }
}
