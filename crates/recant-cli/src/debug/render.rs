use super::engine::{Breakpoint, Session, matches};
use crate::run_trace::{Locations, direction};
use recant_mir::interp::TraceSite;

pub(super) struct View<'a> {
    pub file: &'a str,
    pub source: &'a str,
    pub locations: Locations<'a>,
}

impl View<'_> {
    pub fn location(&self, site: Option<TraceSite>) -> String {
        site.and_then(|s| self.locations.at(s))
            .map_or("source unavailable".into(), |p| {
                format!("{}:{p}", self.file)
            })
    }

    pub fn backtrace(&self, s: &Session) -> String {
        let mut out = String::from("backtrace:\n");
        for f in s.frames() {
            out += &format!(
                "  {} {} depth={} {}\n",
                f.proc,
                direction(f.dir),
                f.depth,
                self.location(Some(f.site))
            );
        }
        out
    }

    pub fn status(&self, s: &Session) -> String {
        let frame = s.frames().last();
        let mut out = format!(
            "step {} / {} {} truncated={} executed={}\n",
            s.cursor,
            s.report.events.len(),
            s.phase(),
            s.report.truncated,
            s.report.steps
        );
        if let Some(f) = frame {
            out += &format!("{} {} depth={} ", f.proc, direction(f.dir), f.depth);
        }
        out += &format!("{}\n", self.location(s.site()));
        if let Some(e) = s.cursor.checked_sub(1).map(|i| &s.report.events[i]) {
            out += &format!("last: {} {} {}\n", e.proc, direction(e.dir), e.op);
            for d in &e.deltas {
                out += &format!("  {}: {} -> {}\n", d.target, d.before, d.after);
            }
        }
        if let Some(hit) = &s.hit {
            out += &format!("hit {hit}\n");
        }
        if s.stopped() {
            if let Err(stop) = &s.report.result {
                out += &format!("stop {stop}\n");
            }
            out += &self.backtrace(s);
        }
        out
    }

    pub fn list(&self, s: &Session, radius: usize) -> Result<String, String> {
        let p = s
            .site()
            .and_then(|site| self.locations.at(site))
            .ok_or("source map is unavailable")?;
        let current = p.line as usize;
        let mut out = String::new();
        for (i, line) in self.source.lines().enumerate() {
            let n = i + 1;
            if n >= current.saturating_sub(radius) && n <= current.saturating_add(radius) {
                out += &format!("{} {n:4} {line}\n", if n == current { "->" } else { "  " });
            }
        }
        Ok(out)
    }
}

pub(super) fn variables(s: &Session, target: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    for (name, cell) in s.names.iter().zip(&s.state.vars) {
        if target.is_none_or(|t| matches(t, name)) {
            let park = match cell.park {
                None => "",
                Some(false) => " park=peak",
                Some(true) => " park=NullZero",
            };
            out += &format!("{name} = {} (0x{:08x}){park}\n", cell.w, cell.w);
        }
    }
    if out.is_empty() && target.is_some() {
        return Err("unknown variable or struct prefix".into());
    }
    Ok(out)
}

pub(super) fn memory(s: &Session, addr: usize, len: Option<usize>) -> Result<String, String> {
    let total = s.state.mem.len();
    if addr > total || (addr == total && total > 0) {
        return Err("memory address out of range".into());
    }
    let len = len.unwrap_or((total - addr).min(16));
    let end = addr
        .checked_add(len)
        .filter(|end| *end <= total)
        .ok_or("memory range out of bounds")?;
    let mut out = String::new();
    for (i, word) in s.state.mem.iter().enumerate().take(end).skip(addr) {
        out += &format!("m[{i}] = {word} (0x{word:08x})\n");
    }
    if out.is_empty() {
        out += "no memory words\n";
    }
    Ok(out)
}

pub(super) fn breaks(s: &Session) -> String {
    let mut out = String::from("breakpoints:\n");
    for (id, b) in &s.breaks {
        out += &match b {
            Breakpoint::Line(n) => format!("  {id}: line {n}\n"),
            Breakpoint::Proc(p) => format!("  {id}: procedure {p}\n"),
        };
    }
    out
}

pub(super) const HELP: &str = "step/s [N], back/b [N], next/n [N], rnext/rn [N]
finish, rfinish, continue/c, rcontinue/rc, goto STEP, restart
break LINE|PROC, breaks, delete ID, watch VAR|STRUCT|m[ADDR], watches, unwatch TARGET
print/p [VAR], mem [ADDR [LEN]], bt/backtrace, list/l [RADIUS], where, status/info
help/?, quit/q
Empty input repeats the last step, back, next, rnext, continue, or rcontinue.
Line breaks match the executed step in either direction, after its deltas.
Procedure breaks: forward enters PROC; reverse crosses either boundary of PROC.
goto and restart ignore breakpoints and watches. Rewind restores recorded state;
it does not repeat input or output. Source locations are unavailable with --opt.
";
