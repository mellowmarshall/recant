use super::exec::Store;
use super::session::{Defs, Section};
use recant_mir::ir::Module;

pub(super) const HELP: &str = "\
Recant REPL (edition \"2027\")
  EXPR | :eval EXPR    evaluate a constant expression against the session
  DEFINITION           add or replace import, const, type, struct, enum, fn, impl or `x: T`
  :set TARGET VALUE    set a typed path (x, w, flag, p.x, t.0, a[i], grid[i][j], pts[i].x),
                       p__x or m[addr]; VALUE is decimal, 0x hex, -N, true or false
  :store | :vars       print the live store
  :state [PATH]        print the store decoded by the declared types, or one typed
                       path (x, s.inner.y, t.0, grid[1][2], pts[1].x, cfgs[0].mode)
  :p/FMT TARGET        print one integer target at its declared width as hex (/x),
  | :print/FMT TARGET  unsigned (/u), signed (/d) or binary (/b); TARGET is a typed
  | :state/FMT TARGET  path, p__x or m[addr]; the store is not changed
  :p TARGET            print one target: a typed path as :state PATH decodes it, or
  | :print TARGET      p__x or m[addr] as decimal and hex; the store is not changed
  :mem[/FMT] [ADDR [LEN]]
                       print LEN data memory words from ADDR (decimal or 0x hex), by
                       default at most 16 from address 0, as decimal and hex or as
                       /x, /u, /d or /b; nothing is changed
  :diff [FROM [TO]]    print the store words that differ from FROM to TO, each prev (the
                       state :undo returns to), zero (the all-zero store of the other
                       one), now or @NAME (the state a mark holds); FROM is prev and
                       TO is now by default; nothing is changed
  :type EXPR | :t EXPR print a constant expression's type and value, or a store variable's type
  :run [STMT]          run STMT forward, or fn main with no STMT, on the active engine
  :back [STMT]         run STMT backward, or undo the last :run with no STMT
  :roundtrip [STMT]    run STMT (or fn main) forward then backward and check the start store
  | :rt [STMT]         comes back; the live store is not changed
  :engine [mir|emu]    print or set the engine of :run, :back and :roundtrip
  :trace [STMT]        trace STMT (or fn main) forward on R-MIR, step by step, whatever
                       the engine; at most 1000 steps are shown; the store is not changed
  :rtrace [STMT]       trace STMT (or fn main) backward on R-MIR, as :trace does
  :asm [stats]         print the session's PISA-T assembly, or with stats its counts
                       (optimized with :opt on)
  :mir [invert|stats|callgraph]
                       print the session's R-MIR, its inverse, its per-procedure
                       instruction counts or its call graph (optimized with :opt on)
  :cost                print the session's static event, erasure and energy bounds
  :fuzz [N [SEED]]     fuzz the session's fn main contracts and round trip on the
                       active engine and :opt (N inputs, 64 by default); the store
                       is not changed
  :load FILE.rc        replace the session with an edition \"2027\" file
  :save FILE.rc        write the session as a formatted edition \"2027\" file
  :fmt                 print the session's formatted source
  :opt [on|off]        print or set R-MIR optimization for :mir, :asm, :run, :back and :trace
  :lint                run recant lint on the session
  :limits [fuel|budget|steps N]
                       print fuel, budget, steps, engine and opt, or set one limit
                       (N is decimal or 0x hex; fuel and steps are at least 1,
                       budget can be 0) for :run, :back, :roundtrip, :trace and
                       :rtrace (steps also applies to :fuzz)
  :limits reset        restore fuel, budget, steps, engine and opt to the values
                       the session started with
  :zero-burn           check that the session (optimized with :opt on) has no burn
                       or unburn, uncalled procedures included; the store is not changed
  :check               check the session and print its counts of procedures, store
                       variables and data memory words and whether it is zero-burn
                       (optimized with :opt on); nothing is changed
  :procs               list the procedures the session compiles to, as :mir names them,
                       fn main first when the session defines it; nothing is changed
  :parks               list the park, parkz, wake and wakez sites of the session by
                       procedure, in the order of :procs, each with its variable
                       (optimized with :opt on); nothing is changed
  :ios                 list the in_exch, in_end and out_commit sites of the session and
                       their inverses, as :parks lists its sites; nothing is changed
  :calls [PROC]        list the call and uncall sites of the session by calling
                       procedure, in the order of :procs, or only those that call
                       PROC (optimized with :opt on); nothing is changed
  :branches [PROC]     list the if and loop branches of the session, or only those
                       of PROC, each with the labels it goes to when its condition
                       is true and false, as :mir names them; nothing is changed
  :mems [PROC]         list the memory exch and xor sites of the session by procedure,
                       in the order of :procs, or only those of PROC, each with its
                       variable (optimized with :opt on); nothing is changed
  :swaps [PROC]        list the swap sites of the session by procedure, in the order
                       of :procs, or only those of PROC, each with both swapped
                       variables (optimized with :opt on); nothing is changed
  :burns [PROC]        list the lowered R-MIR burn and unburn sites of the session by
                       procedure, in the order of :procs, or only those of PROC, each
                       with its variable (optimized with :opt on; uncalled parameterized
                       procedures have no lowered body, unlike :check and :zero-burn);
                       nothing is changed
  :updates [PROC]      list the update sites (add, sub, xor, rotl, rotr) of the session
                       by procedure, in the order of :procs, or only those of PROC, each
                       with its variable (optimized with :opt on); nothing is changed
  :horizons [PROC]     list the lowered irreversible R-MIR horizon sites (burn, unburn,
                       in_exch, in_end, out_commit, and their inverses) of the session by
                       procedure, in the order of :procs, or only those of PROC, each
                       with its variable (optimized with :opt on); nothing is changed
  :ins [PROC]          list the lowered R-MIR input sites (in_exch, in_end and their inverses) of
                       the session by procedure, in the order of :procs, or only those
                       of PROC, each with its variable (optimized with :opt on);
                       nothing is changed
  :outs [PROC]         list the lowered R-MIR output sites (out_commit and
                       un_out_commit) of the session by procedure, in the order of
                       :procs, or only those of PROC, each with its variable (optimized
                       with :opt on); nothing is changed
  :items | :list       list the session's imports and definitions
  :drop NAME           remove one definition; the store keeps the other values
  :show NAME           print one definition's source as the session holds it
  :undo                undo the last definition, :drop, :set, :run, :back, :load, :zero
                       or :reset, or the last :restore
  :redo                redo the last :undo; a new change to the session or the store
                       clears what :redo holds
  :mark NAME           save the session, the store and the :run history as NAME,
                       replacing a mark of that name; :undo and :redo are not changed
  :marks               list the marks by name
  :unmark NAME         forget one mark
  :restore @NAME       return to the state a mark holds; the mark stays, and :undo
                       returns to the state before the :restore
  :clear marks|m | history|h | all
                       forget every mark, the :run history (:back with no STMT then
                       has no :run to reverse) or both; the definitions, the store,
                       :undo and :redo are not changed
  :status              print the counts of definitions, store variables and arrays,
                       :run history, :undo and :redo states and marks, and the
                       limits; nothing is changed
  :history | :runs     list the :run history, oldest first, as :back with no STMT
                       unwinds it from the end; nothing is changed
  :zero                set every store word to 0 and keep the session's definitions
  :reset               clear the session and the store
  :help | :h           print this help
  :quit | :q           leave
";

pub(super) fn label(name: &str) -> String {
    name.replace("__", ".")
}

fn hex(v: u32) -> String {
    format!("{v} (0x{v:08x})")
}

fn words(ws: &[u32]) -> String {
    let shown: Vec<String> = ws.iter().take(16).map(u32::to_string).collect();
    let more = match ws.len() > 16 {
        true => format!(", ... ({})", ws.len()),
        false => String::new(),
    };
    format!("[{}{more}]", shown.join(", "))
}

pub(super) fn store(s: &Store) -> String {
    if s.vars.is_empty() && s.arrays.is_empty() {
        return "the store is empty\n".into();
    }
    let mut out = String::new();
    for (n, v) in &s.vars {
        out += &format!("{} = {}\n", label(n), hex(*v));
    }
    for (n, ws) in &s.arrays {
        out += &format!("{n} = {}\n", words(ws));
        for (i, v) in ws.iter().enumerate().filter(|(_, v)| **v != 0) {
            out += &format!("  {n}[{i}] = {}\n", hex(*v));
        }
    }
    out
}

pub(super) fn diff(before: &Store, after: &Store) -> String {
    let mut out = String::new();
    for ((n, a), (_, b)) in before.vars.iter().zip(&after.vars) {
        if a != b {
            out += &format!("{}: {a} -> {}\n", label(n), hex(*b));
        }
    }
    for ((n, a), (_, b)) in before.arrays.iter().zip(&after.arrays) {
        for (i, (x, y)) in a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y) {
            out += &format!("{n}[{i}]: {x} -> {}\n", hex(*y));
        }
    }
    match out.is_empty() {
        true => "no change\n".into(),
        false => out,
    }
}

pub(super) fn output(ws: &[u32]) -> String {
    match ws.is_empty() {
        true => String::new(),
        false => format!("out {}\n", words(ws)),
    }
}

pub(super) fn items(d: &Defs) -> String {
    if d.entries.is_empty() {
        return "the session is empty\n".into();
    }
    let mut out = String::new();
    for (section, title) in [
        (Section::Import, "imports"),
        (Section::Decl, "declarations"),
        (Section::Item, "items"),
    ] {
        let mut entries = d.entries.iter().filter(|e| e.section == section).peekable();
        if entries.peek().is_none() {
            continue;
        }
        out += &format!("{title}:\n");
        for e in entries {
            let head = super::input::head(&e.text);
            let first = head.lines().map(str::trim).find(|l| !l.is_empty());
            out += &format!("  {}\n", first.unwrap_or(""));
        }
    }
    out
}

pub(super) fn cost(m: &Module) -> Result<String, String> {
    let costs = recant_mir::cost::infer(m);
    let (params, _) = crate::profile_energy::params(&crate::args::EnergyOpts {
        params: None,
        cmos_ops: None,
        cmos_rv32: None,
    })
    .map_err(|_| "the default energy parameters do not load".to_string())?;
    let mut out = String::from("worst case per procedure (event counts)\n");
    let procs = std::iter::once((None, &m.main))
        .chain(m.procs.iter().enumerate().map(|(i, p)| (Some(i), p)));
    for (id, p) in procs {
        match costs.of(id) {
            Ok(e) => {
                let counts: Vec<String> = recant_mir::cost::CLASSES
                    .iter()
                    .zip(e.0)
                    .map(|(c, n)| format!("{c} {n}"))
                    .collect();
                let aj = crate::cost::priced(&params, e)
                    .map(|(r, _)| format!("  aJ {:.3e}..{:.3e}", r.lo, r.hi))
                    .unwrap_or_default();
                out += &format!("  {}  {}{aj}\n", p.name, counts.join(", "));
            }
            Err(u) => out += &format!("  {}  unbounded: {}\n", p.name, u.reason(m)),
        }
    }
    Ok(out)
}
