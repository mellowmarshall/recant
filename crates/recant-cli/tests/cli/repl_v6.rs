#![doc = "`recant repl` v6 (#1642): `:redo`, live `:limits`, `:zero-burn` and the `:quit` escape from an unclosed delimiter, through the real binary."]

use crate::repl_v2::{json, repl};
use crate::support::Temp;
use std::io::Write;
use std::process::{Command, Stdio};

const LOOP: &str = "x: u32; fn main() { for i in 0..50 { x += 1 } }";

const PTY: &str = r#"
import os, pty, select, sys, time

def session(lines):
    pid, fd = pty.fork()
    if pid == 0:
        os.execv(sys.argv[1], [sys.argv[1], "repl"])
    out = b""
    for line, prompt in [(None, b"recant> ")] + lines:
        mark = len(out)
        if line is not None:
            os.write(fd, line.encode())
        end = time.time() + 60
        while prompt not in out[mark:] and time.time() < end:
            if select.select([fd], [], [], 0.2)[0]:
                try:
                    out += os.read(fd, 4096)
                except OSError:
                    break
        assert prompt in out[mark:], (line, prompt, out)
    end = time.time() + 60
    while time.time() < end:
        if select.select([fd], [], [], 0.2)[0]:
            try:
                chunk = os.read(fd, 4096)
            except OSError:
                break
            if not chunk:
                break
            out += chunk
    _, status = os.waitpid(pid, 0)
    assert os.waitstatus_to_exitcode(status) == 0, (status, out)
    return out.decode().replace("\r\n", "\n")

for opener, quit in [("fn f(x: u32", ":quit"), ("a: [u32; 2", ":q"), ("fn g() {", ":quit")]:
    out = session([(opener + "\n", b"   ...> "), (quit + "\n", b"bye")])
    assert "error: R-SYN-001 syntax: " in out, out
    assert out.index("error: R-SYN-001") < out.index("bye\n"), out
    assert out.count("   ...> ") == 1, out

out = session([
    ("x: u32\n", b"recant> "),
    ("fn main() {\n", b"   ...> "),
    ("  x += 1\n", b"   ...> "),
    ("}\n", b"recant> "),
    (":items\n", b"recant> "),
    (":run\n", b"recant> "),
    (":quit\n", b"bye"),
])
assert "defined main\n" in out and "items:\n  fn main() {\n" in out, out
assert "x: 0 -> 1 (0x00000001)\n" in out and "error" not in out, out
"#;

fn piped(stdin: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn repl_v6_redo_restores_each_undone_change() {
    let out = repl(
        &[],
        "x: u32; fn main() { x += 1 }; :run; :run; :back; :set x 9; :zero; :drop main; :reset; \
         :undo; :undo; :undo; :undo; :undo; :undo; :undo; :undo; :store; \
         :redo; :items; :redo; :store; :redo; :store; :redo; :store; :redo; :store; \
         :redo; :store; :redo; :items; :redo; :store; :redo",
    );
    let tail = "undone\nundone\nundone\nundone\nundone\nundone\nundone\nundone\n\
        x = 0 (0x00000000)\n\
        redone\ndeclarations:\n  x: u32\nitems:\n  fn main() { x += 1 }\n\
        redone\nx = 1 (0x00000001)\n\
        redone\nx = 2 (0x00000002)\n\
        redone\nx = 1 (0x00000001)\n\
        redone\nx = 9 (0x00000009)\n\
        redone\nx = 0 (0x00000000)\n\
        redone\ndeclarations:\n  x: u32\n\
        redone\nthe store is empty\n\
        error: nothing to redo\n";
    assert!(out.ends_with(tail), "{out}");
    let file = Temp::with("repl-v6-load.rc", "edition \"2027\"\ny: u32\n");
    let path = file.0.to_str().unwrap();
    let loaded = repl(
        &[],
        &format!("x: u32; :set x 3; :load {path}; :undo; :store; :redo; :store; :undo; :redo"),
    );
    assert!(
        loaded
            .ends_with("undone\nx = 3 (0x00000003)\nredone\ny = 0 (0x00000000)\nundone\nredone\n"),
        "{loaded}"
    );
}

#[test]
fn repl_v6_redo_survives_inspection_and_clears_on_a_new_change() {
    let out = repl(
        &[],
        "x: u32; :set x 5; :undo; :show x; :items; :store; :state; :limits; :limits steps 9; \
         :opt on; :engine emu; :zero-burn; :redo; :store; :redo; :undo; :set x 7; :redo; \
         :undo; x; :redo; :undo; fn main() { x += 1 }; :redo; :redo extra; :redo",
    );
    assert!(
        out.contains("zero-burn ok\nredone\nx = 5 (0x00000005)\nerror: nothing to redo\n"),
        "{out}"
    );
    assert!(
        out.ends_with(
            "undone\nx = 7 (0x00000007)\nerror: nothing to redo\n\
             undone\n0\nredone\nundone\ndefined main\nerror: nothing to redo\n\
             error: :redo takes no argument\nerror: nothing to redo\n"
        ),
        "{out}"
    );
    json(
        &repl(
            &["--json"],
            "x: u32; :set x 5; :redo; :undo; :zero-burn; :redo; :redo 1",
        ),
        "assert r[3]['ok'] is False and r[3]['error']=='nothing to redo' and r[3]['kind']=='redo'\n\
         assert r[4]['kind']=='undo' and r[4]['store']['vars']['x']==0\n\
         assert r[6]['ok'] is True and r[6]['kind']=='redo' and r[6]['text']=='redone\\n'\n\
         assert r[6]['store']['vars']['x']==5\n\
         assert r[7]['ok'] is False and r[7]['error']==':redo takes no argument' and r[7]['kind']=='redo'",
    );
}

#[test]
fn repl_v6_limits_prints_sets_and_validates() {
    let out = repl(
        &["--engine", "emu", "--opt"],
        ":limits; :limits fuel 0x10; :limits budget 7; :limits steps 0X40; :limits; \
         :limits fuel 0; :limits budget -1; :limits steps x; :limits fuel 4294967296; \
         :limits steps 18446744073709551616; :limits steps 0; :limits gas 3; :limits fuel; \
         :limits fuel 1 2; :limits fuel 4294967295; :limits steps 18446744073709551615; :undo",
    );
    assert_eq!(
        out,
        "fuel = 4\nbudget = 0\nsteps = 1000000\nengine = emu\nopt = on\n\
         fuel = 16\nbudget = 7\nsteps = 64\n\
         fuel = 16\nbudget = 7\nsteps = 64\nengine = emu\nopt = on\n\
         error: :limits fuel must be in 1..=4294967295, not `0`\n\
         error: :limits budget must be in 0..=4294967295, not `-1`\n\
         error: :limits steps must be in 1..=18446744073709551615, not `x`\n\
         error: :limits fuel must be in 1..=4294967295, not `4294967296`\n\
         error: :limits steps must be in 1..=18446744073709551615, not `18446744073709551616`\n\
         error: :limits steps must be in 1..=18446744073709551615, not `0`\n\
         error: unknown limit `gas`: expected fuel, budget, or steps\n\
         error: :limits takes no arguments, or KEY VALUE (fuel, budget, or steps)\n\
         error: :limits takes no arguments, or KEY VALUE (fuel, budget, or steps)\n\
         fuel = 4294967295\nsteps = 18446744073709551615\nerror: nothing to undo\n"
    );
    json(
        &repl(
            &["--json"],
            ":limits; :limits budget 0x20; :limits steps 12; :limits fuel 0; :limits gas 1",
        ),
        "a,b,c,d,e=r[1:]\n\
         assert all(j['kind']=='limits' for j in r[1:])\n\
         assert (a['fuel'],a['budget'],a['steps'],a['engine'],a['opt'])==(r[0]['fuel'],r[0]['budget'],1000000,'mir',False)\n\
         assert a['text']=='fuel = 4\\nbudget = 0\\nsteps = 1000000\\nengine = mir\\nopt = off\\n'\n\
         assert b['ok'] is True and b['budget']==32 and b['text']=='budget = 32\\n'\n\
         assert (c['fuel'],c['budget'],c['steps'],c['engine'],c['opt'])==(4,32,12,'mir',False)\n\
         assert d['ok'] is False and 'must be in 1..=4294967295' in d['error']\n\
         assert e['ok'] is False and e['error']=='unknown limit `gas`: expected fuel, budget, or steps'",
    );
}

#[test]
fn repl_v6_limits_unblock_a_stopped_loop_without_a_restart() {
    let mir = repl(
        &[],
        &format!(
            "{LOOP}; :run; :roundtrip; :limits budget 1000; :run; :roundtrip; :back; :store; \
             :limits fuel 1; :limits budget 3; :run; :run x += 1; :back; :store"
        ),
    );
    let lines: Vec<&str> = mir.lines().collect();
    assert_eq!(
        lines[2..5],
        [
            "error: stop SFuel: the store is unchanged",
            "error: roundtrip: the forward run failed: stop SFuel",
            "budget = 1000"
        ],
        "{mir}"
    );
    assert_eq!(lines[5], "x: 0 -> 50 (0x00000032)", "{mir}");
    assert!(lines[6].starts_with("roundtrip PASS (mir, "), "{mir}");
    assert!(
        mir.ends_with(
            "x: 50 -> 0 (0x00000000)\nx = 0 (0x00000000)\nfuel = 1\nbudget = 3\n\
             error: stop SFuel: the store is unchanged\nx: 0 -> 1 (0x00000001)\n\
             x: 1 -> 0 (0x00000000)\nx = 0 (0x00000000)\n"
        ),
        "{mir}"
    );
    let trace = repl(
        &[],
        &format!("{LOOP}; :trace; :rtrace; :limits budget 0x400; :trace; :set x 50; :rtrace"),
    );
    assert_eq!(trace.matches("stop SFuel\n").count(), 2, "{trace}");
    assert!(
        trace.contains("budget = 1024\ntrace (mir, forward)\n"),
        "{trace}"
    );
    assert!(trace.contains("\nx: 0 -> 50 (0x00000032)\n"), "{trace}");
    assert!(trace.ends_with("\nx: 50 -> 0 (0x00000000)\n"), "{trace}");
    let emu = repl(
        &["--engine", "emu", "--steps", "4"],
        &format!(
            "{LOOP}; :run; :roundtrip; :fuzz 2; :limits steps 0x10000; :run; :roundtrip; \
             :back; :fuzz 2; :limits steps 4; :run; :store"
        ),
    );
    assert!(
        emu.contains(
            "error: limit 4 steps: the store is unchanged\n\
             error: roundtrip: the forward run failed: limit 4 steps\n\
             FAIL seed=5928218432269189121 iterations=2 checked=1 skipped_requires=0 engine=emu max_steps=4 "
        ),
        "{emu}"
    );
    assert!(
        emu.contains("steps = 65536\nx: 0 -> 50 (0x00000032)\nroundtrip PASS (emu, "),
        "{emu}"
    );
    assert!(
        emu.contains(
            "x: 50 -> 0 (0x00000000)\n\
             PASS seed=5928218432269189121 iterations=2 checked=2 skipped_requires=0 engine=emu max_steps=65536 "
        ),
        "{emu}"
    );
    assert!(
        emu.ends_with(
            "steps = 4\nerror: limit 4 steps: the store is unchanged\nx = 0 (0x00000000)\n"
        ),
        "{emu}"
    );
}

#[test]
fn repl_v6_zero_burn_reports_main_called_and_uncalled_procedures() {
    let out = repl(
        &[],
        ":zero-burn; a: u32; b: u32; fn main() { b += a }; :set a 3; :zero-burn; \
         fn h() { burn a }; :zero-burn; fn p(x: &mut u32) { burn x; burn x }; :zero-burn; \
         fn main() { b += a; burn a; call h() }; :zero-burn; :opt on; :zero-burn; :opt off; \
         :drop p; :zero-burn; :zero-burn extra; :store; :undo; :undo; :undo; :undo; :zero-burn",
    );
    assert_eq!(
        out,
        "zero-burn ok\ndefined a\ndefined b\ndefined main\na = 3 (0x00000003)\nzero-burn ok\n\
         defined h\nzero-burn failed: 1 burn/unburn in `h`\n\
         defined p\nzero-burn failed: 3 burns/unburns in `h`, `p`\n\
         defined main\nzero-burn failed: 4 burns/unburns in `main`, `h`, `p`\n\
         opt is on\nzero-burn failed: 4 burns/unburns in `main`, `h`, `p`\nopt is off\n\
         dropped p\nzero-burn failed: 2 burns/unburns in `main`, `h`\n\
         error: :zero-burn takes no argument\n\
         a = 3 (0x00000003)\nb = 0 (0x00000000)\n\
         undone\nundone\nundone\nundone\nzero-burn ok\n"
    );
    json(
        &repl(
            &["--json"],
            "a: u32; :set a 2; :zero-burn; fn main() { burn a }; :zero-burn; \
             fn p(x: &mut u32) { burn x }; :zero-burn; :opt on; :zero-burn; :drop p; \
             :drop main; :zero-burn; :zero-burn now; :redo",
        ),
        "z=[j for j in r if j.get('kind')=='zero-burn']\n\
         assert all(j['store']['vars']=={'a':2} for j in z)\n\
         assert [(j['ok'],j.get('passed'),j.get('burns'),j.get('procs')) for j in z]==[\
         (True,True,0,[]),(True,False,1,['main']),(True,False,2,['main','p']),\
         (True,False,2,['main','p']),(True,True,0,[]),(False,None,None,None)]\n\
         assert z[0]['text']=='zero-burn ok\\n' and z[2]['text']=='zero-burn failed: 2 burns/unburns in `main`, `p`\\n'\n\
         assert z[5]['error']==':zero-burn takes no argument'\n\
         assert r[-1]['error']=='nothing to redo'",
    );
}

#[test]
fn repl_v6_quit_escapes_an_unclosed_delimiter_on_piped_stdin() {
    for (opener, quit) in [
        ("fn f(x: u32", ":quit"),
        ("a: [u32; 2", ":q"),
        ("fn g() {", ":quit"),
        ("fn g() {\n  x += (1", "  :q  "),
    ] {
        let out = piped(&format!("x: u32\n{opener}\n{quit}\n:store\nx: u8\n"));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert_eq!(lines[0], "defined x", "{out}");
        assert!(lines[1].starts_with("error: R-SYN-001 syntax: "), "{out}");
        assert_eq!(lines[2], "bye", "{out}");
        let flag = repl(&[], &format!("x: u32\n{opener}\n{quit}\n:store"));
        assert_eq!(flag.lines().count(), 3, "{flag}");
        assert!(flag.ends_with("\nbye\n"), "{flag}");
    }
    let kept = piped("x: u32\nfn main() {\n  x += 1\n}\n:items\n:run\nfn g(\n) {\n}\n:q\n:store\n");
    assert_eq!(
        kept,
        "defined x\ndefined main\ndeclarations:\n  x: u32\nitems:\n  fn main() {\n\
         x: 0 -> 1 (0x00000001)\ndefined g\nbye\n"
    );
    let eof = piped("x: u32\nfn f(x: u32\n:store\n");
    assert!(eof.starts_with("defined x\nerror: "), "{eof}");
    assert!(!eof.contains("bye"), "{eof}");
    let deep = repl(&[], &"(\n:q\n".repeat(25_000));
    assert_eq!(deep.lines().count(), 2, "{deep}");
    assert!(deep.starts_with("error: "), "{deep}");
    assert!(deep.ends_with("\nbye\n"), "{deep}");
}

#[test]
fn repl_v6_quit_escapes_an_unclosed_delimiter_on_a_terminal() {
    let out = Command::new("python3")
        .args(["-I", "-c", PTY, env!("CARGO_BIN_EXE_recant")])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn repl_v6_help_lists_the_new_commands() {
    let help = repl(&[], ":help");
    for line in [
        "  :redo                redo the last :undo",
        "  :limits [fuel|budget|steps N]\n",
        "  :zero-burn           check that the session",
        "  :undo                undo the last definition, :drop, :set, :run, :back, :load, :zero\n",
        "  :lint                run recant lint on the session\n",
        "  :opt [on|off]",
        "  :engine [mir|emu]",
        "  :show NAME",
        "  :fuzz [N [SEED]]",
        "  :quit | :q           leave\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
