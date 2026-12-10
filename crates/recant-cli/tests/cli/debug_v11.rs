#![doc = "`recant debug` v11 (#1763): `clear breaks|b | watches|w | displays|d | marks|m | all` and the `calls [PROC]` call audit, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const NESTED: &str = "x\nprocedure leaf\n x += 3\nprocedure outer\n call leaf\nprocedure main\n call outer;\n uncall outer;\n x += 9\n";

const PLAIN: &str = "x\nprocedure main\n x += 1\n";

const SETUP: &str = "break 3; break leaf if x == 3; disable break 1; watch x if x > 2; disable watch x; display x; display/x x; disable display 2; mark a; mark b";

const USAGE: &str = "expected clear breaks|b | watches|w | displays|d | marks|m | all";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v11.rc", source);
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

fn typed(source: &str, lines: &str) -> String {
    let file = Temp::with("debug-v11.rc", source);
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap()])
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
fn debug_clear_removes_each_kind_and_reports_singular_and_plural_counts() {
    script(
        NESTED,
        &[],
        "clear breaks; break 3; clear b; break 3; break leaf; clear BREAKS; breaks; clear watches; watch x; clear w; watches; clear displays; display x; clear d; display x; display/x x; clear Displays; displays; clear marks; mark a; clear m; mark a; mark b; CLEAR Marks; marks",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
def want(t,**n): return dict({'command':'clear','target':t,'breaks':0,'watches':0,'displays':0,'marks':0},**n)
rows={1:('breaks','breaks',0,'cleared 0 breakpoints\n'),3:('breaks','breaks',1,'cleared 1 breakpoint\n'),6:('breaks','breaks',2,'cleared 2 breakpoints\n'),
 8:('watches','watches',0,'cleared 0 watchpoints\n'),10:('watches','watches',1,'cleared 1 watchpoint\n'),
 12:('displays','displays',0,'cleared 0 displays\n'),14:('displays','displays',1,'cleared 1 display\n'),17:('displays','displays',2,'cleared 2 displays\n'),
 19:('marks','marks',0,'cleared 0 marks\n'),21:('marks','marks',1,'cleared 1 mark\n'),24:('marks','marks',2,'cleared 2 marks\n')}
for i,(t,k,n,text) in rows.items():
 assert r[i]['audit']==want(t,**{k:n}) and r[i]['output']==text, (i,r[i])
assert r[7]['output']=='breakpoints:\n' and r[11]['output']=='watches:\n'
assert r[18]['output']=='displays:\n' and r[25]['audit']=={'command':'marks','marks':[]}
assert all(j['step']==0 and j['hit'] is None for j in r[1:])
"#,
    );
    let shown = human(
        NESTED,
        &[],
        "clear breaks; break 3; clear b; watch x; watch x if x > 1; clear W; display x; display x; clear d; mark a; clear M; clear watches",
    );
    counts(
        &shown,
        &[
            ("cleared 0 breakpoints\n", 1),
            ("cleared 1 breakpoint\n", 1),
            ("cleared 1 watchpoint\n", 1),
            ("cleared 2 displays\n", 1),
            ("cleared 1 mark\n", 1),
            ("cleared 0 watchpoints\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_clear_all_removes_conditional_and_disabled_entries_together() {
    let commands =
        format!("{SETUP}; stats; clear all; breaks; watches; displays; marks; stats; clear ALL; c");
    script(
        NESTED,
        &[],
        &commands,
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[11]['audit']['breaks']==2 and r[11]['audit']['watches']==1
assert r[12]['audit']=={'command':'clear','target':'all','breaks':2,'watches':1,'displays':2,'marks':2}
assert r[12]['output']=='cleared 2 breakpoints, 1 watchpoint, 2 displays, 2 marks\n'
assert [r[i]['output'] for i in (13,14,15)]==['breakpoints:\n','watches:\n','displays:\n']
assert r[16]['audit']=={'command':'marks','marks':[]}
assert r[17]['audit']['breaks']==0 and r[17]['audit']['watches']==0
assert r[18]['audit']=={'command':'clear','target':'all','breaks':0,'watches':0,'displays':0,'marks':0}
assert r[18]['output']=='cleared 0 breakpoints, 0 watchpoints, 0 displays, 0 marks\n'
assert all(j['step']==0 for j in r[1:19])
assert (r[19]['step'],r[19]['hit'],r[19]['phase'])==(12,None,'completed')
assert 'displays:' not in r[19]['output']
"#,
    );
    let shown = human(
        NESTED,
        &[],
        "break leaf; mark a; clear all; break 3 if x == 3; watch x; display x; clear all; c",
    );
    counts(
        &shown,
        &[
            (
                "cleared 1 breakpoint, 0 watchpoints, 0 displays, 1 mark\n",
                1,
            ),
            (
                "cleared 1 breakpoint, 1 watchpoint, 1 display, 0 marks\n",
                1,
            ),
            ("step 12 / 12 completed", 1),
            ("hit ", 0),
        ],
    );
}

#[test]
fn debug_clear_keeps_breakpoint_and_display_ids_monotonic() {
    script(
        NESTED,
        &[],
        "break 3; break leaf; display x; display x; clear breaks; clear displays; break 5; display x; clear all; break outer; display/x x; breaks; displays; c",
        r#"
assert all(j['ok'] for j in r[1:])
assert [r[i]['output'].split(':')[0] for i in (1,2,7,10)]==['breakpoint 1','breakpoint 2','breakpoint 3','breakpoint 4']
assert [r[i]['output'].split(':')[0] for i in (3,4,8,11)]==['display 1','display 2','display 3','display 4']
assert r[12]['output']=='breakpoints:\n  4: procedure outer\n'
assert r[13]['output'].startswith('displays:\n  4: ')
assert (r[14]['step'],r[14]['hit'])==(1,'breakpoint 4')
"#,
    );
    let shown = human(
        NESTED,
        &[],
        "break 3; display x; clear b; clear d; break 3; display x",
    );
    counts(
        &shown,
        &[
            ("breakpoint 1: 3\n", 1),
            ("breakpoint 2: 3\n", 1),
            ("display 1: x\n", 1),
            ("display 2: x\n", 1),
        ],
    );
}

#[test]
fn debug_clear_keeps_the_cursor_and_prev() {
    script(
        NESTED,
        &[],
        "mark a; step 2; goto 5; mark b; clear marks; goto prev; goto prev; clear all; goto prev; goto @a; clear breaks; clear w; clear d; goto prev",
        r#"
assert [j['step'] for j in r[1:]]==[0,2,5,5,5,2,5,5,2,2,2,2,2,5]
assert [j['ok'] for j in r[1:]]==[True]*9+[False]+[True]*4
assert r[10]['error']=='no mark `a`'
for i in (5,8,11,12,13):
 assert (r[i]['vars'],r[i]['hit'],r[i]['backtrace'])==(r[i-1]['vars'],r[i-1]['hit'],r[i-1]['backtrace']), i
"#,
    );
    let shown = human(
        NESTED,
        &[],
        "step 2; goto 5; mark b; clear marks; goto prev; marks",
    );
    counts(
        &shown,
        &[
            ("cleared 1 mark\n", 1),
            ("step 2 / 12 running", 2),
            ("step 5 / 12 running", 1),
            ("marks:\n", 1),
            ("  b: step", 0),
        ],
    );
}

#[test]
fn debug_clear_rejects_bad_arguments_and_removes_nothing() {
    let commands = format!(
        "{SETUP}; clear; clear nope; clear all b; clear breaks watches; CLEAR; clear bs; clear 1; breaks; watches; displays; marks"
    );
    script(
        NESTED,
        &[],
        &commands,
        r#"
for j in r[11:18]:
 assert not j['ok'] and j['error']=='expected clear breaks|b | watches|w | displays|d | marks|m | all' and 'audit' not in j and j['step']==0, j
assert r[18]['output']=='breakpoints:\n  1: line 3 [disabled]\n  2: procedure leaf if x == 3\n'
assert r[19]['output']=='watches:\n  x if x > 2 [disabled]\n'
assert r[20]['output'].count('\n')==3 and '[disabled]' in r[20]['output']
assert r[21]['audit']=={'command':'marks','marks':[{'name':'a','step':0},{'name':'b','step':0}]}
"#,
    );
    let shown = human(
        NESTED,
        &[],
        "break 3; mark a; clear; clear nope; clear all all; breaks; marks",
    );
    counts(
        &shown,
        &[
            (&format!("error: {USAGE}\n"), 3),
            ("breakpoints:\n  1: line 3\n", 1),
            ("marks:\n  a: step 0\n", 1),
            ("cleared", 0),
        ],
    );
}

#[test]
fn debug_calls_lists_nested_calls_and_uncalls_with_their_callees() {
    script(
        NESTED,
        &[],
        "calls; CALLS; Calls",
        r#"
assert all(j['ok'] for j in r[1:])
a=r[1]['audit']
assert (a['command'],a['target'],a['count'])==('calls',None,4)
assert [(e['step'],e['proc'],e['dir'],e['op'],e['callee'],e['callee_dir'],e['depth']) for e in a['events']]==[
 (1,'main','forward','call','outer','forward',1),(2,'outer','forward','call','leaf','forward',2),
 (6,'main','forward','uncall','outer','backward',1),(7,'outer','backward','uncall','leaf','backward',2)]
assert [e['location'].rsplit(':',2)[1:] for e in a['events']]==[['7','2'],['5','2'],['8','2'],['5','2']]
assert set(a['events'][0])=={'step','proc','dir','op','callee','callee_dir','depth','location'}
assert r[1]['output'].startswith('calls (4):\n  step 1: main forward call -> outer forward ')
assert '\n  step 7: outer backward uncall -> leaf backward ' in r[1]['output'] and r[1]['output'].endswith(':5:2\n')
assert r[2]['audit']==a==r[3]['audit'] and r[2]['output']==r[1]['output']==r[3]['output']
"#,
    );
    let shown = human(NESTED, &[], "calls");
    counts(
        &shown,
        &[
            (
                "calls (4):\n  step 1: main forward call -> outer forward ",
                1,
            ),
            (":7:2\n  step 2: outer forward call -> leaf forward ", 1),
            (":5:2\n  step 6: main forward uncall -> outer backward ", 1),
            (":8:2\n  step 7: outer backward uncall -> leaf backward ", 1),
        ],
    );
}

#[test]
fn debug_calls_follows_a_backward_run() {
    script(
        NESTED,
        &["--backward"],
        "calls; calls leaf",
        r#"
assert all(j['ok'] for j in r[1:])
a=r[1]['audit']
assert [(e['step'],e['proc'],e['dir'],e['op'],e['callee'],e['callee_dir'],e['depth']) for e in a['events']]==[
 (2,'main','backward','call','outer','forward',1),(3,'outer','forward','call','leaf','forward',2),
 (7,'main','backward','uncall','outer','backward',1),(8,'outer','backward','uncall','leaf','backward',2)]
assert [e['location'].rsplit(':',2)[1:] for e in a['events']]==[['8','2'],['5','2'],['7','2'],['5','2']]
assert (r[2]['audit']['target'],r[2]['audit']['count'])==('leaf',2)
assert [e['step'] for e in r[2]['audit']['events']]==[3,8]
"#,
    );
    let shown = human(NESTED, &["--backward"], "calls");
    counts(
        &shown,
        &[
            (
                "calls (4):\n  step 2: main backward call -> outer forward ",
                1,
            ),
            ("\n  step 7: main backward uncall -> outer backward ", 1),
        ],
    );
}

#[test]
fn debug_calls_filters_by_the_entered_procedure() {
    script(
        NESTED,
        &[],
        "calls leaf; calls outer; calls main; calls nope; calls a b; calls LEAF; calls leaf outer",
        r#"
a=[j.get('audit') for j in r]
assert (a[1]['target'],a[1]['count'],[e['step'] for e in a[1]['events']])==('leaf',2,[2,7])
assert all(e['callee']=='leaf' and e['proc']=='outer' and e['depth']==2 for e in a[1]['events'])
assert (a[2]['target'],a[2]['count'],[e['step'] for e in a[2]['events']])==('outer',2,[1,6])
assert [e['callee_dir'] for e in a[2]['events']]==['forward','backward']
assert a[3]=={'command':'calls','target':'main','count':0,'events':[]} and r[3]['output']=='no calls to main\n'
assert r[1]['output'].startswith('calls to leaf (2):\n  step 2: outer forward call -> leaf forward ')
assert r[2]['output'].startswith('calls to outer (2):\n  step 1: main forward call -> outer forward ')
assert [j['ok'] for j in r[1:]]==[True,True,True,False,False,False,False]
assert r[4]['error']=='unknown procedure `nope`' and r[6]['error']=='unknown procedure `LEAF`'
assert r[5]['error']==r[7]['error']=='expected at most one procedure'
assert all('audit' not in j for j in r[4:])
"#,
    );
    let shown = human(NESTED, &[], "calls leaf; calls main; calls nope; calls a b");
    counts(
        &shown,
        &[
            (
                "calls to leaf (2):\n  step 2: outer forward call -> leaf forward ",
                1,
            ),
            ("\n  step 7: outer backward uncall -> leaf backward ", 1),
            ("no calls to main\n", 1),
            ("error: unknown procedure `nope`\n", 1),
            ("error: expected at most one procedure\n", 1),
            ("outer forward \n", 0),
        ],
    );
}

#[test]
fn debug_calls_reports_a_trace_without_calls_and_a_call_that_does_not_enter() {
    script(
        PLAIN,
        &[],
        "calls; calls main; calls leaf",
        r#"
assert r[1]['output']=='no calls\n' and r[1]['audit']=={'command':'calls','target':None,'count':0,'events':[]}
assert r[2]['output']=='no calls to main\n' and r[2]['audit']['target']=='main'
assert not r[3]['ok'] and r[3]['error']=='unknown procedure `leaf`'
"#,
    );
    script(
        NESTED,
        &["--fuel", "2"],
        "calls; calls outer; calls leaf",
        r#"
assert all(j['ok'] for j in r[1:])
e=r[1]['audit']['events']
assert [(x['step'],x['proc'],x['op'],x['callee'],x['callee_dir'],x['depth']) for x in e]==[(1,'main','call','outer','forward',1),(2,'outer','call',None,None,1)]
assert e[1]['location'].endswith(':5:2')
assert r[1]['output'].count(' -> ')==1 and '\n  step 2: outer forward call ' in r[1]['output']
assert r[2]['audit']['count']==1 and r[3]['audit']['count']==0 and r[3]['output']=='no calls to leaf\n'
"#,
    );
    script(
        NESTED,
        &["--max-events", "2"],
        "calls",
        r#"
assert r[1]['ok'] and r[1]['truncated'] and [e['callee'] for e in r[1]['audit']['events']]==['outer','leaf']
"#,
    );
    let shown = human(PLAIN, &[], "calls; calls main");
    counts(
        &shown,
        &[("no calls\n", 1), ("no calls to main\n", 1), ("calls (", 0)],
    );
}

#[test]
fn debug_calls_is_read_only_and_keeps_prev() {
    script(
        NESTED,
        &[],
        "display x; break 9; mark a; step 2; goto 5; calls; calls leaf; calls nope; calls a b; goto prev; calls; goto prev; breaks; marks",
        r#"
assert [j['step'] for j in r[1:]]==[0,0,0,2,5,5,5,5,5,2,2,5,5,5]
for j in r[6:10]:
 assert (j['hit'],j['vars'],j['backtrace'],j['phase'])==(r[5]['hit'],r[5]['vars'],r[5]['backtrace'],r[5]['phase']), j
 assert 'displays:' not in j.get('output',''), j
assert r[13]['output']=='breakpoints:\n  1: line 9\n' and r[14]['audit']['marks']==[{'name':'a','step':0}]
"#,
    );
}

#[test]
fn debug_clear_and_calls_do_not_repeat_on_empty_input() {
    let shown = typed(
        NESTED,
        "step\ncalls\n\ncalls leaf\n\nmark a\nclear marks\n\nclear all\n\nCLEAR b\n\nquit\n",
    );
    counts(
        &shown,
        &[
            ("calls (4):\n", 1),
            ("calls to leaf (2):\n", 1),
            ("cleared 1 mark\n", 1),
            (
                "cleared 0 breakpoints, 0 watchpoints, 0 displays, 0 marks\n",
                1,
            ),
            ("cleared 0 breakpoints\n", 1),
            ("step 1 / 12 running", 1),
            ("step 2 / 12 running", 1),
            ("step 3 / 12 running", 1),
            ("step 4 / 12 running", 1),
            ("step 5 / 12 running", 1),
            ("step 6 / 12 running", 1),
            ("bye\n", 1),
        ],
    );
    let shown = typed(NESTED, "calls\n\nclear all\n\nquit\n");
    counts(
        &shown,
        &[
            ("calls (4):\n", 1),
            ("cleared 0 breakpoints", 1),
            ("step 0 / 12 entry", 3),
        ],
    );
}

#[test]
fn debug_v11_help_documents_the_commands_and_keeps_the_older_lines() {
    let shown = human(NESTED, &[], "help");
    for needle in [
        "clear breaks|b | watches|w | displays|d | marks|m | all: remove every breakpoint,\nwatch, display, or mark, or all four (the target ignores case). Breakpoint and\ndisplay IDs are not used again, and clear marks keeps prev.",
        "calls [PROC]: list every call and uncall step of the trace with the procedure it\nenters, or only the steps that enter PROC (a name that procs lists).",
        "clear and calls do not move the cursor, change prev, or repeat on empty input.\n",
        "step/s [N], back/b [N], next/n [N], rnext/rn [N]",
        "ios: list every input and output step of the trace.",
        "ios and flags are read-only: they do not move the cursor, change prev, or repeat\non empty input.",
        "procs/procedures: list the procedure names that break PROC accepts, main first.",
    ] {
        assert!(shown.contains(needle), "{needle}: {shown}");
    }
    script(
        NESTED,
        &[],
        "help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step']==0 and r[1]['output']==r[2]['output']
for t in ('clear breaks|b | watches|w | displays|d | marks|m | all:','calls [PROC]:','clear and calls do not move'):
 assert t in r[1]['output'], t
"#,
    );
}
