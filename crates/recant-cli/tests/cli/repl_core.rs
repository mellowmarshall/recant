#![doc = "Core `recant repl` CLI tests: const eval, typed `:set`/`:state`/`:p`/`:mem`, hidden `$` scratch guard, `mir`/`emu` execution and round-trip, session undo/redo/marks/diff/clear/zero, limits/load/save, multiline/attributed items, `:quit` escapes (piped + PTY), JSON schema, and usage/help."]

use crate::lint_uncompute::TempDir;
use crate::script_flag::{Json, ndjson, piped};
use crate::support::{Temp, recant};
use recant_cli::certify::SKIP_IO;
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const DEFS: &str = "enum Mode { A, B }; struct Point { x: i32, y: i32 }; struct Inner { y: u16 }; \
    struct Outer { a: u8, inner: Inner }; x: u32; b8: u8; s8: i8; h: u16; sh: i16; si: i32; \
    flag: bool; wide: u64; swide: i64; md: Mode; s: Outer; p: Point; t: (u32, i64); \
    a: [u32; 2]; grid: [[u32; 3]; 2]; pts: [Point; 2]";
const SETS: &str = ":set x 0xdeadbeef; :set b8 200; :set s8 -2; :set h 0x8001; :set sh -3; \
    :set si -5; :set flag true; :set wide 0x123456789abcdef0; :set swide -3; :set s.inner.y 9; \
    :set p.x -7; :set t.0 9; :set t.1 -5; :set a[0] 3; :set grid[1][2] 5; :set pts[1].x -7; \
    :set md Mode::B";
const LOCAL: &str = "import \"std/filter.rc\" as filter; x: u32; row: [u8; 4]; prev: [u8; 4]; \
    fn f() { local tmp: [u8; 4] { tmp[0] += 3; x += tmp[0] as u32; tmp[0] -= 3 } delocal tmp }; \
    fn main() { cant f(); cant filter::png_sub(&mut row); \
    cant filter::png_paeth(&mut row, &prev) }";
const LOOP: &str = "x: u32; fn main() { for i in 0..50 { x += 1 } }";
const MODE: &str = "enum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }; \
    struct Holder { mode: Mode, n: u32 }; mode: Mode; h: Holder; hs: [Holder; 2]; x: u32; \
    fn main() { if let Mode::Add(v) = mode { x += v } }";
const PTY: &str = r#"
import os, pty, select, sys, time
def session(lines):
    pid, fd = pty.fork()
    if pid == 0: os.execv(sys.argv[1], [sys.argv[1], "repl"])
    out = b""
    for line, prompt in [(None, b"recant> ")] + lines:
        mark = len(out)
        if line is not None: os.write(fd, line.encode())
        end = time.time() + 60
        while prompt not in out[mark:] and time.time() < end:
            if select.select([fd], [], [], 0.2)[0]:
                try: out += os.read(fd, 4096)
                except OSError: break
        assert prompt in out[mark:], (line, prompt, out)
    end = time.time() + 60
    while time.time() < end:
        if select.select([fd], [], [], 0.2)[0]:
            try: chunk = os.read(fd, 4096)
            except OSError: break
            if not chunk: break
            out += chunk
    _, status = os.waitpid(pid, 0)
    assert os.waitstatus_to_exitcode(status) == 0, (status, out)
    return out.decode().replace("\r\n", "\n")
for opener, quit in [("fn f(x: u32", ":quit"), ("a: [u32; 2", ":q"), ("fn g() {", ":quit")]:
    out = session([(opener + "\n", b"   ...> "), (quit + "\n", b"bye")])
    assert "error: R-SYN-001 syntax: " in out and out.index("error: R-SYN-001") < out.index("bye\n")
    assert out.count("   ...> ") == 1, out
out = session([("x: u32\n", b"recant> "), ("fn main() {\n", b"   ...> "), ("  x += 1\n", b"   ...> "),
    ("}\n", b"recant> "), (":items\n", b"recant> "), (":run\n", b"recant> "), (":quit\n", b"bye")])
assert "defined main\n" in out and "x: 0 -> 1 (0x00000001)\n" in out and "error" not in out, out
"#;

pub(crate) fn repl(flags: &[&str], commands: &str) -> String {
    repl_skipped(flags, commands, 0)
}

pub(crate) fn repl_skipped(flags: &[&str], commands: &str, warned: usize) -> String {
    let mut args = vec!["repl", "--commands", commands];
    args.extend_from_slice(flags);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(r.err, format!("{SKIP_IO}\n").repeat(warned), "{r:?}");
    r.out
}

pub(crate) fn has_all(out: &str, wants: &[&str]) {
    for want in wants {
        assert!(out.contains(want), "missing {want:?} in:\n{out}");
    }
}

fn repl_piped(flags: &[&str], stdin: &str) -> String {
    let mut args = vec!["repl"];
    args.extend_from_slice(flags);
    let (code, out, err) = piped(&args, stdin.as_bytes());
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}{err}");
    out
}

fn spec(rel: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap();
    root.join(rel).to_str().unwrap().to_owned()
}

#[test]
fn repl_const_eval_and_bad_input_state_rollback() {
    let out = repl(
        &[],
        "1 + 2 * 3; const fn sq(x: u32) -> u32 { x * x }; sq(7); :eval sq(3) + 1; \
         struct Point { x: u32, y: u32 }; const P: Point = Point { x: 3, y: 4 }; P; \
         impl Point { const fn sum(self) -> u32 { self.x + self.y } }; P.sum(); \
         enum Color { Red, Green }; Color::Green; [1, 2, 3]; [7; 2]; (1, 2); \
         import \"std/prng.rc\" as prng; prng::xorshift32(1); prng::WEYL; \
         const fn constrain(v: u32) -> u32 { v + 1 }; constrain(3); u64::BYTES; \
         i8::MIN.unsigned_abs(); (-7 as i32).div_euclid(4); [10, 20, 30].split_first(); \
         (1 as u8).carrying_add(255, true)",
    );
    has_all(
        &out,
        &[
            "7\ndefined sq\n49\n10\n",
            "Point { x: 3, y: 4 }\n",
            "Color::Green\n[1, 2, 3]\n[7, 7]\n(1, 2)\n",
            "270369\n2654435769\n",
            "4\n8\n128\n-2\n(10, [20, 30])\n(1, true)\n",
        ],
    );
    assert!(!out.contains("error:"), "{out}");
    let bad = repl(
        &[],
        "const A: u32 = 5; x: u32; :set x 9; const B: u32 = nope; const assert A == 6; \
         fn broken() { y += 1 }; 1 +; missing; :frob; :set x; :set y 1; :set x zz; \
         :eval; :store; A",
    );
    let lines: Vec<&str> = bad.lines().collect();
    assert_eq!(lines[..3], ["defined A", "defined x", "x = 9 (0x00000009)"]);
    assert!(lines[3..13].iter().all(|l| l.starts_with("error: ")));
    assert_eq!(lines[13..], ["x = 9 (0x00000009)", "5"]);
}

#[test]
fn repl_typed_set_state_mem_and_hidden_scratch_guard() {
    let out = repl(
        &[],
        &format!(
            "{DEFS}; {SETS}; :state x; :state s8; :state wide; :state s.inner; :state grid[1]; \
             :state pts[1]; :state md; :p pts[1].x; :p p__x; :p m[0]; :p/x x; :p/d s8; \
             :p/b b8; :p/x wide; :p/d swide; :print/d p.x; :state/x t.0; :p/x m[0]; \
             :mem 0 2; :mem/x 0 2; :mem/d 0 1; :mem 0 0; :mem 99; :set s.a 256; :set flag maybe; \
             :set grid[2][0] 1; :p/x flag; :p/z x; :state $t0; :p $t; :p/x $t"
        ),
    );
    has_all(
        &out,
        &[
            "x = 3735928559\ns8 = -2\nwide = 1311768467463790320\ns.inner = { y: 9 }\n\
             grid[1] = [0, 0, 5]\npts[1] = { x: -7, y: 0 }\nmd = { tag: 1 }\n\
             pts[1].x = -7\np__x = 4294967289 (0xfffffff9)\nm[0] = 3 (0x00000003)\n",
            "x = 0xdeadbeef\ns8 = -2\nb8 = 0b11001000\nwide = 0x123456789abcdef0\nswide = -3\n\
             p.x = -7\nt.0 = 0x00000009\nm[0] = 0x00000003\n",
            "m[0] = 3 (0x00000003)\nm[1] = 0 (0x00000000)\nm[0] = 0x00000003\n\
             m[1] = 0x00000000\nm[0] = 3\nno memory words\nerror: memory address out of range\n",
            "out of range for u8",
            "not a bool",
            "out of bounds",
            "error: format `/x` applies to integer targets, not `flag`\n",
            "error: unknown format in `:p/z`: use /x, /u, /d, or /b\n",
            "error: `$t0` is internal compiler scratch and cannot be inspected\n",
            "error: `$t` is internal compiler scratch and cannot be inspected\n",
        ],
    );
    let hidden = repl(
        &[],
        &format!(
            "{LOCAL}; :set row[1] 3; :store; :set $local_array[0] 5; :set m[8] 5; :run; :store; \
             :back; :roundtrip; :state"
        ),
    );
    assert_eq!(hidden.matches("$local").count(), 1, "{hidden}");
    let errs: Vec<&str> = hidden.lines().filter(|l| l.starts_with("error:")).collect();
    assert_eq!(
        errs,
        [
            "error: `$local_array[0]` is internal compiler scratch and cannot be set",
            "error: m[8] is internal compiler scratch",
        ]
    );
    assert!(hidden.contains("x: 0 -> 3 (0x00000003)\n") && hidden.contains("roundtrip PASS"));
    assert!(hidden.ends_with("x = 0\nrow = [0, 3, 0, 0]\nprev = [0, 0, 0, 0]\n"));
    let hj = repl(
        &["--json"],
        &format!("{LOCAL}; :set row[1] 3; :run; :back; :store"),
    );
    assert!(!hj.contains("$local"), "{hj}");
    let rows = ndjson(&hj);
    let arrs = rows.last().unwrap().at("store").at("arrays");
    assert_eq!(arrs.at("row").ints(), [0, 3, 0, 0]);
    assert!(arrs.get("$local_array").is_none());
}

#[test]
fn repl_run_back_and_roundtrip_on_mir_and_emu() {
    let prng_cmd = "import \"std/prng.rc\" as prng; seed: u32; :set seed 2463534242; \
        :run cant prng::xorshift32_step(&mut seed); seed; :back; seed; \
        :back recant prng::xorshift32_step(&mut seed); seed";
    for flags in [&[][..], &["--opt"]] {
        let prng = repl(flags, prng_cmd);
        let l: Vec<&str> = prng.lines().collect();
        assert_eq!(
            l[3..],
            [
                "seed: 2463534242 -> 723471715 (0x2b1f4d63)",
                "723471715",
                "seed: 723471715 -> 2463534242 (0x92d68ca2)",
                "2463534242",
                "seed: 2463534242 -> 723471715 (0x2b1f4d63)",
                "723471715",
            ],
            "{flags:?} {prng}"
        );
    }
    let session = "x: u32; a: [u32; 2]; :set x 4; fn main() { a[1] += x; x += 3 }";
    for engine in ["mir", "emu"] {
        for opt in ["off", "on"] {
            let cmd = format!(
                "{session}; :engine {engine}; :opt {opt}; :roundtrip; :rt burn x; \
                 :rt x += 1; :run assert x == 1; :store"
            );
            let out = repl(&[], &cmd);
            assert!(out.contains(&format!("roundtrip PASS ({engine}, forward ")));
            assert!(out.contains("the backward run failed: stop SHorizon"));
            assert!(out.contains("error: stop SAssert: the store is unchanged\n"));
            assert!(out.ends_with("x = 4 (0x00000004)\na = [0, 0]\n"), "{out}");
        }
    }
    let tagged = repl(
        &[],
        &format!(
            "{MODE}; :set mode.tag 1; :set mode.p0 7; :set hs[1].mode.tag 1; :set hs[1].n 3; \
             :state; :run; :back; :roundtrip"
        ),
    );
    assert!(!tagged.contains("error:") && tagged.contains("mode = { tag: 1, p0: 7, p1: 0 }\n"));
    assert!(tagged.contains("x: 0 -> 7 (0x00000007)\nx: 7 -> 0 (0x00000000)\nroundtrip PASS"));
    let fsm = spec("spec/lang/ed2027/retag_fsm.rc");
    let fsm_cmd =
        format!(":load {fsm}; :set states[1].tag 1; :set states[1].p0 5; :run; :back; :roundtrip");
    let fsm_out = repl(&[], &fsm_cmd);
    assert!(!fsm_out.contains("error:") && fsm_out.contains("roundtrip PASS"));
    let old = spec("spec/lang/examples/scoped/tagged_state.rc");
    let legacy = repl(&[], &format!(":load {old}; :state"));
    assert!(legacy.contains("cannot read item `procedure main`"));
    assert!(legacy.ends_with("the store is empty\n"));
}

#[test]
fn repl_session_state_machine_undo_redo_marks_diff_clear_zero() {
    let out = repl(
        &[],
        "x: u32; a: [u32; 2]; :set x 5; :mark a; fn main() { x += 1 }; :run; :set a[1] 9; \
         :mark b; :status; :diff @a @b; :diff @b @a; :diff zero @a; :diff prev; :history; \
         :undo; :marks; :redo; :restore @a; :store; :back; :restore @b; :unmark a; \
         :unmark nope; :marks; :clear marks; :marks; :history; :clear history; :history; \
         :back; :mark k; :run; :clear all; :marks; :history; :zero; :store; :mark keep; \
         :reset; :store; :marks; :restore @keep; :store; :undo; :undo; :store",
    );
    has_all(
        &out,
        &[
            "marked a (2 items)\n",
            "items: 3, vars: 1, arrays: 1, runs: 1, undo: 6, redo: 0, marks: 2\n",
            "x: 5 -> 6 (0x00000006)\nm[1]: 0 -> 9 (0x00000009)\n",
            "x: 6 -> 5 (0x00000005)\nm[1]: 9 -> 0 (0x00000000)\n",
            "  1: fn main\n",
            "restored @a (2 items)\nx = 5 (0x00000005)\na = [0, 0]\nerror: no :run to reverse\n",
            "unmarked a\nerror: no mark `nope`\nb  (3 items, 1 runs)\n",
            "cleared 1 mark\nno marks\n  1: fn main\ncleared 1 run\nno run history\n",
            "cleared 1 mark, 1 run\nno marks\nno run history\n",
            "zeroed store\nx = 0 (0x00000000)\na = [0, 0]\n",
            "reset\nthe store is empty\nkeep  (3 items, 0 runs)\nrestored @keep (3 items)\n",
        ],
    );
    let kw = repl(
        &[],
        "x: u32; :mark zero; :set x 1; :mark prev; :set x 2; :mark now; :set x 3; \
         :diff @zero @prev; :diff @prev @now; :diff @now now; :diff prev @prev; :diff zero @zero",
    );
    assert!(kw.ends_with(
        "x: 0 -> 1 (0x00000001)\nx: 1 -> 2 (0x00000002)\nx: 2 -> 3 (0x00000003)\n\
         x: 2 -> 1 (0x00000001)\nno changes\n"
    ));
}

#[test]
fn repl_limits_load_relative_imports_and_save_roundtrip() {
    let mir_cmd =
        format!("{LOOP}; :run; :limits budget 0; :run; :limits reset; :run; :back; :back; :store");
    let mir = repl(&["--budget", "1000"], &mir_cmd);
    assert!(mir.contains("x: 0 -> 50 (0x00000032)\nbudget = 0\nerror: stop SFuel"));
    assert!(mir.ends_with("x = 0 (0x00000000)\n"), "{mir}");
    let emu_cmd = format!("{LOOP}; :run; :limits steps 0x10000; :run; :back; :limits reset; :run");
    let emu = repl(&["--engine", "emu", "--steps", "4"], &emu_cmd);
    assert!(emu.contains("error: limit 4 steps: the store is unchanged\nsteps = 65536\n"));
    assert!(emu.ends_with("error: limit 4 steps: the store is unchanged\n"));

    let dir = TempDir::new("repl-core-proj");
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    std::fs::create_dir_all(dir.path().join("other")).unwrap();
    let helper = "edition \"2027\"\nfn add3(v: &mut u32) {\n  v += 3\n}\n";
    std::fs::write(dir.path().join("lib/helpers.rc"), helper).unwrap();
    let main = dir.path().join("main.rc");
    let main_src = "edition \"2027\"\nimport \"lib/helpers.rc\" as helpers\nconst START: u32 = 10\n\
         count: u32\nfn main() {\n  cant helpers::add3(&mut count)\n}\n";
    std::fs::write(&main, main_src).unwrap();
    let ms = main.to_str().unwrap();
    assert_eq!(
        repl(&["--load", ms], "START + 1; :run; :back; :store"),
        "11\ncount: 0 -> 3 (0x00000003)\ncount: 3 -> 0 (0x00000000)\ncount = 0 (0x00000000)\n"
    );
    let saved = dir.path().join("saved.rc");
    let keep_tmp = dir.path().join(".saved.rc.tmp");
    let bad_dst = dir.path().join("other/moved.rc");
    std::fs::write(&keep_tmp, b"keep\n").unwrap();
    let sv_cmd = format!(":save {}; :save {}", bad_dst.display(), saved.display());
    let sv = repl(&["--load", ms], &sv_cmd);
    assert!(sv.contains("error: ") && !bad_dst.exists() && sv.contains("saved "));
    assert_eq!(std::fs::read(&keep_tmp).unwrap(), b"keep\n");
    let sp = saved.to_str().unwrap();
    assert_eq!(recant(&["check", sp]).code, Exit::Ok);
    assert_eq!(recant(&["fmt", "--check", sp]).code, Exit::Ok);
    let cast = spec("spec/lang/ed2027/scalar_casts.rc");
    let cast_r = recant(&["repl", "--load", &cast, "--commands", ":store"]);
    assert_eq!(cast_r.code, Exit::Ok);
}

#[test]
fn repl_multiline_attributed_items_drop_and_show() {
    let src = "x: u32\ny: u32\n#[deny(thermodynamic_loss)]\nfn step()\n  \
        requires x < 10\n{\n  x += 1\n}\n:set x 5\n:run call step()\n:show step\n\
        :drop y\n:drop x\n:drop step\n:drop x\n:undo\n:show x\n";
    let out = repl_piped(&[], src);
    assert_eq!(out, repl(&[], src));
    assert!(out.contains("x: 5 -> 6 (0x00000006)\n") && out.contains("dropped y\nerror: "));
    assert!(out.contains("#[deny(thermodynamic_loss)]\nfn step()\n"));
    assert!(out.ends_with("dropped step\ndropped x\nundone\nx: u32\n"));
    assert_eq!(
        repl_piped(&[], "x: u32\n#[deny(thermodynamic_loss)]\n:items\n"),
        "defined x\nerror: an attribute needs an item after it\ndeclarations:\n  x: u32\n"
    );
    let broken = repl_piped(&[], "x: u32\nfn broken()\n:items\n");
    assert!(broken.contains("error: R-SYN-001") && broken.ends_with("declarations:\n  x: u32\n"));
}

#[test]
fn repl_quit_escapes_unclosed_delimiters_on_piped_stdin() {
    for (opener, quit) in [
        ("fn f(x: u32", ":quit"),
        ("a: [u32; 2", ":q"),
        ("fn g() {", ":quit"),
        ("fn g() {\n  x += (1", "  :q  "),
    ] {
        let out = repl_piped(&[], &format!("x: u32\n{opener}\n{quit}\n:store\n"));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert!(lines[0] == "defined x" && lines[1].starts_with("error: R-SYN-001"));
        assert_eq!(lines[2], "bye");
    }
    let eof = repl_piped(&[], "x: u32\nfn f(x: u32\n:store\n");
    assert!(eof.starts_with("defined x\nerror: ") && !eof.contains("bye"));
    let start = Instant::now();
    let flat = repl(&[], &":q\n".repeat(25_000));
    let deep = repl(&[], &"(\n:q\n".repeat(25_000));
    assert!(start.elapsed() < Duration::from_secs(20) && flat == "bye\n");
    assert!(deep.lines().count() == 2 && deep.starts_with("error: ") && deep.ends_with("\nbye\n"));
}

#[test]
fn repl_quit_escapes_unclosed_delimiter_on_a_terminal() {
    let out = Command::new("python3")
        .args(["-I", "-c", PTY, env!("CARGO_BIN_EXE_recant")])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
}

#[test]
fn repl_core_json_schema() {
    let rows = ndjson(&repl(
        &["--json"],
        "x: u32; a: [u32; 2]; :set x 3; :set a[1] 7; :run x += 1; :state; :state x; \
         :p x; :p/x x; :mem; :mem/x 1 1; :mark m; :marks; :diff zero; :status; :history; \
         :unmark m; :unmark m; :rt x += 1; :limits budget 32; :limits reset; :clear all; \
         :zero; :undo; :redo; :show x; :drop x; :nope; :q",
    ));
    assert!(!rows[0].at("opt").as_bool() && rows[0].at("loaded").is_null());
    assert_eq!(rows[0].at("engine").as_str(), "mir");
    let k = |n: &str| -> Vec<&Json> {
        rows[1..]
            .iter()
            .filter(|j| j.at("kind").as_str() == n)
            .collect()
    };
    let (st, pr, mm, lm) = (k("state"), k("print"), k("mem"), k("limits"));
    assert_eq!(k("run")[0].at("store").at("vars").at("x").as_i128(), 4);
    assert!(st[0].at("named").at("x").as_i128() == 4 && st[1].at("path").as_str() == "x");
    assert!(pr[0].at("value").as_str() == "4" && pr[1].at("format").as_str() == "x");
    assert!(mm[0].at("words").ints() == [0, 7] && mm[1].at("format").as_str() == "x");
    assert_eq!(k("mark")[0].at("mark").as_str(), "m");
    assert_eq!(k("marks")[0].at("marks").as_arr().len(), 1);
    assert_eq!(k("diff")[0].at("changes").as_arr().len(), 2);
    assert_eq!(k("status")[0].at("marks").as_i128(), 1);
    assert_eq!(k("history")[0].at("runs").strs(), ["x += 1"]);
    let um = k("unmark");
    assert!(um[0].at("ok").as_bool() && um[0].at("mark").as_str() == "m");
    assert_eq!(um[0].at("text").as_str(), "unmarked m\n");
    assert!(!um[1].at("ok").as_bool() && um[1].at("error").as_str() == "no mark `m`");
    assert!(k("roundtrip")[0].at("roundtrip_ok").as_bool());
    assert!(lm[0].at("budget").as_i128() == 32 && lm[1].at("budget").as_i128() == 0);
    assert_eq!(k("clear")[0].at("target").as_str(), "all");
    assert_eq!(k("zero")[0].at("store").at("vars").at("x").as_i128(), 0);
    assert!(k("undo")[0].at("ok").as_bool() && k("redo")[0].at("ok").as_bool());
    assert_eq!(k("show")[0].at("source").as_str(), "x: u32");
    assert_eq!(k("drop")[0].at("dropped").as_str(), "x");
    assert!(!k("command")[0].at("ok").as_bool() && k("quit")[0].at("text").as_str() == "bye\n");
}

#[test]
fn repl_usage_errors_and_help() {
    let file = Temp::with("repl-args.rc", "edition \"2027\"\nfn main() {\n}\n");
    let path = file.path().to_str().unwrap();
    let bad_flags = "--bad;extra.rc;--load;--commands;--fuel no;--budget -1;\
        --json --json;--engine riscv;--steps many";
    for flags in bad_flags.split(';') {
        let mut args = vec!["repl"];
        args.extend(flags.split(' '));
        assert_eq!(recant(&args).code, Exit::Usage, "{flags}");
    }
    for args in [
        &["run", path, "--load", path][..],
        &["debug", path, "--load", path],
        &["check", path, "--commands", "1"],
    ] {
        assert_eq!(recant(args).code, Exit::Usage, "{args:?}");
    }
    let miss = recant(&["repl", "--load", "missing-repl-file.rc"]);
    assert_eq!(miss.code, Exit::Io);
    let bad = Temp::with("repl-bad.rc", "edition \"2027\"\nconst A: u32 = nope\n");
    let bp = bad.path().to_str().unwrap();
    let r = recant(&["repl", "--load", bp, "--commands", ":q"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("R-") && r.out.is_empty());
    let help = repl(&[], ":help");
    let needles = ":back [STMT];:state [PATH];:save FILE.rc;:opt [on|off];:type EXPR | :t EXPR;\
        :asm [stats];:mir [invert|stats|callgraph];:roundtrip [STMT];:trace [STMT];\
        :rtrace [STMT];:drop NAME;:show NAME;:fuzz [N [SEED]];:limits reset;:zero-burn;\
        :p/FMT TARGET;:diff [FROM [TO]];:mark NAME;:status;:mem[/FMT] [ADDR [LEN]];\
        :history | :runs;:procs;:check;:clear marks|m | history|h | all;:parks;:ios;\
        :calls [PROC];:branches [PROC];:mems [PROC];:swaps [PROC];:burns [PROC];\
        :updates [PROC];:horizons [PROC];:ins [PROC];:outs [PROC];:quit | :q";
    for needle in needles.split(';') {
        assert!(help.contains(needle), "help missing {needle:?}");
    }
}
