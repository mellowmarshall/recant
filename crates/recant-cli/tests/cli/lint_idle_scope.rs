//! `idle-park` (LINT-003) on the real `recant` binary (#2213): a slot whose
//! name is closed at the idle span (a `local` after its `delocal`, a `for`
//! index after its loop, a `with` binding after its block, the slots of a
//! called procedure) is not reported; a declared word, an open `local` and
//! a procedure's argument keep the exact finding. The field words of a
//! local record (`$`-named in R-MIR) are never reported; a closed record
//! stays as a regression guard.

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_energy::{WORD_BITS, calibrate::PICKS};
use recant_engine::prices::{Prices, Tables};

const HEAD: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nx: u32\ny: u32\n";

fn steps() -> String {
    "  y += 1\n".repeat(50)
}

fn program(body: &str) -> String {
    format!("{HEAD}{body}")
}

/// The exact LINT-003 message for `word` idle for `steps` steps under the
/// default parameter set.
fn message(word: &str, steps: usize) -> String {
    let params = recant_energy::default_set();
    let name = &params.calibration.name;
    let &(hz, _, _) = PICKS.iter().find(|(_, pick, _)| pick == name).unwrap();
    let p = Prices::at(&Tables::committed().unwrap(), hz, name).unwrap();
    let eta = params.eta.1.hi;
    let hold = p.at_eta(p.hold, eta);
    let per_cycle = hold.0.min(hold.1) - p.restart.stopped;
    let pair = p.restart.restart + p.restart.switches;
    let threshold = pair / per_cycle;
    let saving = WORD_BITS as f64 * (steps as f64 * per_cycle - pair) / 1e-18;
    format!(
        "{word} holds zero and is idle for {steps} R-MIR steps (break-even {threshold:.6} cycles, estimated saving {saving:.3} aJ per word, {} {name}, eta {eta})",
        recant_cli::profile_energy::word(&params)
    )
}

/// The LINT-003 messages of a `lint --json` run, in output order.
fn idle_messages(src: &str) -> (Exit, Vec<String>) {
    let file = Temp::with("idle-scope.rc", src);
    let r = recant(&["lint", file.path().to_str().unwrap(), "--json"]);
    let found = r
        .out
        .split("{\"file\":")
        .filter(|lint| lint.contains("\"code\":\"LINT-003\""))
        .map(|lint| {
            let at = lint.find("\"message\":\"").unwrap() + "\"message\":\"".len();
            lint[at..].split('"').next().unwrap().to_owned()
        })
        .collect();
    (r.code, found)
}

#[test]
fn closed_slots_are_not_idle_park_findings() {
    let s = steps();
    let local = format!(
        "fn main() {{\n  local w: u32 = 0 {{\n    w += 1\n    x += w\n    w -= 1\n  }} delocal w = 0\n{s}}}\n"
    );
    let for_loop = format!("fn main() {{\n  for i in 0..4 {{\n    x += 1\n  }}\n{s}}}\n");
    let with = format!(
        "fn main() {{\n  with {{\n    let t: u32 = x\n  }} do {{\n    y += t\n  }}\n{s}}}\n"
    );
    let callee = format!(
        "fn helper() {{\n  local k: u32 = 0 {{\n    k += 1\n    x += k\n    k -= 1\n  }} delocal k = 0\n  for j in 0..3 {{\n    x += 1\n  }}\n}}\nfn main() {{\n{s}  call helper()\n{s}}}\n"
    );
    let sequential = format!(
        "fn main() {{\n  local w: u32 = 0 {{\n    w += 1\n    x += w\n    w -= 1\n  }} delocal w = 0\n  local w: u32 = 0 {{\n    w += 2\n    x += w\n    w -= 2\n  }} delocal w = 0\n  local p: Point = Point {{ x: 0, y: 0 }} {{\n    p.x += 1\n    x += p.x\n    p.x -= 1\n  }} delocal p = Point {{ x: 0, y: 0 }}\n{s}}}\n"
    );
    for (tag, body) in [
        ("local", local),
        ("for", for_loop),
        ("with", with),
        ("callee", callee),
        ("sequential", sequential),
    ] {
        let (code, found) = idle_messages(&program(&body));
        assert_eq!((tag, code, found), (tag, Exit::Ok, Vec::new()));
    }
}

#[test]
fn open_words_keep_their_idle_park_findings() {
    let s = steps();
    let global = format!("fn main() {{\n  burn x\n{s}  x += 1\n}}\n");
    let open = format!(
        "fn main() {{\n  local w: u32 = 0 {{\n{s}    w += 1\n    x += w\n    w -= 1\n  }} delocal w = 0\n}}\n"
    );
    let callee = format!("fn f(a: &mut u32) {{\n  burn a\n{s}  a += 1\n}}\n");
    let local_arg = format!(
        "{callee}fn main() {{\n  local w: u32 = 0 {{\n    call f(&mut w)\n    x += w\n  }} delocal w = 1\n}}\n"
    );
    let global_arg = format!("{callee}fn main() {{\n  call f(&mut x)\n}}\n");
    for (tag, body, word) in [
        ("declared", global, "x"),
        ("open local", open, "w"),
        ("local argument", local_arg, "w"),
        ("declared argument", global_arg, "x"),
    ] {
        let (code, found) = idle_messages(&program(&body));
        assert_eq!(
            (tag, code, found),
            (tag, Exit::Diagnostics, vec![message(word, 50)])
        );
    }
}
