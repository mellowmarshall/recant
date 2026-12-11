#![doc = "`recant debug` v15 (#1830): `update`/`rupdate` navigation and the `updates [PROC]` trace audit, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

#[doc = "13 steps with STORE: updates at 2 (`bump` forward `update Add`, line 3), 3 (`bump` forward `update Xor`, line 4), 5 (`main` forward `update Sub`, line 9), 10 (`bump` backward `update Xor`, line 4), and 11 (`bump` backward `update Sub`, line 3)."]
const WORK: &str = "x y\nprocedure bump\n x += 5;\n y ^= 3\nprocedure quiet\n x <=> y\nprocedure main\n call bump;\n x -= 1;\n call quiet;\n uncall bump\n";

const STORE: &[&str] = &["--store", "10,20"];

#[doc = "2 steps without any update event."]
const NO_UPDATES: &str = "x y\nprocedure main\n x <=> y\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v15.rc", source);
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
    let file = Temp::with("debug-v15.rc", source);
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
fn debug_update_and_rupdate_navigate_forward_and_backward() {
    script(
        WORK,
        STORE,
        "update; UPDATE; Update; update; update; update; update; rupdate; RUPDATE; Rupdate; rupdate; rupdate; rupdate; rupdate",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:8]] == [2, 3, 5, 10, 11, 13, 13]
assert [j['hit'] for j in r[1:8]] == ['update'] * 5 + [None, None]
assert [j['last']['op'] for j in r[1:6]] == ['update Add', 'update Xor', 'update Sub', 'update Xor', 'update Sub']
assert [j['last']['proc'] for j in r[1:6]] == ['bump', 'bump', 'main', 'bump', 'bump']
assert [j['last']['dir'] for j in r[1:6]] == ['forward', 'forward', 'forward', 'backward', 'backward']
assert [j['phase'] for j in r[5:8]] == ['running', 'completed', 'completed']
assert r[1]['vars'] == {'x': 15, 'y': 20}
assert r[2]['vars'] == {'x': 15, 'y': 23}
assert r[3]['vars'] == {'x': 14, 'y': 23}
assert r[4]['vars'] == {'x': 23, 'y': 13}
assert r[5]['vars'] == {'x': 18, 'y': 13}
assert [j['step'] for j in r[8:15]] == [10, 9, 4, 2, 1, 0, 0]
assert [j['hit'] for j in r[8:15]] == ['update'] * 5 + [None, None]
assert r[8]['vars'] == {'x': 23, 'y': 13}
assert r[9]['vars'] == {'x': 23, 'y': 14}
assert r[10]['vars'] == {'x': 15, 'y': 23}
assert r[11]['vars'] == {'x': 15, 'y': 20}
assert r[12]['vars'] == {'x': 10, 'y': 20}
assert r[13]['phase'] == 'entry' and r[13]['vars'] == {'x': 10, 'y': 20}
assert all('audit' not in j for j in r[1:])
"#,
    );
    let shown = human(WORK, STORE, "update; UPDATE; rupdate");
    counts(
        &shown,
        &[
            ("step 2 / 13 running", 2),
            ("step 3 / 13 running", 1),
            ("hit update\n", 3),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_update_respects_breakpoints_watches_and_prev() {
    script(
        WORK,
        STORE,
        "break bump; update; watch y; update; update; goto prev; clear all; break 9; watch x; update; goto prev; clear all; goto 13; watch y; rupdate; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[2]['step'] == 1 and r[2]['hit'] == 'breakpoint 1'
assert r[4]['step'] == 2 and r[4]['hit'] == 'update'
assert r[5]['step'] == 3 and r[5]['hit'] == 'watch y, update'
assert r[6]['step'] == 2
assert r[10]['step'] == 3 and r[10]['hit'] == 'update'
assert r[11]['step'] == 2
assert r[15]['step'] == 10 and r[15]['hit'] == 'update'
assert r[16]['step'] == 13
"#,
    );
    script(
        WORK,
        STORE,
        "goto 3; break 9; watch x; update; rupdate; rupdate",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[4]['step'] == 5 and r[4]['hit'] == 'breakpoint 1, watch x, update'
assert r[5]['step'] == 4 and r[5]['hit'] == 'breakpoint 1, watch x, update'
assert r[6]['step'] == 2 and r[6]['hit'] == 'update'
"#,
    );
}

#[test]
fn debug_update_repeats_on_empty_input_and_updates_does_not() {
    let nav = typed(WORK, STORE, "update\n\n\nrupdate\n\nquit\n");
    counts(
        &nav,
        &[
            ("step 2 / 13 running", 2),
            ("step 3 / 13 running", 1),
            ("step 5 / 13 running", 1),
            ("step 4 / 13 running", 1),
            ("hit update\n", 5),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let audit = typed(WORK, STORE, "updates\n\nupdates main\n\nquit\n");
    counts(
        &audit,
        &[
            ("updates (5):\n", 1),
            ("updates in main (1):\n", 1),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_updates_audits_all_or_one_proc_with_exact_locations_and_deltas() {
    script(
        WORK,
        STORE,
        "update; updates; UPDATES; updates bump; updates main; updates quiet; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
path = r[0]['backtrace'][0]['file']
assert path.endswith('-debug.rc'), path
locs = [f'{path}:{line}:2' for line in (3, 4, 9, 4, 3)]
for idx in (2, 3):
  a = r[idx]['audit']
  assert r[idx]['step'] == 2
  assert a['command'] == 'updates' and a['target'] is None and a['count'] == 5
  assert [e['step'] for e in a['events']] == [2, 3, 5, 10, 11]
  assert [e['proc'] for e in a['events']] == ['bump', 'bump', 'main', 'bump', 'bump']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward', 'forward', 'backward', 'backward']
  assert [e['op'] for e in a['events']] == ['update Add', 'update Xor', 'update Sub', 'update Xor', 'update Sub']
  assert [e['location'] for e in a['events']] == locs
  assert a['events'][0]['deltas'] == [{'target': 'x', 'before': 10, 'after': 15}]
  assert a['events'][2]['deltas'] == [{'target': 'x', 'before': 15, 'after': 14}]
  assert a['events'][4]['deltas'] == [{'target': 'x', 'before': 23, 'after': 18}]
b = r[4]['audit']
assert b['target'] == 'bump' and b['count'] == 4
assert [e['step'] for e in b['events']] == [2, 3, 10, 11]
assert [e['location'] for e in b['events']] == [locs[0], locs[1], locs[3], locs[4]]
m = r[5]['audit']
assert m['target'] == 'main' and m['count'] == 1
assert [e['step'] for e in m['events']] == [5]
assert [e['location'] for e in m['events']] == [locs[2]]
q = r[6]['audit']
assert q == {'command': 'updates', 'target': 'quiet', 'count': 0, 'events': []}
assert r[6]['output'] == 'no updates in quiet\n'
assert r[7]['step'] == 0
"#,
    );
    script(
        NO_UPDATES,
        &["--store", "3,4"],
        "updates; updates main; update; rupdate",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['audit'] == {'command': 'updates', 'target': None, 'count': 0, 'events': []}
assert r[1]['output'] == 'no updates\n'
assert r[2]['audit'] == {'command': 'updates', 'target': 'main', 'count': 0, 'events': []}
assert r[2]['output'] == 'no updates in main\n'
assert [j['step'] for j in r[3:]] == [2, 0]
assert [j['hit'] for j in r[3:]] == [None, None]
"#,
    );
    let file = Temp::with("debug-v15-loc.rc", WORK);
    let path = file.path().to_str().unwrap();
    let r = recant(&[
        "debug",
        path,
        "--commands",
        "updates; updates main; updates quiet",
        "--store",
        "10,20",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s2 = format!("  step 2: bump forward update Add {path}:3:2\n");
    let s3 = format!("  step 3: bump forward update Xor {path}:4:2\n");
    let s5 = format!("  step 5: main forward update Sub {path}:9:2\n");
    let s10 = format!("  step 10: bump backward update Xor {path}:4:2\n");
    let s11 = format!("  step 11: bump backward update Sub {path}:3:2\n");
    counts(
        &r.out,
        &[
            ("updates (5):\n", 1),
            (&s2, 1),
            (&s3, 1),
            (&s5, 2),
            (&s10, 1),
            (&s11, 1),
            ("updates in main (1):\n", 1),
            ("no updates in quiet\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_v15_rejects_bad_arguments_and_updates_help() {
    script(
        WORK,
        STORE,
        "update; update 1; rupdate 2; updates main bump; updates ghost; help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step'] == 2
assert not r[2]['ok'] and r[2]['error'] == 'too many arguments' and r[2]['step'] == 2
assert not r[3]['ok'] and r[3]['error'] == 'too many arguments' and r[3]['step'] == 2
assert not r[4]['ok'] and r[4]['error'] == 'expected at most one procedure' and r[4]['step'] == 2
assert not r[5]['ok'] and r[5]['error'] == 'unknown procedure `ghost`' and r[5]['step'] == 2
for j in r[6:8]:
  assert j['ok'] and j['step'] == 2 and 'audit' not in j
  assert 'update, rupdate: run to the next or previous update step (hit update).' in j['output']
  assert 'updates [PROC]: list every update step of the trace, or only those in PROC,' in j['output']
"#,
    );
    let added = "update, rupdate: run to the next or previous update step (hit update). They\nrepeat on empty input, and a breakpoint or watch stops them first.\nupdates [PROC]: list every update step of the trace, or only those in PROC,\nwithout moving the cursor, changing prev, or repeating on empty input.\n";
    let shown = human(NO_UPDATES, &["--store", "3,4"], "help");
    assert!(shown.ends_with(added), "{shown}");
}
