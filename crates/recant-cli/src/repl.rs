#![doc = "`recant repl`: an interactive and scriptable reversible scratchpad for edition \"2027\"."]

#[doc = "The command line of `recant repl`."]
pub mod args;
mod audit;
mod check;
mod engine;
mod exec;
mod format;
mod input;
mod inspect;
mod json;
mod marks;
mod path;
mod render;
mod session;
mod tools;
mod trace;

use crate::exit::Exit;
use crate::stages::{self, fail};
use exec::{Limits, Store};
use recant_mir::ir::Dir;
use session::Defs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

const HISTORY: usize = 256;

pub(crate) fn help() -> &'static str {
    render::HELP
}

pub(crate) struct Reply {
    text: String,
    value: Option<String>,
    fields: String,
}

fn reply(text: impl Into<String>) -> Result<Reply, String> {
    Ok(Reply {
        text: text.into(),
        value: None,
        fields: String::new(),
    })
}

#[derive(Clone)]
pub(super) struct State {
    defs: Defs,
    store: Store,
    runs: Vec<Option<String>>,
}

impl State {
    fn empty() -> State {
        State {
            defs: Defs::new(PathBuf::from(".")),
            store: Store::default(),
            runs: Vec::new(),
        }
    }

    fn load(file: &str, text: &str) -> Result<State, String> {
        let defs = Defs::load(Path::new(file), text)?;
        let built = check::defs(&defs)?;
        Ok(State {
            store: Store::default().relayout(&built),
            defs,
            runs: Vec::new(),
        })
    }
}

struct Repl {
    now: State,
    history: Vec<State>,
    redo: Vec<State>,
    marks: marks::Marks,
    limits: Limits,
    initial_limits: Limits,
    json: bool,
}

#[doc = "Run `recant repl` as `a` says."]
pub fn command(a: &args::Args) -> Result<Exit, Exit> {
    let limits = Limits {
        fuel: a.fuel,
        budget: a.budget,
        opt: a.opt,
        engine: a.engine,
        steps: a.steps,
    };
    let now = match &a.load {
        Some(file) => State::load(file, &stages::read(file)?)
            .map_err(|e| fail(Exit::Diagnostics, format!("{file}: {e}")))?,
        None => State::empty(),
    };
    let mut repl = Repl {
        now,
        history: Vec::new(),
        redo: Vec::new(),
        marks: marks::Marks::new(),
        limits,
        initial_limits: limits,
        json: a.json,
    };
    let script = match a.script.as_deref() {
        Some("-") => Some(
            std::io::read_to_string(std::io::stdin().lock())
                .map_err(|e| fail(Exit::Io, format!("stdin: {e}")))?,
        ),
        Some(path) => Some(stages::read(path)?),
        None => a.commands.clone(),
    };
    match a.json {
        true => stages::say(&json::start(limits, a.load.as_deref(), &repl.now.store))?,
        false if script.is_none() && std::io::stdin().is_terminal() => {
            stages::say("Recant REPL (edition \"2027\"); :help lists the commands\n")?;
        }
        false => {}
    }
    if let Some(script) = &script {
        for text in input::commands(script) {
            if repl.execute(&text)? {
                break;
            }
        }
        return Ok(Exit::Ok);
    }
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal() && !a.json;
    let mut lines = stdin.lock();
    let mut pending = String::new();
    loop {
        if terminal {
            stages::say(if pending.is_empty() {
                "recant> "
            } else {
                "   ...> "
            })?;
            std::io::stdout().flush().map_err(|_| Exit::Io)?;
        }
        let mut line = String::new();
        let read = lines.read_line(&mut line).map_err(|e| fail(Exit::Io, e))?;
        pending.push_str(&line);
        if read != 0 && !input::complete(&pending) {
            continue;
        }
        for text in input::commands(&std::mem::take(&mut pending)) {
            if repl.execute(&text)? {
                return Ok(Exit::Ok);
            }
        }
        if read == 0 {
            return Ok(Exit::Ok);
        }
    }
}

impl Repl {
    fn execute(&mut self, text: &str) -> Result<bool, Exit> {
        let code = input::code(text);
        if code.trim().is_empty() {
            return Ok(false);
        }
        let (kind, result) = self.dispatch(code.trim());
        let out = match (self.json, &result) {
            (true, r) => json::response(text, kind, r, &self.now.store),
            (false, Ok(r)) => r.text.clone(),
            (false, Err(e)) => format!("error: {e}\n"),
        };
        stages::say(&out)?;
        Ok(kind == "quit")
    }

    fn commit(&mut self, next: State) {
        let prev = std::mem::replace(&mut self.now, next);
        self.redo.clear();
        self.record(prev);
    }

    fn record(&mut self, prev: State) {
        self.history.push(prev);
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
    }

    fn dispatch(&mut self, text: &str) -> (&'static str, Result<Reply, String>) {
        let Some(command) = text.strip_prefix(':') else {
            return match session::classify(text) {
                Some(_) => ("define", self.define(text)),
                None => ("eval", self.eval(text)),
            };
        };
        let (verb, rest) = command
            .split_once(char::is_whitespace)
            .map_or((command, ""), |(v, r)| (v, r.trim()));
        let none = |kind, f: &mut dyn FnMut() -> Result<Reply, String>| match rest.is_empty() {
            true => (kind, f()),
            false => (kind, Err(format!(":{verb} takes no argument"))),
        };
        let arg = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        match verb {
            "eval" if !rest.is_empty() => ("eval", self.eval(rest)),
            "eval" => ("eval", Err(":eval needs an expression".into())),
            "set" => ("set", self.set(rest)),
            "store" | "vars" => none("store", &mut || reply(render::store(&self.now.store))),
            "run" => ("run", self.run(arg(rest), Dir::Forward)),
            "back" => ("back", self.back(arg(rest))),
            "mir" => ("mir", inspect::mir(&self.now.defs, self.limits, rest)),
            "cost" => none("cost", &mut || {
                self.module().and_then(|m| render::cost(&m)).and_then(reply)
            }),
            "type" | "t" => ("type", inspect::type_of(&self.now.defs, rest)),
            "asm" => ("asm", inspect::asm(&self.now.defs, self.limits, rest)),
            "trace" | "rtrace" => {
                let dir = match verb {
                    "trace" => Dir::Forward,
                    _ => Dir::Backward,
                };
                let (defs, store) = (&self.now.defs, &self.now.store);
                let kind = if dir == Dir::Forward {
                    "trace"
                } else {
                    "rtrace"
                };
                (
                    kind,
                    trace::run(defs, store, arg(rest).as_deref(), dir, self.limits),
                )
            }
            "engine" => ("engine", inspect::engine(&mut self.limits, rest)),
            "roundtrip" | "rt" => (
                "roundtrip",
                inspect::roundtrip(
                    &self.now.defs,
                    &self.now.store,
                    arg(rest).as_deref(),
                    self.limits,
                ),
            ),
            "load" if !rest.is_empty() => ("load", self.load(rest)),
            "load" => ("load", Err(":load needs a file".into())),
            "save" if !rest.is_empty() => ("save", tools::save(&self.now.defs, rest)),
            "save" => ("save", Err(":save needs a file".into())),
            "state" => ("state", tools::state(&self.now.defs, &self.now.store, rest)),
            "drop" => ("drop", self.drop_item(rest)),
            "show" => ("show", tools::show(&self.now.defs, rest)),
            "fuzz" => ("fuzz", tools::fuzz(&self.now.defs, self.limits, rest)),
            "fmt" => none("fmt", &mut || tools::fmt(&self.now.defs)),
            "lint" => none("lint", &mut || tools::lint(&self.now.defs)),
            "opt" => ("opt", tools::opt(&mut self.limits, rest)),
            "items" | "list" => none("items", &mut || reply(render::items(&self.now.defs))),
            "undo" => none("undo", &mut || self.undo()),
            "redo" => none("redo", &mut || self.redo()),
            "limits" => (
                "limits",
                tools::limits(&mut self.limits, self.initial_limits, rest),
            ),
            "diff" => {
                let prev = self.history.last().map(|s| (&s.defs, &s.store));
                (
                    "diff",
                    format::diff(&self.now.defs, &self.now.store, prev, &self.marks, rest),
                )
            }
            "status" => none("status", &mut || self.status()),
            "p" | "print" => (
                "print",
                format::show(&self.now.defs, &self.now.store, verb, rest),
            ),
            "procs" => none("procs", &mut || {
                inspect::procs(&self.now.defs, self.limits.opt)
            }),
            "check" => none("check", &mut || {
                inspect::check_session(&self.now.defs, self.limits)
            }),
            "mark" => ("mark", marks::mark(&mut self.marks, &self.now, rest)),
            "marks" => none("marks", &mut || marks::list(&self.marks)),
            "unmark" => ("unmark", marks::unmark(&mut self.marks, rest)),
            "restore" => ("restore", self.restore(rest)),
            "clear" => (
                "clear",
                marks::clear(&mut self.marks, &mut self.now.runs, rest),
            ),
            "parks" => none("parks", &mut || audit::parks(&self.now.defs, self.limits)),
            "ios" => none("ios", &mut || audit::ios(&self.now.defs, self.limits)),
            "calls" => ("calls", audit::calls(&self.now.defs, self.limits, rest)),
            "branches" => (
                "branches",
                audit::branches(&self.now.defs, self.limits, rest),
            ),
            "mems" => ("mems", audit::mems(&self.now.defs, self.limits, rest)),
            "swaps" => ("swaps", audit::swaps(&self.now.defs, self.limits, rest)),
            "burns" => ("burns", audit::burns(&self.now.defs, self.limits, rest)),
            "updates" => ("updates", audit::updates(&self.now.defs, self.limits, rest)),
            "horizons" => (
                "horizons",
                audit::horizons(&self.now.defs, self.limits, rest),
            ),
            "ins" => ("ins", audit::ins(&self.now.defs, self.limits, rest)),
            "outs" => ("outs", audit::outs(&self.now.defs, self.limits, rest)),
            _ if format::verb(verb) => (
                "print",
                format::print(&self.now.defs, &self.now.store, verb, rest),
            ),
            _ if format::is_mem(verb) => (
                "mem",
                format::mem(&self.now.defs, &self.now.store, verb, rest),
            ),
            "history" | "runs" => none("history", &mut || format::history(&self.now.runs)),
            "zero-burn" => none("zero-burn", &mut || {
                tools::zero_burn(&self.now.defs, self.limits)
            }),
            "zero" => none("zero", &mut || {
                let mut next = self.now.clone();
                next.store = self.now.store.zeroed();
                self.commit(next);
                reply("zeroed store\n")
            }),
            "reset" => none("reset", &mut || {
                self.commit(State::empty());
                reply("reset\n")
            }),
            "help" | "h" => none("help", &mut || reply(render::HELP)),
            "quit" | "q" => none("quit", &mut || reply("bye\n")),
            _ => (
                "command",
                Err(format!(
                    "unknown command `:{verb}`; :help lists the commands"
                )),
            ),
        }
    }

    fn eval(&self, expr: &str) -> Result<Reply, String> {
        let value = match check::eval(&self.now.defs, expr) {
            Ok(v) => v,
            Err(e) => match self.now.store.read(expr) {
                Some(v) => v.to_string(),
                None => return Err(e),
            },
        };
        Ok(Reply {
            text: format!("{value}\n"),
            value: Some(value),
            fields: String::new(),
        })
    }

    fn define(&mut self, text: &str) -> Result<Reply, String> {
        let defs = self.now.defs.with(text)?;
        let built = check::defs(&defs)?;
        let (_, key) = session::classify(text).unwrap_or((session::Section::Item, None));
        let next = State {
            store: self.now.store.relayout(&built),
            defs,
            runs: self.now.runs.clone(),
        };
        self.commit(next);
        let first = text.lines().next().unwrap_or("").trim();
        reply(format!(
            "defined {}\n",
            key.unwrap_or_else(|| first.to_owned())
        ))
    }

    fn drop_item(&mut self, name: &str) -> Result<Reply, String> {
        if name.is_empty() {
            return Err(":drop needs a definition name".into());
        }
        if name.split_whitespace().count() > 1 {
            return Err(":drop takes one name".into());
        }
        let defs = self
            .now
            .defs
            .without(name)
            .ok_or_else(|| format!("no definition `{name}`"))?;
        let built = check::defs(&defs)?;
        let next = State {
            store: self.now.store.relayout(&built),
            defs,
            runs: self.now.runs.clone(),
        };
        self.commit(next);
        Ok(Reply {
            text: format!("dropped {name}\n"),
            value: None,
            fields: format!(",\"dropped\":{}", recant_syntax::render::string(name)),
        })
    }

    fn set(&mut self, rest: &str) -> Result<Reply, String> {
        let (target, value) = rest
            .rsplit_once(char::is_whitespace)
            .or_else(|| rest.split_once('='))
            .ok_or(":set needs a target and a value: :set x 5")?;
        let target = target.trim().trim_end_matches('=').trim();
        let value = value.trim().trim_start_matches('=').trim();
        let mut next = self.now.clone();
        let text = match tools::set(&self.now.defs, &self.now.store, target, value)? {
            tools::Typed::Set(store, text) => {
                next.store = store;
                text
            }
            tools::Typed::Raw(built, typed) => {
                let raw = exec::parse_value(value).and_then(|value| {
                    let built = match built {
                        Some(built) => *built?,
                        None => check::defs(&self.now.defs)?,
                    };
                    let name = next.store.set(target, value, &built)?;
                    Ok(format!("{name} = {value} (0x{value:08x})\n"))
                });
                raw.map_err(|e| typed.unwrap_or(e))?
            }
        };
        self.commit(next);
        reply(text)
    }

    fn run(&mut self, stmt: Option<String>, dir: Dir) -> Result<Reply, String> {
        let ran = exec::run(
            &self.now.defs,
            &self.now.store,
            stmt.as_deref(),
            dir,
            self.limits,
        )?;
        let text = render::diff(&self.now.store, &ran.store) + &render::output(&ran.output);
        let mut next = self.now.clone();
        next.store = ran.store;
        if dir == Dir::Forward {
            next.runs.push(stmt);
        }
        self.commit(next);
        reply(text)
    }

    fn back(&mut self, stmt: Option<String>) -> Result<Reply, String> {
        if stmt.is_some() {
            return self.run(stmt, Dir::Backward);
        }
        let last = self.now.runs.last().cloned().ok_or("no :run to reverse")?;
        let r = self.run(last, Dir::Backward)?;
        self.now.runs.pop();
        Ok(r)
    }

    fn module(&self) -> Result<recant_mir::ir::Module, String> {
        inspect::session(&self.now.defs, self.limits.opt).map(|(_, m)| m)
    }

    fn load(&mut self, file: &str) -> Result<Reply, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let next = State::load(file, &text).map_err(|e| format!("{file}: {e}"))?;
        let n = next.defs.entries.len();
        self.commit(next);
        reply(format!("loaded {file} ({n} items)\n"))
    }

    fn restore(&mut self, rest: &str) -> Result<Reply, String> {
        let (name, saved) = marks::restore(&self.marks, rest)?;
        let items = saved.defs.entries.len();
        self.commit(saved);
        marks::restored(&name, items)
    }

    fn status(&self) -> Result<Reply, String> {
        let (items, vars) = (self.now.defs.entries.len(), self.now.store.vars.len());
        let (arrays, runs) = (self.now.store.arrays.len(), self.now.runs.len());
        let (undo, redo, marks) = (self.history.len(), self.redo.len(), self.marks.len());
        let Limits {
            fuel,
            budget,
            opt,
            engine,
            steps,
        } = self.limits;
        let (engine, switch) = (engine::name(engine), if opt { "on" } else { "off" });
        Ok(Reply {
            text: format!(
                "items: {items}, vars: {vars}, arrays: {arrays}, runs: {runs}, undo: {undo}, \
                 redo: {redo}, marks: {marks}\nlimits: engine={engine} opt={switch} \
                 fuel={fuel} budget={budget} steps={steps}\n"
            ),
            value: None,
            fields: format!(
                ",\"items\":{items},\"vars\":{vars},\"arrays\":{arrays},\"runs\":{runs},\
                 \"undo\":{undo},\"redo\":{redo},\"marks\":{marks},\"engine\":{},\
                 \"opt\":{opt},\"fuel\":{fuel},\"budget\":{budget},\"steps\":{steps}",
                recant_syntax::render::string(engine)
            ),
        })
    }

    fn undo(&mut self) -> Result<Reply, String> {
        let prev = self.history.pop().ok_or("nothing to undo")?;
        self.redo.push(std::mem::replace(&mut self.now, prev));
        reply("undone\n")
    }

    fn redo(&mut self) -> Result<Reply, String> {
        let next = self.redo.pop().ok_or("nothing to redo")?;
        let prev = std::mem::replace(&mut self.now, next);
        self.record(prev);
        reply("redone\n")
    }
}
