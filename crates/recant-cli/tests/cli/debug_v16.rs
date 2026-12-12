#![doc = "`recant debug` v16 (#1880): `horizon`/`rhorizon` navigation and the `horizons [PROC]` trace audit, through the real binary."]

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
}
fn quiet() {
  x <=> y;
}
fn main() {
  in_exch y;
  call helper();
  out_commit y;
  call quiet();
}
";

const FLAGS: &[&str] = &["--store", "5,0", "--input", "9"];

const NO_HORIZONS: &str = "x y\nprocedure main\n x += 1;\n x <=> y\n";

const UNBURN: &str = "x\nprocedure main\n x += 1;\n burn x\n";

const UN_IN: &str = "x y\nprocedure main\n x += 1;\n in_exch y\n";

const UN_OUT: &str = "x\nprocedure main\n x += 1;\n out_commit x\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v16.rc", source);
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
    let file = Temp::with("debug-v16.rc", source);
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
fn debug_horizon_and_rhorizon_navigate_forward_and_backward() {
    script(
        WORK,
        FLAGS,
        "horizon; HORIZON; Horizon; horizon; horizon; rhorizon; RHORIZON; Rhorizon; rhorizon; rhorizon",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:6]] == [1, 4, 6, 10, 10]
assert [j['hit'] for j in r[1:6]] == ['horizon', 'horizon', 'horizon', None, None]
assert [j['last']['op'] for j in r[1:4]] == ['flag InExch', 'flag Burn', 'flag OutCommit']
assert [j['last']['proc'] for j in r[1:4]] == ['main', 'helper', 'main']
assert [j['last']['dir'] for j in r[1:4]] == ['forward', 'forward', 'forward']
assert r[1]['vars'] == {'x': 5, 'y': 9}
assert r[2]['vars'] == {'x': 0, 'y': 9}
assert r[3]['vars'] == {'x': 0, 'y': 9}
assert r[4]['phase'] == 'completed' and r[5]['phase'] == 'completed'
assert [j['step'] for j in r[6:11]] == [5, 3, 0, 0, 0]
assert [j['hit'] for j in r[6:11]] == ['horizon', 'horizon', 'horizon', None, None]
assert r[6]['vars'] == {'x': 0, 'y': 9}
assert r[7]['vars'] == {'x': 7, 'y': 9}
assert r[8]['vars'] == {'x': 5, 'y': 0} and r[8]['phase'] == 'entry'
assert all('audit' not in j for j in r[1:])
"#,
    );
}

#[test]
fn debug_horizon_matches_backward_unburn_unin_and_unout() {
    for (src, flags, op) in [
        (UNBURN, &["--backward", "--store", "5"][..], "flag Unburn"),
        (
            UN_IN,
            &["--backward", "--store", "1,2"][..],
            "flag UnInExch",
        ),
        (
            UN_OUT,
            &["--backward", "--store", "3"][..],
            "flag UnOutCommit",
        ),
    ] {
        script(
            src,
            flags,
            "horizon; horizons; horizons main",
            &format!(
                r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['step'] == 1 and r[1]['hit'] == 'horizon'
assert r[1]['last']['op'] == '{op}' and r[1]['stop'] == 'SHorizon'
for idx, target in ((2, None), (3, 'main')):
  a = r[idx]['audit']
  assert a['command'] == 'horizons' and a['target'] == target and a['count'] == 1
  assert a['events'][0]['op'] == '{op}' and a['events'][0]['step'] == 1
"#
            ),
        );
    }
}

#[test]
fn debug_horizon_precedence_prev_displays_and_empty_repeat() {
    script(
        WORK,
        FLAGS,
        "break 5; watch x; display x; horizon; horizon; rhorizon; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[4]['step'] == 1 and r[4]['hit'] == 'horizon'
assert r[5]['step'] == 3 and r[5]['hit'] == 'breakpoint 1, watch x'
assert r[5]['displays'][0]['value'] == 'x = 7 (0x00000007)'
assert r[6]['step'] == 2 and r[6]['hit'] == 'breakpoint 1, watch x'
assert r[7]['step'] == 3
"#,
    );
    script(
        WORK,
        FLAGS,
        "break 6; watch x; horizon; horizon",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[3]['step'] == 1 and r[3]['hit'] == 'horizon'
assert r[4]['step'] == 3 and r[4]['hit'] == 'watch x'
"#,
    );
    script(
        WORK,
        FLAGS,
        "break 6; horizon; horizon",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[2]['step'] == 1 and r[2]['hit'] == 'horizon'
assert r[3]['step'] == 4 and r[3]['hit'] == 'breakpoint 1, horizon'
"#,
    );
    let nav = typed(WORK, FLAGS, "horizon\n\n\nrhorizon\n\nquit\n");
    counts(
        &nav,
        &[
            ("step 1 / 10 running", 1),
            ("step 4 / 10 running", 1),
            ("step 6 / 10 running", 1),
            ("step 5 / 10 running", 1),
            ("step 3 / 10 running", 1),
            ("hit horizon\n", 5),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let audit = typed(WORK, FLAGS, "horizons\n\nhorizons main\n\nquit\n");
    counts(
        &audit,
        &[
            ("horizons (3):\n", 1),
            ("horizons in main (2):\n", 1),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_horizons_audits_all_or_one_proc_with_exact_locations_and_deltas() {
    script(
        WORK,
        FLAGS,
        "horizon; horizons; HORIZONS; horizons helper; horizons main; horizons quiet; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
path = r[0]['backtrace'][0]['file']
assert path.endswith('-debug.rc'), path
locs = [f'{path}:12:3', f'{path}:6:3', f'{path}:14:3']
for idx in (2, 3):
  a = r[idx]['audit']
  assert r[idx]['step'] == 1
  assert a['command'] == 'horizons' and a['target'] is None and a['count'] == 3
  assert [e['step'] for e in a['events']] == [1, 4, 6]
  assert [e['proc'] for e in a['events']] == ['main', 'helper', 'main']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward', 'forward']
  assert [e['op'] for e in a['events']] == ['flag InExch', 'flag Burn', 'flag OutCommit']
  assert [e['location'] for e in a['events']] == locs
  assert a['events'][0]['deltas'] == [{'target': 'y', 'before': 0, 'after': 9}]
  assert a['events'][1]['deltas'] == [{'target': 'x', 'before': 7, 'after': 0}]
  assert a['events'][2]['deltas'] == []
h = r[4]['audit']
assert h['target'] == 'helper' and h['count'] == 1
assert [e['step'] for e in h['events']] == [4]
assert [e['location'] for e in h['events']] == [locs[1]]
m = r[5]['audit']
assert m['target'] == 'main' and m['count'] == 2
assert [e['step'] for e in m['events']] == [1, 6]
assert [e['location'] for e in m['events']] == [locs[0], locs[2]]
q = r[6]['audit']
assert q == {'command': 'horizons', 'target': 'quiet', 'count': 0, 'events': []}
assert r[6]['output'] == 'no horizons in quiet\n'
assert r[7]['step'] == 0
"#,
    );
    script(
        NO_HORIZONS,
        &["--store", "3,4"],
        "horizons; horizons main; horizon; rhorizon",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['audit'] == {'command': 'horizons', 'target': None, 'count': 0, 'events': []}
assert r[1]['output'] == 'no horizons\n'
assert r[2]['audit'] == {'command': 'horizons', 'target': 'main', 'count': 0, 'events': []}
assert r[2]['output'] == 'no horizons in main\n'
assert [j['step'] for j in r[3:]] == [3, 0]
assert [j['hit'] for j in r[3:]] == [None, None]
"#,
    );
    let file = Temp::with("debug-v16-loc.rc", WORK);
    let path = file.path().to_str().unwrap();
    let r = recant(&[
        "debug",
        path,
        "--commands",
        "horizons; horizons helper; horizons quiet",
        "--store",
        "5,0",
        "--input",
        "9",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s1 = format!("  step 1: main forward flag InExch {path}:12:3\n");
    let s4 = format!("  step 4: helper forward flag Burn {path}:6:3\n");
    let s6 = format!("  step 6: main forward flag OutCommit {path}:14:3\n");
    counts(
        &r.out,
        &[
            ("horizons (3):\n", 1),
            (&s1, 1),
            (&s4, 2),
            (&s6, 1),
            ("    y: 0 -> 9\n", 1),
            ("    x: 7 -> 0\n", 2),
            ("horizons in helper (1):\n", 1),
            ("no horizons in quiet\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_v16_rejects_bad_arguments_and_updates_help() {
    script(
        WORK,
        FLAGS,
        "horizon; horizon 1; rhorizon 2; horizons main helper; horizons ghost; help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step'] == 1
assert not r[2]['ok'] and r[2]['error'] == 'too many arguments' and r[2]['step'] == 1
assert not r[3]['ok'] and r[3]['error'] == 'too many arguments' and r[3]['step'] == 1
assert not r[4]['ok'] and r[4]['error'] == 'expected at most one procedure' and r[4]['step'] == 1
assert not r[5]['ok'] and r[5]['error'] == 'unknown procedure `ghost`' and r[5]['step'] == 1
for j in r[6:8]:
  assert j['ok'] and j['step'] == 1 and 'audit' not in j
  assert 'horizon, rhorizon: run to the next or previous irreversible horizon step' in j['output']
  assert 'horizons [PROC]: list every irreversible horizon step of the trace, or only' in j['output']
"#,
    );
    let added = "horizon, rhorizon: run to the next or previous irreversible horizon step\n(burn, unburn, input, or output; hit horizon). They repeat on empty input, and\na breakpoint or watch stops them first.\nhorizons [PROC]: list every irreversible horizon step of the trace, or only\nthose in PROC, without moving the cursor, changing prev, or repeating on empty\ninput.\n";
    let shown = human(NO_HORIZONS, &["--store", "3,4"], "help");
    assert!(shown.ends_with(added), "{shown}");
}
