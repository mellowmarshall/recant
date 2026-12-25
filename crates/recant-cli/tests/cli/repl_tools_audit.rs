#![doc = "`recant repl` tool and static audit tests: `:zero-burn`, `:check`, `:procs`, `:lint`, `:fmt`, `:opt`, `:type`, `:mir`, `:asm`, `:trace`/`:rtrace`, `:fuzz`, all 11 static audits, JSON schemas, double-underscore name preservation, and manifest dependencies."]

use crate::lint_uncompute::TempDir;
use crate::repl_core::{has_all, repl, repl_skipped};
use crate::script_flag::{Json, ndjson, parse_json};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

const PAIR: &str = "x: u32; y: u32; fn main() { x += 3; y += x; }";
const BURN: &str = "a: u32; b: u32; arr: [u32; 2]; fn main() { b += a; burn a; arr[1] += b; }";
const CALLS: &str =
    "x: u32; fn inc() { x += 1; }; fn main() { call inc(); uncall inc(); call inc(); }";
const PARK_IO: &str = "struct Point { x: u32, y: u32 }; p: Point; x: u32; z: u32; \
    fn helper() { park p.x; wake p.x; in_exch p.x; out_commit p.x }; \
    fn main() { park x; parkz z; wakez z; wake x; in_exch x; out_commit x; call helper() }; ";
const CALL_BRANCH: &str = "x: u32; y: u32; fn leaf() { x += 1 }; \
    fn helper() { call leaf(); uncall leaf() }; \
    fn pick() { if x == 0 { y += 1 } else { y += 2 } fi x == 0 }; \
    fn count() { for k in 0..3 { y += 1 } }; \
    fn main() { call helper(); uncall leaf(); call pick(); call count(); \
    if y == 9 { x += 1 } fi x == 1 }; ";
const MEM_SWAP: &str = "struct Pt { x: u32, y: u32 }; p: Pt; arr: [u32; 4]; x: u32; y: u32; \
    idx: u32; fn helper() { p.x <=> arr[idx]; p.x <=> p.y }; fn quiet() { x += 1 }; \
    fn main() { x <=> arr[idx]; x ^= arr[idx]; x <=> y; call helper(); call quiet() }; ";
const BURN_UPD: &str = "struct Pt { x: u32, y: u32 }; p: Pt; x: u32; y: u32; \
    fn helper() { p.x -= 2; p.y rotl= 3; burn p.x }; fn quiet() { x <=> y }; \
    fn main() { x += 1; y ^= 5; x rotr= 4; burn y; call helper(); call quiet() }; ";
const HORIZON_IO: &str = "struct Pt { x: u32, y: u32 }; p: Pt; x: u32; y: u32; \
    fn helper() { in_exch p.x; burn p.x; out_commit p.y }; fn quiet() { x <=> y; burn x }; \
    fn main() { in_exch x; out_commit y; call helper(); call quiet() }; ";

fn defined(out: &str) -> String {
    out.lines()
        .filter(|l| !l.starts_with("defined ") && !l.starts_with("opt is "))
        .map(|l| format!("{l}\n"))
        .collect()
}

fn by_kind<'a>(rows: &'a [Json], kind: &str) -> Vec<&'a Json> {
    rows[1..]
        .iter()
        .filter(|j| j.at("kind").as_str() == kind)
        .collect()
}

fn site_vars(j: &Json) -> Vec<&str> {
    j.at("sites")
        .as_arr()
        .iter()
        .map(|s| s.at("var").as_str())
        .collect()
}

#[test]
fn repl_zero_burn_detects_main_called_and_uncalled_procs() {
    let out = repl(
        &[],
        ":zero-burn; a: u32; b: u32; fn main() { b += a }; :set a 3; :zero-burn; \
         fn h() { burn a }; :zero-burn; fn p(x: &mut u32) { burn x; burn x }; :zero-burn; \
         fn main() { b += a; burn a; call h() }; :zero-burn; :opt on; :zero-burn; :opt off; \
         :check; :drop p; :zero-burn; :zero-burn extra; :undo; :undo; :undo; :undo; :zero-burn",
    );
    has_all(
        &out,
        &[
            "zero-burn ok\n",
            "zero-burn failed: 1 burn/unburn in `h`\n",
            "zero-burn failed: 3 burns/unburns in `h`, `p`\n",
            "opt is on\nzero-burn failed: 4 burns/unburns in `main`, `h`, `p`\nopt is off\n",
            "zero-burn no (4 burns)\n",
            "zero-burn failed: 2 burns/unburns in `main`, `h`\n",
            "error: :zero-burn takes no argument\n",
        ],
    );
    assert!(out.ends_with("undone\nzero-burn ok\n"), "{out}");

    let rows = ndjson(&repl(
        &["--json"],
        "a: u32; :zero-burn; fn main() { burn a }; :zero-burn; fn p(x: &mut u32) { burn x }; \
         :opt on; :zero-burn; :zero-burn now",
    ));
    let z = by_kind(&rows, "zero-burn");
    assert!(z[0].at("passed").as_bool() && z[0].at("burns").as_i128() == 0);
    assert!(!z[1].at("passed").as_bool() && z[1].at("procs").strs() == ["main"]);
    assert!(!z[2].at("passed").as_bool() && z[2].at("procs").strs() == ["main", "p"]);
    assert!(!z[3].at("ok").as_bool());
}

#[test]
fn repl_check_procs_lint_fmt_opt_and_type_live_toggle() {
    let opt_out = repl(
        &[],
        "x: u32; fn main() { x += 3; x += 4 }; :opt; :mir; :cost; :opt on; :mir; :run; :back; \
         :opt off; :mir; :opt bad",
    );
    let parts: Vec<&str> = opt_out.split("opt is ").collect();
    assert!(parts[1].contains("+= 3") && parts[1].contains("main  data 2, erased_bits 0"));
    assert!(parts[2].contains("+= 7") && !parts[2].contains("+= 3"));
    assert!(parts[2].contains("x: 0 -> 7 (0x00000007)\nx: 7 -> 0 (0x00000000)\n"));
    assert!(parts[3].contains("+= 4") && opt_out.ends_with("not `bad`\n"));

    let lint = repl(
        &[],
        "x: u32; const fn f(n: u32) -> u32 { let mut a = n; a }; const K: u32 = f(2); \
         fn main() { x += K; x rotl= 32 as u32 }; :lint; \
         const fn f(n: u32) -> u32 { let a = n; a }; fn main() { x += K }; :lint; :fmt",
    );
    assert!(lint.contains("LINT-009 unused-const-mut: ") && lint.contains("LINT-010 "));
    assert!(lint.contains("no lints\nedition \"2027\"\n"));

    let tp = repl(
        &[],
        "struct Point { x: u32, y: u32 }; x: u16; p: Point; secret k: u32; \
         :type (1 as u16).to_le_bytes(); :t -3 as i64; :t x; :t p; :t k; :t nope; :type",
    );
    assert!(tp.contains("[u8; 2] = [1, 0]\ni64 = -3\nx: u16\np: Point\nk: secret u32\n"));
    assert!(tp.contains("R-WF-017") && tp.contains("error: :type needs an expression or "));

    let rows = ndjson(&repl(
        &["--json"],
        ":procs; :check; struct Point { x: u32, y: u32 }; \
         impl Point { fn shift(&mut self) { self.x += 1 } }; p: Point; a: [u32; 3]; x: u32; \
         fn helper() { x += 1 }; :procs; :check; fn main() { call helper(); call p.shift() }; \
         :procs; :opt on; :check",
    ));
    let (ps, cs) = (by_kind(&rows, "procs"), by_kind(&rows, "check"));
    assert_eq!(ps[0].at("count").as_i128(), 0);
    assert_eq!(ps[1].at("procedures").strs(), ["helper"]);
    let p2 = ps[2].at("procedures").strs();
    assert_eq!(p2, ["main", "helper", "Point::shift__p"]);
    assert_eq!(cs[1].at("memory_words").as_i128(), 3);
    assert!(cs[2].at("opt").as_bool() && cs[2].at("zero_burn").as_bool());
}

#[test]
fn repl_mir_modes_and_asm_stats_parity() {
    let parse_mir = |cmd: &str| recant_mir::parse::parse(&defined(&repl(&[], cmd))).unwrap();
    let fwd = parse_mir(&format!("{PAIR}; :mir"));
    let inv = parse_mir(&format!("{PAIR}; :mir invert"));
    assert_eq!(inv, recant_mir::invert::module(&fwd));
    assert!(recant_mir::wf::check(&inv).is_ok());

    let cg = defined(&repl(&[], &format!("{CALLS}; :mir callgraph")));
    assert!(cg.contains("main -> inc [call x2]\nmain -> inc [uncall x1]\n"));
    let no_calls = defined(&repl(&[], &format!("{PAIR}; :mir callgraph")));
    assert_eq!(no_calls, "procs main\n(no calls)\n");

    let opt_rows = ndjson(&repl(
        &["--json"],
        "x: u32; fn main() { x += 3; x += 4 }; :asm; :opt on; :mir stats; :asm; :asm stats",
    ));
    let (asms, mirs) = (by_kind(&opt_rows, "asm"), by_kind(&opt_rows, "mir"));
    assert!(mirs[0].at("stats").at("opt").as_bool());
    assert_eq!(mirs[0].at("stats").at("total").at("updates").as_i128(), 1);
    assert!(asms[1].at("code_words").as_i128() < asms[0].at("code_words").as_i128());
    assert_eq!(asms[2].at("code_words").as_i128(), 2);

    let src = Temp::new("repl-asm-burn.rc");
    let bin = Temp::new("repl-asm-burn.bin");
    let (file, bin_p) = (src.path().to_str().unwrap(), bin.path().to_str().unwrap());
    let sv = repl(
        &[],
        &format!("{BURN}; :save {file}; :asm stats; :asm bogus"),
    );
    assert!(sv.contains("zero-burn: no (2 burn instructions)\n"));
    assert!(sv.ends_with("error: :asm expects stats\n"));
    let built = recant(&["build", file, "--json", "-o", bin_p]);
    assert_eq!(built.code, Exit::Ok, "{built:?}");
    let b = parse_json(&built.out);
    let r = ndjson(&repl(&["--json"], &format!("{BURN}; :asm; :asm stats")));
    let a = by_kind(&r, "asm");
    assert_eq!(a[1].at("code_words"), b.at("instructions"));
    assert_eq!(a[1].at("families"), b.at("families"));
    assert_eq!(a[1].at("burn_instructions").as_i128(), 2);
    assert!(!a[1].at("zero_burn").as_bool());
}

#[test]
fn repl_trace_and_rtrace_leave_store_unchanged() {
    let cmd = format!("{PAIR}; :set x 5; :trace; :rtrace; :trace x += 3; :store");
    let out = repl(&[], &cmd);
    assert!(out.contains("trace (mir, forward)\n1 main fwd depth=0 update Add x: 5 -> 8\n"));
    let bwd = "trace (mir, backward)\n1 main bwd depth=0 update Sub y: 0 -> 4294967291";
    assert!(out.contains(bwd));
    assert!(out.ends_with("x = 5 (0x00000005)\ny = 0 (0x00000000)\n"));

    let h_cmd = format!("{BURN}; :set a 3; :run; :rtrace");
    let horizon = ndjson(&repl(&["--json"], &h_cmd));
    let h = horizon.last().unwrap();
    assert!(h.at("ok").as_bool() && !h.at("trace_ok").as_bool());
    assert_eq!(h.at("stop").as_str(), "SHorizon");
    assert_eq!(h.at("steps").as_i128(), 8);

    let fuel = repl(
        &["--fuel", "2"],
        "x: u32; fn main() { for i in 0..5 { x += 1; } }; :trace; :store",
    );
    assert!(fuel.contains("stop SFuel\n") && fuel.ends_with("x = 0 (0x00000000)\n"));

    let trunc = ndjson(&repl(
        &["--json", "--fuel", "5000", "--budget", "5000"],
        "arr: [u32; 3]; fn main() { for i in 0..1500 { arr[1] += 1; } }; :trace",
    ));
    let t = trunc.last().unwrap();
    assert!(t.at("truncated").as_bool() && t.at("trace_ok").as_bool());
    assert_eq!(t.at("events_shown").as_i128(), 1000);
}

#[test]
fn repl_fuzz_contracts_shrinks_bugs_and_requires_main() {
    let contract =
        "k: u32; out: u32; fn main() requires k < 4 ensures out == old(out) + k { out += k }";
    let buggy = "k: u32; out: u32; fn main() ensures out == old(out) { if k == 3 { out += 1 } }";
    let no_main = repl(&[], ":fuzz; k: u32; fn h() { k += 1 }; :fuzz 4");
    let need_main = "error: no fn main in session: define fn main() before :fuzz\n";
    assert_eq!(no_main.matches(need_main).count(), 2);

    let pass_cmd = format!("{contract}; :set out 9; :fuzz 10; :fuzz 0x10 7; :state");
    let pass = repl(&[], &pass_cmd);
    assert!(pass.contains("iterations=10 checked=10") && pass.contains("seed=7 iterations=16"));
    assert!(pass.ends_with("k = 0\nout = 9\n"));
    for mode in ["", ":engine emu; ", ":opt on; "] {
        let cmd = format!("{buggy}; :set out 2; {mode}:fuzz 200; :state");
        let out = repl(&[], &cmd);
        assert!(out.contains("FAIL seed=") && out.contains("shrunk start store: [3, 0]"));
        assert!(out.contains("named_input: { k: 3, out: 0 }"));
        assert!(out.ends_with("k = 0\nout = 2\n"), "{mode}: {out}");
    }
    let f_cmd = format!("{buggy}; :fuzz 200 9; :fuzz 0; :fuzz 1 nope");
    let rows = ndjson(&repl(&["--json"], &f_cmd));
    let f = by_kind(&rows, "fuzz");
    assert!(f[0].at("ok").as_bool() && !f[0].at("passed").as_bool());
    let fail = f[0].at("fuzz").at("failure");
    assert_eq!(fail.at("shrunk_input").ints(), [3, 0]);
    assert!(!f[1].at("ok").as_bool() && !f[2].at("ok").as_bool());

    let dir = TempDir::new("repl-fuzz-dash");
    let sub = dir.path().join("-dir");
    fs::create_dir_all(&sub).unwrap();
    let dash_src = "edition \"2027\"\nk: u32\nout: u32\n\
        fn main() requires k < 8 ensures out == old(out) {\n  if k == 3 { out += 1 }\n}\n";
    fs::write(sub.join("bad.rc"), dash_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir.path())
        .args(["repl", "--commands", ":load -dir/bad.rc; :fuzz 200"])
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && stdout.contains("FAIL seed="));
}

#[test]
fn repl_static_audits_matrix_with_opt_and_proc_filter() {
    let empty_cmds = ":parks; :ios; :calls; :branches; :mems; :swaps; :burns; :updates; \
        :horizons; :ins; :outs";
    assert_eq!(
        repl(&[], empty_cmds),
        "no park/wake sites\nno I/O sites\nno calls\nno branches\nno mems\nno swaps\n\
         no burns\nno updates\nno horizons\nno ins\nno outs\n"
    );
    let pi_cmd =
        format!("{PARK_IO}:parks; :ios; :opt on; :parks; :ios; :opt off; :drop main; :parks; :ios");
    let park_io = repl_skipped(&[], &pi_cmd, 2);
    assert!(park_io.contains("parks (6):\n") && park_io.contains("ios (4):\n"));
    assert!(park_io.ends_with(
        "dropped main\nparks (2):\n  helper: park p.x\n  helper: wake p.x\n\
         ios (2):\n  helper: in_exch p.x\n  helper: out_commit p.x\n"
    ));

    let cb_cmd = format!(
        "{CALL_BRANCH}:set x 7; :set x 9; :undo; :calls; :calls leaf; :calls main; \
         :branches; :branches count; :branches leaf; :opt on; :calls; :branches; \
         :opt off; :redo; :p x"
    );
    let cb = repl(&[], &cb_cmd);
    assert!(cb.contains("calls (6):\n") && cb.contains("calls to leaf (3):\n"));
    assert!(cb.contains("no calls to main\n") && cb.contains("branches (5):\n"));
    assert!(cb.contains("branches in count (3):\n") && cb.contains("no branches in leaf\n"));
    assert!(cb.ends_with("redone\nx = 9\n"), "{cb}");

    let ms_cmd = format!(
        "{MEM_SWAP}:mems; :mems helper; :mems quiet; :swaps; :swaps main; :opt on; :mems; :swaps"
    );
    let ms = repl(&[], &ms_cmd);
    assert!(ms.contains("mems (3):\n") && ms.contains("no mems in quiet\n"));
    assert!(ms.contains("swaps (2):\n") && ms.contains("swaps in main (1):\n"));

    let bu_cmd = format!(
        "{BURN_UPD}:burns; :burns helper; :updates; :updates main; :opt on; :burns; :updates"
    );
    let bu = repl(&[], &bu_cmd);
    assert!(bu.contains("burns (2):\n  main: burn y\n  helper: burn p.x\n"));
    assert!(bu.contains("updates (5):\n") && bu.contains("updates in main (3):\n"));

    let hi_cmd = format!(
        "{HORIZON_IO}:horizons; :horizons helper; :ins; :ins main; :outs; :outs helper; \
         :opt on; :horizons; :ins; :outs; :opt off; :drop main; :ins; :outs"
    );
    let hi = repl(&[], &hi_cmd);
    assert!(hi.contains("horizons (6):\n") && hi.contains("horizons in helper (3):\n"));
    assert!(hi.contains("ins (2):\n") && hi.contains("outs (2):\n"));
    assert!(hi.ends_with("ins (1):\n  helper: in_exch p.x\nouts (1):\n  helper: out_commit p.y\n"));
}

#[test]
fn repl_audits_json_schema() {
    let pi_cmd = format!("{PARK_IO}:parks; :ios; :opt on; :parks; :ios; :parks x; :ios x");
    let pi = ndjson(&repl_skipped(&["--json"], &pi_cmd, 2));
    let (parks, ios) = (by_kind(&pi, "parks"), by_kind(&pi, "ios"));
    assert_eq!(parks[0].at("count").as_i128(), 6);
    assert!(!parks[0].at("opt").as_bool() && parks[1].at("opt").as_bool());
    assert!(!parks[2].at("ok").as_bool() && parks[2].get("sites").is_none());
    assert_eq!(ios[0].at("count").as_i128(), 4);
    assert!(ios[1].at("opt").as_bool() && !ios[2].at("ok").as_bool());

    let cb_cmd =
        format!("{CALL_BRANCH}:calls; :calls leaf; :branches; :branches count; :opt on; :calls");
    let cb = ndjson(&repl(&["--json"], &cb_cmd));
    let (calls, br) = (by_kind(&cb, "calls"), by_kind(&cb, "branches"));
    assert!(calls[0].at("count").as_i128() == 6 && calls[1].at("target").as_str() == "leaf");
    assert!(calls[2].at("opt").as_bool() && br[0].at("count").as_i128() == 5);
    assert_eq!(br[1].at("sites")[0].at("kind").as_str(), "if");

    let ms = ndjson(&repl(&["--json"], &format!("{MEM_SWAP}:mems; :swaps")));
    assert_eq!(by_kind(&ms, "mems")[0].at("count").as_i128(), 3);
    let sw = &by_kind(&ms, "swaps")[0].at("sites")[0];
    assert_eq!(sw.at("right").as_str(), "y");

    let bu_cmd = format!("{BURN_UPD}:burns; :updates; :opt on; :updates main");
    let bu = ndjson(&repl(&["--json"], &bu_cmd));
    let upds = by_kind(&bu, "updates");
    assert_eq!(by_kind(&bu, "burns")[0].at("count").as_i128(), 2);
    assert!(upds[0].at("count").as_i128() == 5 && upds[1].at("opt").as_bool());

    let hi_cmd = format!("{HORIZON_IO}:horizons; :ins; :outs; :ins a b; :outs ghost");
    let hi = ndjson(&repl(&["--json"], &hi_cmd));
    let (ho, ins, outs) = (
        by_kind(&hi, "horizons"),
        by_kind(&hi, "ins"),
        by_kind(&hi, "outs"),
    );
    assert_eq!(ho[0].at("count").as_i128(), 6);
    assert!(ins[0].at("count").as_i128() == 2 && !ins[1].at("ok").as_bool());
    assert!(outs[0].at("count").as_i128() == 2 && !outs[1].at("ok").as_bool());
}

#[test]
fn repl_audit_errors_double_underscore_and_manifest_imports() {
    let err = repl(
        &[],
        ":calls a b; :branches a b; :mems main; :swaps nope; :burns a b; :updates nope; \
         :horizons a b; :ins a b; :outs nope",
    );
    let wants = "error: expected :calls [PROC]\n|error: expected :branches [PROC]\n|\
        error: unknown procedure `main`\n|error: expected :burns [PROC]\n|\
        error: expected :horizons [PROC]\n|error: expected :ins [PROC]\n|\
        error: unknown procedure `nope`\n";
    for w in wants.split('|') {
        assert!(err.contains(w), "missing {w:?}");
    }

    let loc = ndjson(&repl(
        &["--json"],
        "fn main() { local tmp__word: u32 = 0 { tmp__word += 1; burn tmp__word } \
         delocal tmp__word = 0 }; :updates; :burns; :horizons; :opt on; :updates",
    ));
    let lu = by_kind(&loc, "updates");
    assert_eq!(site_vars(lu[0]).len(), 3);
    assert_eq!(site_vars(lu[1]), ["tmp__word"]);
    assert_eq!(site_vars(by_kind(&loc, "burns")[0]), ["tmp__word"]);

    let lbl = ndjson(&repl(
        &["--json"],
        "struct Inner { v: u32 }; struct Outer { inner: Inner }; struct S { a__b: u32 }; \
         s__1: S; foo__bar: u32; o: Outer; w: u64; \
         fn main() { local tmp__word: u32 = 0 { in_exch tmp__word; out_commit tmp__word; \
         burn tmp__word } delocal tmp__word = 0; foo__bar += 1; s__1.a__b ^= 2; \
         in_exch o.inner.v; out_commit o.inner.v; in_exch w__lo; out_commit w__hi }; \
         :updates; :ins; :outs",
    ));
    let (li, lo) = (by_kind(&lbl, "ins")[0], by_kind(&lbl, "outs")[0]);
    assert_eq!(site_vars(li), ["tmp__word", "o.inner.v", "w.lo"]);
    assert_eq!(site_vars(lo), ["tmp__word", "o.inner.v", "w.hi"]);
    let upds = site_vars(by_kind(&lbl, "updates")[0]);
    assert!(upds.contains(&"foo__bar") && upds.contains(&"s__1.a__b"));

    let dir = TempDir::new("repl-manifest-audit");
    fs::create_dir_all(dir.path().join("vendor/dep/src")).unwrap();
    let toml =
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n";
    fs::write(dir.path().join("recant.toml"), toml).unwrap();
    let leaf = dir.path().join("vendor/dep/src/leaf.rc");
    let valid_leaf = "edition \"2027\"\nstruct Inner { v: u32 }\n";
    fs::write(&leaf, valid_leaf).unwrap();
    let lib_src = "edition \"2027\"\nimport \"leaf.rc\"\n\
        struct Pair { inner: Inner, b: u32 }\nconst STEP: u32 = 3\n";
    fs::write(dir.path().join("vendor/dep/src/lib.rc"), lib_src).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(dir.path())
        .args(["repl", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut rd = BufReader::new(child.stdout.take().unwrap());
    let mut buf = String::new();
    rd.read_line(&mut buf).unwrap();
    assert!(buf.contains("\"event\":\"start\""));
    let mut send = |cmd: &str| {
        writeln!(stdin, "{cmd}").unwrap();
        stdin.flush().unwrap();
        buf.clear();
        rd.read_line(&mut buf).unwrap();
        buf.clone()
    };
    let setup = "import \"dep/lib.rc\" as dep|p: dep::Pair|w: u64|\
        fn main() { p.inner.v += dep::STEP; w += 1 }|:mark m0|:set p__inner__v 3|:undo";
    for s in setup.split('|') {
        assert!(send(s).contains("\"ok\":true"), "{s}");
    }
    let ok_upd = send(":updates");
    assert!(ok_upd.contains("p.inner.v") && ok_upd.contains("w.lo"));
    fs::write(&leaf, "edition \"2027\"\nstruct Inner { v: Missing }\n").unwrap();
    let bad_upd = send(":updates");
    assert!(bad_upd.contains("\"ok\":false") && bad_upd.contains("R-WF-018"));
    fs::write(&leaf, valid_leaf).unwrap();
    assert!(send(":marks").contains("m0") && send(":redo").contains("\"ok\":true"));
    assert!(send(":p p").contains("v: 3"));
    let _ = send(":quit");
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
