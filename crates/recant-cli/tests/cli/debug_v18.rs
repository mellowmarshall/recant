#![doc = "`recant debug` v18 (#1895): `return`/`rreturn` navigation and `returns [PROC]` trace audit, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const WORK: &str = "edition \"2027\"
x: u32
y: u32
fn leaf() {
  x += 3;
}
fn helper() {
  call leaf();
  y += 2;
}
fn quiet() {
  x <=> y;
}
fn main() {
  call helper();
  uncall helper();
  x += 1;
}
";

const FLAGS: &[&str] = &["--store", "5,0"];

const EARLY_STOP: &str = "x\nprocedure main\n x += 1;\n burn x\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v18.rc", source);
    let r = recant(
        &[
            vec![
                "debug",
                file.path().to_str().unwrap(),
                "--commands",
                commands,
            ],
            flags.to_vec(),
        ]
        .concat(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

fn typed(source: &str, flags: &[&str], lines: &str) -> String {
    let file = Temp::with("debug-v18.rc", source);
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap()])
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    shown
}

fn counts(shown: &str, wanted: &[(&str, usize)]) {
    for (needle, count) in wanted {
        assert_eq!(shown.matches(needle).count(), *count, "{needle}: {shown}");
    }
}

#[test]
fn debug_return_and_rreturn_navigate_forward_and_backward() {
    script(
        WORK,
        FLAGS,
        "return; RETURN; Return; return; return; return; rreturn; RRETURN; Rreturn; rreturn; rreturn; rreturn; rreturn",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:7]] == [4, 6, 11, 12, 14, 14]
assert [j['hit'] for j in r[1:7]] == ['return', 'return', 'return', 'return', 'return', None]
assert [j['last']['op'] for j in r[1:6]] == ['return'] * 5
assert [j['last']['proc'] for j in r[1:6]] == ['leaf', 'helper', 'leaf', 'helper', 'main']
assert [j['last']['dir'] for j in r[1:6]] == ['forward', 'forward', 'backward', 'backward', 'forward']
assert r[1]['vars'] == {'x': 8, 'y': 0}
assert r[2]['vars'] == {'x': 8, 'y': 2}
assert r[3]['vars'] == {'x': 5, 'y': 0}
assert r[4]['vars'] == {'x': 5, 'y': 0}
assert r[5]['vars'] == {'x': 6, 'y': 0} and r[5]['phase'] == 'completed'
assert r[6]['phase'] == 'completed'
assert [j['step'] for j in r[7:14]] == [13, 11, 10, 5, 3, 0, 0]
assert [j['hit'] for j in r[7:14]] == ['return', 'return', 'return', 'return', 'return', None, None]
assert r[7]['vars'] == {'x': 6, 'y': 0}
assert r[8]['vars'] == {'x': 5, 'y': 0}
assert r[9]['vars'] == {'x': 5, 'y': 0}
assert r[10]['vars'] == {'x': 8, 'y': 2}
assert r[11]['vars'] == {'x': 8, 'y': 0}
assert r[12]['vars'] == {'x': 5, 'y': 0} and r[12]['phase'] == 'entry'
assert all('audit' not in j for j in r[1:])
"#,
    );
}

#[test]
fn debug_return_precedence_prev_displays_and_empty_repeat() {
    script(
        WORK,
        FLAGS,
        "break helper; display x; return; return; return; rreturn; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[3]['step'] == 1 and r[3]['hit'] == 'breakpoint 1'
assert r[3]['displays'][0]['value'] == 'x = 5 (0x00000005)'
assert r[4]['step'] == 4 and r[4]['hit'] == 'return'
assert r[4]['displays'][0]['value'] == 'x = 8 (0x00000008)'
assert r[5]['step'] == 6 and r[5]['hit'] == 'return'
assert r[5]['displays'][0]['value'] == 'x = 8 (0x00000008)'
assert r[6]['step'] == 5 and r[6]['hit'] == 'breakpoint 1, return'
assert r[7]['step'] == 6
"#,
    );
    script(
        WORK,
        FLAGS,
        "watch y; return; return; return",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[2]['step'] == 4 and r[2]['hit'] == 'return'
assert r[3]['step'] == 5 and r[3]['hit'] == 'watch y'
assert r[4]['step'] == 6 and r[4]['hit'] == 'return'
"#,
    );
    let nav = typed(WORK, FLAGS, "return\n\n\nrreturn\n\nquit\n");
    counts(
        &nav,
        &[
            ("step 4 / 14 running", 1),
            ("step 6 / 14 running", 1),
            ("step 11 / 14 running", 1),
            ("step 10 / 14 running", 1),
            ("step 5 / 14 running", 1),
            ("hit return\n", 5),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let audits = typed(WORK, FLAGS, "returns\n\nreturns helper\n\nquit\n");
    counts(
        &audits,
        &[
            ("returns (5):\n", 1),
            ("returns in helper (2):\n", 1),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_returns_audits_all_or_one_proc_with_exact_locations_opt_and_zero_returns() {
    script(
        WORK,
        FLAGS,
        "return; returns; RETURNS; returns leaf; returns helper; returns main; returns quiet; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
path = r[0]['backtrace'][0]['file']
assert path.endswith('-debug.rc'), path
locs = [f'{path}:4:4', f'{path}:7:4', f'{path}:4:4', f'{path}:7:4', f'{path}:14:4']
for idx in (2, 3):
  a = r[idx]['audit']
  assert r[idx]['step'] == 4
  assert a['command'] == 'returns' and a['target'] is None and a['count'] == 5
  assert [e['step'] for e in a['events']] == [4, 6, 11, 12, 14]
  assert [e['proc'] for e in a['events']] == ['leaf', 'helper', 'leaf', 'helper', 'main']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward', 'backward', 'backward', 'forward']
  assert [e['op'] for e in a['events']] == ['return'] * 5
  assert [e['location'] for e in a['events']] == locs
  assert [e['deltas'] for e in a['events']] == [[]] * 5
assert r[4]['audit']['target'] == 'leaf' and [e['step'] for e in r[4]['audit']['events']] == [4, 11]
assert r[5]['audit']['target'] == 'helper' and [e['step'] for e in r[5]['audit']['events']] == [6, 12]
assert r[6]['audit']['target'] == 'main' and [e['step'] for e in r[6]['audit']['events']] == [14]
assert r[7]['audit'] == {'command': 'returns', 'target': 'quiet', 'count': 0, 'events': []}
assert r[7]['output'] == 'no returns in quiet\n'
assert r[8]['step'] == 0
"#,
    );
    script(
        WORK,
        &["--opt", "--store", "5,0"],
        "returns; returns main",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['audit']['count'] >= 1
assert all(e['location'] is None for e in r[1]['audit']['events'])
assert 'source unavailable' in r[1]['output']
assert r[2]['audit']['target'] == 'main' and r[2]['audit']['count'] == 1
assert r[2]['audit']['events'][0]['location'] is None
"#,
    );
    script(
        EARLY_STOP,
        &["--backward", "--store", "5"],
        "returns; returns main; return; rreturn",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['audit'] == {'command': 'returns', 'target': None, 'count': 0, 'events': []}
assert r[1]['output'] == 'no returns\n'
assert r[2]['audit'] == {'command': 'returns', 'target': 'main', 'count': 0, 'events': []}
assert r[2]['output'] == 'no returns in main\n'
assert r[3]['step'] == 1 and r[3]['hit'] is None and r[3]['stop'] == 'SHorizon'
assert r[4]['step'] == 0 and r[4]['hit'] is None
"#,
    );
    let file = Temp::with("debug-v18-loc.rc", WORK);
    let path = file.path().to_str().unwrap();
    let r = recant(&[
        "debug",
        path,
        "--commands",
        "returns; returns helper; returns quiet",
        "--store",
        "5,0",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s4 = format!("  step 4: leaf forward return {path}:4:4\n");
    let s6 = format!("  step 6: helper forward return {path}:7:4\n");
    let s11 = format!("  step 11: leaf backward return {path}:4:4\n");
    let s12 = format!("  step 12: helper backward return {path}:7:4\n");
    let s14 = format!("  step 14: main forward return {path}:14:4\n");
    counts(
        &r.out,
        &[
            ("returns (5):\n", 1),
            (&s4, 1),
            (&s6, 2),
            (&s11, 1),
            (&s12, 2),
            (&s14, 1),
            ("returns in helper (2):\n", 1),
            ("no returns in quiet\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_v18_rejects_bad_arguments_and_updates_help() {
    script(
        WORK,
        FLAGS,
        "return; return 1; rreturn 2; returns main helper; returns ghost; returns HELPER; RETURNS helper; help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step'] == 4
for idx in (2, 3):
  assert not r[idx]['ok'] and r[idx]['error'] == 'too many arguments' and r[idx]['step'] == 4
assert not r[4]['ok'] and r[4]['error'] == 'expected at most one procedure' and r[4]['step'] == 4
assert not r[5]['ok'] and r[5]['error'] == 'unknown procedure `ghost`' and r[5]['step'] == 4
assert not r[6]['ok'] and r[6]['error'] == 'unknown procedure `HELPER`' and r[6]['step'] == 4
assert r[7]['ok'] and r[7]['step'] == 4 and r[7]['audit']['target'] == 'helper'
assert [e['step'] for e in r[7]['audit']['events']] == [6, 12]
for j in r[8:10]:
  assert j['ok'] and j['step'] == 4 and 'audit' not in j
  assert 'return, rreturn: run to the next or previous procedure return step (hit return).' in j['output']
  assert 'returns [PROC]: list every return step of the trace, or only those in PROC,' in j['output']
"#,
    );
    let added = "return, rreturn: run to the next or previous procedure return step (hit return).\nThey repeat on empty input, and a breakpoint or watch stops them first.\nreturns [PROC]: list every return step of the trace, or only those in PROC,\nwithout moving the cursor, changing prev, or repeating on empty input.\n";
    let shown = human(EARLY_STOP, &["--backward", "--store", "5"], "help");
    assert!(shown.ends_with(added), "{shown}");
}
