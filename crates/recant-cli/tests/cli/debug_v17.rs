#![doc = "`recant debug` v17 (#1886): `in`/`rin`, `out`/`rout` I/O navigation and `ins`/`outs [PROC]` trace audits, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const WORK: &str = "edition \"2027\"
x: u32
y: u32
fn helper() {
  x += 2;
  burn x;
  in_exch x;
  out_commit x;
}
fn quiet() {
  x <=> y;
}
fn main() {
  in_exch y;
  out_commit y;
  call helper();
  call quiet();
}
";

const FLAGS: &[&str] = &["--store", "5,0", "--input", "9,14"];

const NO_IO: &str = "x y\nprocedure main\n x += 1;\n burn x;\n x <=> y\n";

const UN_IN: &str = "x y\nprocedure main\n x += 1;\n in_exch y\n";

const UN_OUT: &str = "x\nprocedure main\n x += 1;\n out_commit x\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v17.rc", source);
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
    let file = Temp::with("debug-v17.rc", source);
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
fn debug_in_rin_out_and_rout_navigate_forward_and_backward() {
    script(
        WORK,
        FLAGS,
        "in; IN; In; in; rin; RIN; Rin; rin",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:5]] == [1, 6, 12, 12]
assert [j['hit'] for j in r[1:5]] == ['in', 'in', None, None]
assert [j['last']['op'] for j in r[1:3]] == ['flag InExch', 'flag InExch']
assert [j['last']['proc'] for j in r[1:3]] == ['main', 'helper']
assert [j['last']['dir'] for j in r[1:3]] == ['forward', 'forward']
assert r[1]['vars'] == {'x': 5, 'y': 9}
assert r[2]['vars'] == {'x': 14, 'y': 9}
assert r[3]['phase'] == 'completed' and r[4]['phase'] == 'completed'
assert [j['step'] for j in r[5:9]] == [5, 0, 0, 0]
assert [j['hit'] for j in r[5:9]] == ['in', 'in', None, None]
assert r[5]['vars'] == {'x': 0, 'y': 9}
assert r[6]['vars'] == {'x': 5, 'y': 0} and r[6]['phase'] == 'entry'
assert all('audit' not in j for j in r[1:])
"#,
    );
    script(
        WORK,
        FLAGS,
        "out; OUT; Out; out; rout; ROUT; Rout; rout",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:5]] == [2, 7, 12, 12]
assert [j['hit'] for j in r[1:5]] == ['out', 'out', None, None]
assert [j['last']['op'] for j in r[1:3]] == ['flag OutCommit', 'flag OutCommit']
assert [j['last']['proc'] for j in r[1:3]] == ['main', 'helper']
assert [j['last']['dir'] for j in r[1:3]] == ['forward', 'forward']
assert r[1]['vars'] == {'x': 5, 'y': 9}
assert r[2]['vars'] == {'x': 14, 'y': 9}
assert r[3]['phase'] == 'completed' and r[4]['phase'] == 'completed'
assert [j['step'] for j in r[5:9]] == [6, 1, 0, 0]
assert [j['hit'] for j in r[5:9]] == ['out', 'out', None, None]
assert r[5]['vars'] == {'x': 14, 'y': 9}
assert r[6]['vars'] == {'x': 5, 'y': 9}
assert r[7]['vars'] == {'x': 5, 'y': 0} and r[7]['phase'] == 'entry'
assert all('audit' not in j for j in r[1:])
"#,
    );
}

#[test]
fn debug_in_and_out_match_backward_unin_and_unout_separately() {
    script(
        UN_IN,
        &["--backward", "--store", "1,2"],
        "in; ins; ins main; outs; outs main; restart; out",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['step'] == 1 and r[1]['hit'] == 'in'
assert r[1]['last']['op'] == 'flag UnInExch' and r[1]['stop'] == 'SHorizon'
for idx, target in ((2, None), (3, 'main')):
  a = r[idx]['audit']
  assert a['command'] == 'ins' and a['target'] == target and a['count'] == 1
  assert a['events'][0]['op'] == 'flag UnInExch' and a['events'][0]['step'] == 1
assert r[4]['audit'] == {'command': 'outs', 'target': None, 'count': 0, 'events': []}
assert r[4]['output'] == 'no outs\n'
assert r[5]['audit'] == {'command': 'outs', 'target': 'main', 'count': 0, 'events': []}
assert r[5]['output'] == 'no outs in main\n'
assert r[6]['step'] == 0 and r[7]['step'] == 1 and r[7]['hit'] is None and r[7]['stop'] == 'SHorizon'
"#,
    );
    script(
        UN_OUT,
        &["--backward", "--store", "3"],
        "out; outs; outs main; ins; ins main; restart; in",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['step'] == 1 and r[1]['hit'] == 'out'
assert r[1]['last']['op'] == 'flag UnOutCommit' and r[1]['stop'] == 'SHorizon'
for idx, target in ((2, None), (3, 'main')):
  a = r[idx]['audit']
  assert a['command'] == 'outs' and a['target'] == target and a['count'] == 1
  assert a['events'][0]['op'] == 'flag UnOutCommit' and a['events'][0]['step'] == 1
assert r[4]['audit'] == {'command': 'ins', 'target': None, 'count': 0, 'events': []}
assert r[4]['output'] == 'no ins\n'
assert r[5]['audit'] == {'command': 'ins', 'target': 'main', 'count': 0, 'events': []}
assert r[5]['output'] == 'no ins in main\n'
assert r[6]['step'] == 0 and r[7]['step'] == 1 and r[7]['hit'] is None and r[7]['stop'] == 'SHorizon'
"#,
    );
}

#[test]
fn debug_io_nav_precedence_prev_displays_and_empty_repeat() {
    script(
        WORK,
        FLAGS,
        "break 5; watch x; display x; in; in; rin; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[4]['step'] == 1 and r[4]['hit'] == 'in'
assert r[4]['displays'][0]['value'] == 'x = 5 (0x00000005)'
assert r[5]['step'] == 4 and r[5]['hit'] == 'breakpoint 1, watch x'
assert r[5]['displays'][0]['value'] == 'x = 7 (0x00000007)'
assert r[6]['step'] == 3 and r[6]['hit'] == 'breakpoint 1, watch x'
assert r[7]['step'] == 4
"#,
    );
    script(
        WORK,
        FLAGS,
        "break 7; watch x; in; in; in; in; rin",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[3]['step'] == 1 and r[3]['hit'] == 'in'
assert r[4]['step'] == 4 and r[4]['hit'] == 'watch x'
assert r[5]['step'] == 5 and r[5]['hit'] == 'watch x'
assert r[6]['step'] == 6 and r[6]['hit'] == 'breakpoint 1, watch x, in'
assert r[7]['step'] == 5 and r[7]['hit'] == 'breakpoint 1, watch x, in'
"#,
    );
    script(
        WORK,
        FLAGS,
        "break 8; out; out; rout",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[2]['step'] == 2 and r[2]['hit'] == 'out'
assert r[3]['step'] == 7 and r[3]['hit'] == 'breakpoint 1, out'
assert r[4]['step'] == 6 and r[4]['hit'] == 'breakpoint 1, out'
"#,
    );
    let in_nav = typed(WORK, FLAGS, "in\n\nrin\n\nquit\n");
    counts(
        &in_nav,
        &[
            ("step 1 / 12 running", 1),
            ("step 6 / 12 running", 1),
            ("step 5 / 12 running", 1),
            ("hit in\n", 4),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let out_nav = typed(WORK, FLAGS, "out\n\nrout\n\nquit\n");
    counts(
        &out_nav,
        &[
            ("step 2 / 12 running", 1),
            ("step 7 / 12 running", 1),
            ("step 6 / 12 running", 1),
            ("step 1 / 12 running", 1),
            ("hit out\n", 4),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let audits = typed(
        WORK,
        FLAGS,
        "ins\n\nins main\n\nouts\n\nouts helper\n\nquit\n",
    );
    counts(
        &audits,
        &[
            ("ins (2):\n", 1),
            ("ins in main (1):\n", 1),
            ("outs (2):\n", 1),
            ("outs in helper (1):\n", 1),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_ins_and_outs_audit_all_or_one_proc_with_exact_locations_and_deltas() {
    script(
        WORK,
        FLAGS,
        "in; ins; INS; ins helper; ins main; ins quiet; outs; OUTS; outs helper; outs main; outs quiet; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
path = r[0]['backtrace'][0]['file']
assert path.endswith('-debug.rc'), path
in_locs = [f'{path}:14:3', f'{path}:7:3']
out_locs = [f'{path}:15:3', f'{path}:8:3']
for idx in (2, 3):
  a = r[idx]['audit']
  assert r[idx]['step'] == 1
  assert a['command'] == 'ins' and a['target'] is None and a['count'] == 2
  assert [e['step'] for e in a['events']] == [1, 6]
  assert [e['proc'] for e in a['events']] == ['main', 'helper']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward']
  assert [e['op'] for e in a['events']] == ['flag InExch', 'flag InExch']
  assert [e['location'] for e in a['events']] == in_locs
  assert a['events'][0]['deltas'] == [{'target': 'y', 'before': 0, 'after': 9}]
  assert a['events'][1]['deltas'] == [{'target': 'x', 'before': 0, 'after': 14}]
assert r[4]['audit']['target'] == 'helper' and [e['step'] for e in r[4]['audit']['events']] == [6]
assert r[5]['audit']['target'] == 'main' and [e['step'] for e in r[5]['audit']['events']] == [1]
assert r[6]['audit'] == {'command': 'ins', 'target': 'quiet', 'count': 0, 'events': []}
assert r[6]['output'] == 'no ins in quiet\n'
for idx in (7, 8):
  a = r[idx]['audit']
  assert r[idx]['step'] == 1
  assert a['command'] == 'outs' and a['target'] is None and a['count'] == 2
  assert [e['step'] for e in a['events']] == [2, 7]
  assert [e['proc'] for e in a['events']] == ['main', 'helper']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward']
  assert [e['op'] for e in a['events']] == ['flag OutCommit', 'flag OutCommit']
  assert [e['location'] for e in a['events']] == out_locs
  assert [e['deltas'] for e in a['events']] == [[], []]
assert r[9]['audit']['target'] == 'helper' and [e['step'] for e in r[9]['audit']['events']] == [7]
assert r[10]['audit']['target'] == 'main' and [e['step'] for e in r[10]['audit']['events']] == [2]
assert r[11]['audit'] == {'command': 'outs', 'target': 'quiet', 'count': 0, 'events': []}
assert r[11]['output'] == 'no outs in quiet\n'
assert r[12]['step'] == 0
"#,
    );
    script(
        NO_IO,
        &["--store", "3,4"],
        "ins; ins main; outs; outs main; in; rin; out; rout",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['audit'] == {'command': 'ins', 'target': None, 'count': 0, 'events': []}
assert r[1]['output'] == 'no ins\n'
assert r[2]['audit'] == {'command': 'ins', 'target': 'main', 'count': 0, 'events': []}
assert r[2]['output'] == 'no ins in main\n'
assert r[3]['audit'] == {'command': 'outs', 'target': None, 'count': 0, 'events': []}
assert r[3]['output'] == 'no outs\n'
assert r[4]['audit'] == {'command': 'outs', 'target': 'main', 'count': 0, 'events': []}
assert r[4]['output'] == 'no outs in main\n'
assert [j['step'] for j in r[5:]] == [4, 0, 4, 0]
assert [j['hit'] for j in r[5:]] == [None, None, None, None]
"#,
    );
    let file = Temp::with("debug-v17-loc.rc", WORK);
    let path = file.path().to_str().unwrap();
    let r = recant(&[
        "debug",
        path,
        "--commands",
        "ins; ins helper; ins quiet; outs; outs main; outs quiet",
        "--store",
        "5,0",
        "--input",
        "9,14",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s1 = format!("  step 1: main forward flag InExch {path}:14:3\n");
    let s2 = format!("  step 2: main forward flag OutCommit {path}:15:3\n");
    let s6 = format!("  step 6: helper forward flag InExch {path}:7:3\n");
    let s7 = format!("  step 7: helper forward flag OutCommit {path}:8:3\n");
    counts(
        &r.out,
        &[
            ("ins (2):\n", 1),
            (&s1, 1),
            (&s6, 2),
            ("    y: 0 -> 9\n", 1),
            ("    x: 0 -> 14\n", 2),
            ("ins in helper (1):\n", 1),
            ("no ins in quiet\n", 1),
            ("outs (2):\n", 1),
            (&s2, 2),
            (&s7, 1),
            ("outs in main (1):\n", 1),
            ("no outs in quiet\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_v17_rejects_bad_arguments_and_updates_help() {
    script(
        WORK,
        FLAGS,
        "in; in 1; rin 2; out 1; rout 2; ins main helper; outs main helper; ins ghost; outs ghost; help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step'] == 1
for idx in (2, 3, 4, 5):
  assert not r[idx]['ok'] and r[idx]['error'] == 'too many arguments' and r[idx]['step'] == 1
for idx in (6, 7):
  assert not r[idx]['ok'] and r[idx]['error'] == 'expected at most one procedure' and r[idx]['step'] == 1
for idx in (8, 9):
  assert not r[idx]['ok'] and r[idx]['error'] == 'unknown procedure `ghost`' and r[idx]['step'] == 1
for j in r[10:12]:
  assert j['ok'] and j['step'] == 1 and 'audit' not in j
  assert 'in, rin: run to the next or previous input step (hit in).' in j['output']
  assert 'out, rout: run to the next or previous output step (hit out).' in j['output']
  assert 'ins [PROC], outs [PROC]: list input or output steps, or only those in PROC,' in j['output']
"#,
    );
    let added = "in, rin: run to the next or previous input step (hit in).\nout, rout: run to the next or previous output step (hit out). Both pairs repeat\non empty input, and a breakpoint or watch stops them first.\nins [PROC], outs [PROC]: list input or output steps, or only those in PROC,\nwithout moving the cursor, changing prev, or repeating on empty input.\n";
    let shown = human(NO_IO, &["--store", "3,4"], "help");
    assert!(shown.ends_with(added), "{shown}");
}
