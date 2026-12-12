use super::cmd_types::Format;
use super::display;
use super::engine::{Session, matches};
use super::path::{self, Host};
use super::watch;
use crate::run_trace::{Locations, direction};
use recant_mir::interp::TraceSite;

pub(super) struct View<'a> {
    pub file: &'a str,
    pub source: &'a str,
    pub locations: Locations<'a>,
    pub host: &'a Host,
    pub named: bool,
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
        if self.named {
            out += &path::show(s, self.host, None).unwrap_or_else(|e| format!("named: {e}\n"));
        }
        out += &display::active(s, self.host);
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
    memory_as(s, None, addr, len)
}

pub(super) fn memory_as(
    s: &Session,
    format: Option<Format>,
    addr: usize,
    len: Option<usize>,
) -> Result<String, String> {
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
        out += &match format {
            None => format!("m[{i}] = {word} (0x{word:08x})\n"),
            Some(f) => path::formatted(f, &format!("m[{i}]"), u64::from(*word), 32, ""),
        };
    }
    if out.is_empty() {
        out += "no memory words\n";
    }
    Ok(out)
}

fn disabled(enabled: bool) -> &'static str {
    match enabled {
        true => "",
        false => " [disabled]",
    }
}

pub(super) fn breaks(s: &Session) -> String {
    let mut out = String::from("breakpoints:\n");
    for (id, b) in &s.breaks {
        out += &format!("  {id}: {}{}\n", b.describe(), disabled(b.enabled));
    }
    out
}

pub(super) fn watches(s: &Session) -> String {
    let mut out = String::from("watches:\n");
    for (name, w) in &s.watches {
        out += &format!(
            "  {}{}\n",
            watch::describe(name, w.cond.as_ref()),
            disabled(w.enabled)
        );
    }
    out
}

pub(super) const HELP: &str = "step/s [N], back/b [N], next/n [N], rnext/rn [N]
finish, rfinish, continue/c, rcontinue/rc, goto STEP|@NAME|prev, restart
burn, rburn, park, rpark: run to the next or previous burn, or park/wake
until LHS OP RHS, runtil LHS OP RHS: run forward or backward until it holds
burns, parks, history/hist [TARGET], stats
diff STEP_A|@NAME|prev [STEP_B|@NAME|prev]
mark NAME, marks, unmark NAME: name the cursor step, list names, or remove one
break LINE|PROC [if LHS OP RHS], breaks, delete ID
watch PATH|VAR|STRUCT|m[ADDR] [if LHS OP RHS], watches, unwatch TARGET
print/p [VAR|PATH], state [PATH], mem [ADDR [LEN]], bt/backtrace, list/l [RADIUS]
where, status/info
help/?, quit/q
Empty input repeats the last step, back, next, rnext, continue, rcontinue,
burn, rburn, park, rpark, until, or runtil. diff compares recorded states
(STEP_B defaults to the cursor) and does not move the cursor.
until and runtil move at least one step and test the condition after each one;
a breakpoint or watch stops them first. A conditional watch stops only when its
target changes and the condition holds; watching a target again replaces it.
Line breaks match the executed step in either direction, after its deltas.
Procedure breaks: forward enters PROC; reverse crosses either boundary of PROC.
Conditions compare one scalar path, lowered word, or m[ADDR] with ==, !=, <, <=,
>, >= against a literal (decimal, 0x hex, true, false) or another scalar.
The literal can be on either side (3 < x), but not on both. A bool path alone
is a condition (flag). Combine conditions with !, &&, ||, and ( ), in that
precedence: !(x == 1 && !flag) || mode == Mode::B.
A unit enum path compares with == or != against Enum::Variant or another value
of the same enum; ENUM_PATH.tag also accepts Enum::Variant.
In reverse, conditions see the rewound state (before the reversed step ran).
PATH is a declared global, field, tuple position, or element: p.x, t.1, pts[0].y,
grid[1]. state decodes globals with their declared types; watch PATH tracks
every word under PATH, including memory words and both halves of 64-bit values.
eval COND: print whether COND holds at the cursor; it does not move the cursor.
Comparisons bind tighter than !: !x == 0 is !(x == 0).
disable break|b ID | watch|w TARGET, enable break|b ID | watch|w TARGET: a
disabled breakpoint or watch stays listed as [disabled] and does not stop
navigation; watching a target again enables it.
print/x|u|d TARGET (p/x|u|d TARGET): show one integer path, lowered word, or
m[ADDR] as hex, unsigned, or signed at its declared width (8 hex digits up to
32 bits, 16 for u64 and i64).
goto and restart ignore breakpoints and watches. Rewind restores recorded state;
it does not repeat input or output. Source locations are unavailable with --opt.
print/b TARGET (p/b TARGET): binary with a 0b prefix at the declared width (8, 16,
32, or 64 digits). Formatted prints mark a parked variable (park=peak or
park=NullZero), as print does.
display TARGET, display/x|u|d|b TARGET: show TARGET after each navigation command
and in status, under displays:. Without a format, TARGET resolves as print does,
and m[ADDR] shows one memory word. displays, undisplay ID: list or remove them.
disable display|d ID, enable display|d ID: a disabled display stays listed as
[disabled] and is not shown. Display IDs count from 1 and are not used again.
Sub-keywords ignore case: IF in break and watch; BREAK, B, WATCH, W, DISPLAY, and
D in disable and enable.
A mark NAME starts with a letter or _, then uses letters, digits, _, or -.
@NAME is the step marked NAME; restart keeps marks. prev is the cursor before
the last navigation command (PREV also works); goto prev goes back and forth.
A navigation command that does not move the cursor keeps prev.
init is step 0 and now is the cursor step (INIT and NOW also work) in goto and
diff; a mark named init or now is @init or @now.
state/x|u|d|b TARGET: show one integer target as print/x|u|d|b does (STATE/X also
works). mem/x|u|d|b [ADDR [LEN]]: show each memory word of the mem window in one
format at 32 bits (MEM/X also works).
procs/procedures: list the procedure names that break PROC accepts, main first.
state/FMT, mem/FMT, and procs do not move the cursor and do not repeat on empty
input.
io, rio: run to the next or previous input or output step (hit in or hit out).
They repeat on empty input, and a breakpoint or watch stops them first.
ios: list every input and output step of the trace.
flags [TARGET]: show the park flag (live, peak, or NullZero) of each variable, or
of the variables under TARGET (a variable, struct prefix, or PATH).
ios and flags are read-only: they do not move the cursor, change prev, or repeat
on empty input.
clear breaks|b | watches|w | displays|d | marks|m | all: remove every breakpoint,
watch, display, or mark, or all four (the target ignores case). Breakpoint and
display IDs are not used again, and clear marks keeps prev.
calls [PROC]: list every call and uncall step of the trace with the procedure it
enters, or only the steps that enter PROC (a name that procs lists).
clear and calls do not move the cursor, change prev, or repeat on empty input.
branch, rbranch: run to the next or previous branch step (hit branch).
call, rcall: run to the next or previous call or uncall step (hit call or hit
uncall). They repeat on empty input, and a breakpoint or watch stops them first.
branches [PROC]: list every branch step of the trace, or only those in PROC.
branches does not move the cursor, change prev, or repeat on empty input.
disable breaks|watches|displays|all, enable breaks|watches|displays|all:
disable or enable every breakpoint, watch, or display, or all three (case-
insensitive), keeping IDs and conditions without moving the cursor, changing
prev, or repeating on empty input.
memory, rmemory: run to the next or previous memory step (hit memory).
swap, rswap: run to the next or previous swap step (hit swap). Both pairs repeat
on empty input, and a breakpoint or watch stops them first.
mems, swaps: list every memory or swap step of the trace without moving the
cursor, changing prev, or repeating on empty input.
update, rupdate: run to the next or previous update step (hit update). They
repeat on empty input, and a breakpoint or watch stops them first.
updates [PROC]: list every update step of the trace, or only those in PROC,
without moving the cursor, changing prev, or repeating on empty input.
horizon, rhorizon: run to the next or previous irreversible horizon step
(burn, unburn, input, or output; hit horizon). They repeat on empty input, and
a breakpoint or watch stops them first.
horizons [PROC]: list every horizon step of the trace, or only those in PROC,
without moving the cursor, changing prev, or repeating on empty input.
in, rin: run to the next or previous input step (hit in).
out, rout: run to the next or previous output step (hit out). Both pairs repeat
on empty input, and a breakpoint or watch stops them first.
ins [PROC], outs [PROC]: list input or output steps, or only those in PROC,
without moving the cursor, changing prev, or repeating on empty input.
return, rreturn: run to the next or previous procedure return step (hit return).
They repeat on empty input, and a breakpoint or watch stops them first.
returns [PROC]: list every return step of the trace, or only those in PROC,
without moving the cursor, changing prev, or repeating on empty input.
";
