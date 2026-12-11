#![doc = "`recant debug` v14 (#1822): `memory`/`rmemory` and `swap`/`rswap` navigation and the `mems`/`swaps` trace audits, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

#[doc = "13 steps with STORE: memory events at 3 (`mem Exch`), 6 (`mem Xor`), and 10 (`mem Exch` backward); swap events at 4, 7, and 9 (`swap` backward)."]
const WORK: &str = "x y a\nprocedure touch\n x <=> m[a];\n x <=> y\nprocedure main\n x += 1;\n call touch;\n x ^= m[1];\n y <=> x;\n uncall touch;\n y += 2\n";

const STORE: &[&str] = &["--store", "10,20,0 m 30,40"];

#[doc = "2 steps without any memory or swap event."]
const PLAIN: &str = "x\nprocedure main\n x += 1\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v14.rc", source);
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
    let file = Temp::with("debug-v14.rc", source);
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
fn debug_memory_and_rmemory_navigate_forward_and_backward() {
    script(
        WORK,
        STORE,
        "memory; MEMORY; Memory; memory; memory; rmemory; RMEMORY; Rmemory; rmemory; rmemory",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:6]]==[3,6,10,13,13]
assert [j['hit'] for j in r[1:6]]==['memory','memory','memory',None,None]
assert [j['last']['op'] for j in r[1:4]]==['mem Exch','mem Xor','mem Exch']
assert [j['last']['proc'] for j in r[1:4]]==['touch','main','touch']
assert [j['last']['dir'] for j in r[1:4]]==['forward','forward','backward']
assert [j['phase'] for j in r[3:6]]==['running','completed','completed']
assert [j['step'] for j in r[6:11]]==[9,5,2,0,0]
assert [j['hit'] for j in r[6:11]]==['memory','memory','memory',None,None]
assert [j['phase'] for j in r[8:11]]==['running','entry','entry']
assert r[1]['vars']['x']==30 and r[1]['memory'][0]==11
assert r[2]['vars']['x']==60
assert r[3]['vars']['x']==11 and r[3]['memory'][0]==60
assert r[6]['vars']['x']==60 and r[6]['memory'][0]==11
assert r[7]['vars']['x']==20 and r[8]['vars']['x']==11 and r[8]['memory'][0]==30
assert r[9]['vars']['x']==10 and r[9]['memory']==[30,40]
assert all('audit' not in j for j in r[1:])
"#,
    );
    let shown = human(WORK, STORE, "memory; MEMORY; rmemory");
    counts(
        &shown,
        &[
            ("step 3 / 13 running", 1),
            ("step 6 / 13 running", 1),
            ("step 5 / 13 running", 1),
            ("hit memory\n", 3),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_swap_and_rswap_navigate_forward_and_backward() {
    script(
        WORK,
        STORE,
        "swap; SWAP; Swap; swap; swap; rswap; RSWAP; Rswap; rswap; rswap",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:6]]==[4,7,9,13,13]
assert [j['hit'] for j in r[1:6]]==['swap','swap','swap',None,None]
assert [j['last']['op'] for j in r[1:4]]==['swap','swap','swap']
assert [j['last']['proc'] for j in r[1:4]]==['touch','main','touch']
assert [j['last']['dir'] for j in r[1:4]]==['forward','forward','backward']
assert [j['step'] for j in r[6:11]]==[8,6,3,0,0]
assert [j['hit'] for j in r[6:11]]==['swap','swap','swap',None,None]
assert r[1]['vars']['x']==20 and r[1]['vars']['y']==30
assert r[2]['vars']['x']==30 and r[2]['vars']['y']==60
assert r[3]['vars']['x']==60 and r[3]['vars']['y']==30
assert r[6]['vars']['x']==30 and r[6]['vars']['y']==60
assert r[7]['vars']['x']==60 and r[7]['vars']['y']==30
assert r[8]['vars']['x']==30 and r[8]['vars']['y']==20
assert r[9]['vars']['x']==10 and r[9]['vars']['y']==20
assert all('audit' not in j for j in r[1:])
"#,
    );
    let shown = human(WORK, STORE, "swap; SWAP; rswap");
    counts(
        &shown,
        &[
            ("step 4 / 13 running", 1),
            ("step 7 / 13 running", 1),
            ("step 6 / 13 running", 1),
            ("hit swap\n", 3),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_memory_and_swap_respect_breakpoints_watches_and_prev() {
    script(
        WORK,
        STORE,
        "break 3; watch y; memory; goto prev; goto prev; clear all; break 7; watch x; swap; goto prev; clear all; goto 13; watch m[0]; rmemory; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[3]['step']==3 and r[3]['hit']=='breakpoint 1, memory'
assert r[4]['step']==0 and r[5]['step']==3
assert r[9]['step']==4 and r[9]['hit']=='watch x, swap'
assert r[10]['step']==3
assert r[14]['step']==9 and r[14]['hit']=='watch m[0], memory'
assert r[15]['step']==13
"#,
    );
    script(
        WORK,
        STORE,
        "break touch; memory; watch y; memory; clear all; break 6; swap",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[2]['step']==2 and r[2]['hit']=='breakpoint 1'
assert r[4]['step']==3 and r[4]['hit']=='memory'
assert r[7]['step']==4 and r[7]['hit']=='swap'
"#,
    );
    script(
        WORK,
        STORE,
        "break 4; memory; swap; rmemory; rmemory; rswap",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[2]['step']==3 and r[2]['hit']=='memory'
assert r[3]['step']==4 and r[3]['hit']=='breakpoint 1, swap'
assert r[4]['step']==3 and r[4]['hit']=='breakpoint 1'
assert r[5]['step']==2 and r[5]['hit']=='memory'
assert r[6]['step']==0 and r[6]['hit'] is None
"#,
    );
}

#[test]
fn debug_memory_and_swap_repeat_on_empty_input_and_mems_swaps_do_not() {
    let mem_lines = typed(WORK, STORE, "memory\n\n\nrmemory\n\nquit\n");
    counts(
        &mem_lines,
        &[
            ("step 3 / 13 running", 1),
            ("step 6 / 13 running", 1),
            ("step 10 / 13 running", 1),
            ("step 9 / 13 running", 1),
            ("step 5 / 13 running", 1),
            ("hit memory\n", 5),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let swap_lines = typed(WORK, STORE, "swap\n\n\nrswap\n\nquit\n");
    counts(
        &swap_lines,
        &[
            ("step 4 / 13 running", 1),
            ("step 7 / 13 running", 1),
            ("step 9 / 13 running", 1),
            ("step 8 / 13 running", 1),
            ("step 6 / 13 running", 1),
            ("hit swap\n", 5),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let audits = typed(WORK, STORE, "mems\n\nswaps\n\nquit\n");
    counts(
        &audits,
        &[
            ("mems (3):\n", 1),
            ("swaps (3):\n", 1),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_mems_and_swaps_audit_traces_and_stay_read_only() {
    script(
        WORK,
        STORE,
        "memory; mems; MEMS; swaps; SWAPS; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
for idx in (2, 3):
  a = r[idx]['audit']
  assert r[idx]['step'] == 3
  assert a['command'] == 'mems' and a['count'] == 3
  assert [e['step'] for e in a['events']] == [3, 6, 10]
  assert [e['proc'] for e in a['events']] == ['touch', 'main', 'touch']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward', 'backward']
  assert [e['op'] for e in a['events']] == ['mem Exch', 'mem Xor', 'mem Exch']
  assert all(e['location'] and ':1' not in e['location'] for e in a['events'])
  assert a['events'][0]['deltas'] == [
      {'target': 'x', 'before': 11, 'after': 30},
      {'target': 'm[0]', 'before': 30, 'after': 11},
  ]
  assert a['events'][1]['deltas'] == [{'target': 'x', 'before': 20, 'after': 60}]
  assert a['events'][2]['deltas'] == [
      {'target': 'x', 'before': 60, 'after': 11},
      {'target': 'm[0]', 'before': 11, 'after': 60},
  ]
for idx in (4, 5):
  a = r[idx]['audit']
  assert r[idx]['step'] == 3
  assert a['command'] == 'swaps' and a['count'] == 3
  assert [e['step'] for e in a['events']] == [4, 7, 9]
  assert [e['proc'] for e in a['events']] == ['touch', 'main', 'touch']
  assert [e['dir'] for e in a['events']] == ['forward', 'forward', 'backward']
  assert [e['op'] for e in a['events']] == ['swap', 'swap', 'swap']
  assert a['events'][0]['deltas'] == [
      {'target': 'x', 'before': 30, 'after': 20},
      {'target': 'y', 'before': 20, 'after': 30},
  ]
assert r[6]['step'] == 0
"#,
    );
    script(
        PLAIN,
        &[],
        "mems; swaps; memory; swap; rmemory; rswap",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['audit'] == {'command': 'mems', 'count': 0, 'events': []}
assert r[1]['output'] == 'no memory events\n'
assert r[2]['audit'] == {'command': 'swaps', 'count': 0, 'events': []}
assert r[2]['output'] == 'no swap events\n'
assert [j['step'] for j in r[3:]] == [2, 2, 0, 0]
assert [j['hit'] for j in r[3:]] == [None, None, None, None]
"#,
    );
    let shown = human(WORK, STORE, "mems; swaps");
    counts(
        &shown,
        &[
            ("mems (3):\n", 1),
            ("  step 3: touch forward mem Exch ", 1),
            ("  step 6: main forward mem Xor ", 1),
            ("  step 10: touch backward mem Exch ", 1),
            ("swaps (3):\n", 1),
            ("  step 4: touch forward swap ", 1),
            ("  step 7: main forward swap ", 1),
            ("  step 9: touch backward swap ", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_v14_rejects_extra_arguments_and_updates_help() {
    script(
        WORK,
        STORE,
        "memory; memory 1; rmemory 2; swap 1; rswap 2; mems x; swaps x; help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step'] == 3
for j in r[2:8]:
  assert not j['ok'] and j['step'] == 3 and 'audit' not in j, j
  assert j['error'] == 'too many arguments', j
for j in r[8:10]:
  assert j['ok'] and j['step'] == 3 and 'audit' not in j
  assert 'memory, rmemory: run to the next or previous memory step (hit memory).\n' in j['output']
  assert 'swap, rswap: run to the next or previous swap step (hit swap).' in j['output']
  assert 'mems, swaps: list every memory or swap step of the trace' in j['output']
"#,
    );
    let added = "memory, rmemory: run to the next or previous memory step (hit memory).\nswap, rswap: run to the next or previous swap step (hit swap). Both pairs repeat\non empty input, and a breakpoint or watch stops them first.\nmems, swaps: list every memory or swap step of the trace without moving the\ncursor, changing prev, or repeating on empty input.\n";
    let shown = human(PLAIN, &[], "help");
    assert!(shown.ends_with(added), "{shown}");
}
