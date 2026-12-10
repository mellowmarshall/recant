#![doc = "`recant debug` v13 (#1782): bulk `disable`/`enable` of `breaks`, `watches`, `displays`, or `all`, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

#[doc = "22 steps with `--budget 8`: `call` at 1, `uncall` at 17, branch steps at 2 and 4, and the loop on line 6 from step 6."]
const FLOW: &str = "x n\nprocedure pick\n if x == 0 then x += 5 else x += 1 fi x == 5\nprocedure main\n call pick;\n from n == 0 do x += 1 loop n += 1 until n == 2;\n uncall pick\n";

const BUDGET: &[&str] = &["--budget", "8"];

#[doc = "Two breakpoints, one watch, and one display, all enabled."]
const STOPS: &str = "break pick; break 6; watch n; display x";

fn human(commands: &str) -> String {
    let file = Temp::with("debug-v13.rc", FLOW);
    let r = recant(
        &[
            vec![
                "debug",
                file.path().to_str().unwrap(),
                "--commands",
                commands,
            ],
            BUDGET.to_vec(),
        ]
        .concat(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

fn typed(lines: &str) -> String {
    let file = Temp::with("debug-v13.rc", FLOW);
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap()])
        .args(BUDGET)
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
fn debug_bulk_toggle_reports_singular_and_plural_counts_for_each_kind() {
    script(
        FLOW,
        BUDGET,
        "disable breaks; break 6; disable breaks; break pick; enable breaks; disable watches; watch x; enable watches; watch n; disable watches; disable displays; display x; disable displays; display/x n; enable displays",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
def want(c,t,**n): return dict({'command':c,'target':t,'breaks':0,'watches':0,'displays':0},**n)
rows={1:('disable','breaks',0,'disabled 0 breakpoints\n'),3:('disable','breaks',1,'disabled 1 breakpoint\n'),5:('enable','breaks',2,'enabled 2 breakpoints\n'),
 6:('disable','watches',0,'disabled 0 watchpoints\n'),8:('enable','watches',1,'enabled 1 watchpoint\n'),10:('disable','watches',2,'disabled 2 watchpoints\n'),
 11:('disable','displays',0,'disabled 0 displays\n'),13:('disable','displays',1,'disabled 1 display\n'),15:('enable','displays',2,'enabled 2 displays\n')}
for i,(c,t,n,text) in rows.items():
 assert r[i]['audit']==want(c,t,**{t:n}) and r[i]['output']==text, (i,r[i])
assert all(j['step']==0 and j['hit'] is None for j in r[1:])
assert [d['enabled'] for d in r[13]['displays']]==[False] and r[13]['displays'][0]['value'] is None
assert [(d['id'],d['enabled']) for d in r[15]['displays']]==[(1,True),(2,True)]
"#,
    );
    let shown = human(
        "disable breaks; enable watches; disable displays; break 6; enable breaks; watch x; watch n; disable watches; display x; enable displays",
    );
    counts(
        &shown,
        &[
            ("disabled 0 breakpoints\n", 1),
            ("enabled 0 watchpoints\n", 1),
            ("disabled 0 displays\n", 1),
            ("enabled 1 breakpoint\n", 1),
            ("disabled 2 watchpoints\n", 1),
            ("enabled 1 display\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_bulk_toggle_all_is_idempotent_and_keeps_ids_conditions_and_formats() {
    script(
        FLOW,
        BUDGET,
        "disable all; break pick if x == 0; break 6; watch x if x > 5; display x; display/x n; display n; disable all; disable all; breaks; watches; displays; restart; breaks; enable all; enable all; breaks; watches; displays; break main; display x",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
def want(c,b,w,d): return {'command':c,'target':'all','breaks':b,'watches':w,'displays':d}
assert r[1]['audit']==want('disable',0,0,0) and r[1]['output']=='disabled 0 breakpoints, 0 watchpoints, 0 displays\n'
assert r[8]['audit']==r[9]['audit']==want('disable',2,1,3)
assert r[8]['output']==r[9]['output']=='disabled 2 breakpoints, 1 watchpoint, 3 displays\n'
assert r[10]['output']=='breakpoints:\n  1: procedure pick if x == 0 [disabled]\n  2: line 6 [disabled]\n'
assert r[11]['output']=='watches:\n  x if x > 5 [disabled]\n'
assert r[12]['output']=='displays:\n  1: x [disabled]\n  2: /x n [disabled]\n  3: n [disabled]\n'
shape=lambda j: [(d['id'],d['target'],d['format'],d['enabled']) for d in j['displays']]
assert shape(r[9])==[(1,'x',None,False),(2,'n','x',False),(3,'n',None,False)]
assert all(d['value'] is None for d in r[9]['displays'])
assert r[13]['step']==0 and 'displays:' not in r[13]['output'] and r[14]['output']==r[10]['output']
assert shape(r[13])==shape(r[9])
assert r[15]['audit']==r[16]['audit']==want('enable',2,1,3)
assert r[15]['output']==r[16]['output']=='enabled 2 breakpoints, 1 watchpoint, 3 displays\n'
assert r[17]['output']=='breakpoints:\n  1: procedure pick if x == 0\n  2: line 6\n'
assert r[18]['output']=='watches:\n  x if x > 5\n'
assert r[19]['output']=='displays:\n  1: x\n  2: /x n\n  3: n\n'
assert shape(r[16])==[(1,'x',None,True),(2,'n','x',True),(3,'n',None,True)]
assert [d['value'] for d in r[16]['displays']]==['x = 0 (0x00000000)','n = 0x00000000','n = 0 (0x00000000)']
assert r[20]['output']=='breakpoint 3: main\n' and r[21]['output'].startswith('display 4: x\n')
assert all(j['step']==0 and j['hit'] is None for j in r[1:])
"#,
    );
    let shown = human(
        "disable all; break 6; display x; disable all; disable all; breaks; displays; watch x; watch n; enable all; breaks; watches; displays",
    );
    counts(
        &shown,
        &[
            ("disabled 0 breakpoints, 0 watchpoints, 0 displays\n", 1),
            ("disabled 1 breakpoint, 0 watchpoints, 1 display\n", 2),
            ("enabled 1 breakpoint, 2 watchpoints, 1 display\n", 1),
            ("breakpoints:\n  1: line 6 [disabled]\n", 1),
            ("displays:\n  1: x [disabled]\n", 1),
            ("breakpoints:\n  1: line 6\n", 1),
            ("watches:\n  n\n  x\n", 1),
            ("displays:\n  1: x\n", 1),
            ("[disabled]", 2),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_bulk_toggle_targets_ignore_case_and_touch_only_their_kind() {
    script(
        FLOW,
        BUDGET,
        "break 6; watch x; display x; DISABLE ALL; Enable Breaks; breaks; watches; disable WATCHES; enable Displays; displays; watches; ENABLE All; Disable BREAKS; breaks; watches; DISABLE displays; enable Watches",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
def want(c,t,b,w,d): return {'command':c,'target':t,'breaks':b,'watches':w,'displays':d}
got={i:r[i]['audit'] for i in (4,5,8,9,12,13,16,17)}
assert got=={4:want('disable','all',1,1,1),5:want('enable','breaks',1,0,0),8:want('disable','watches',0,1,0),9:want('enable','displays',0,0,1),
 12:want('enable','all',1,1,1),13:want('disable','breaks',1,0,0),16:want('disable','displays',0,0,1),17:want('enable','watches',0,1,0)}, got
assert r[6]['output']=='breakpoints:\n  1: line 6\n' and r[7]['output']=='watches:\n  x [disabled]\n'
assert r[10]['output']=='displays:\n  1: x\n' and r[11]['output']=='watches:\n  x [disabled]\n'
assert r[14]['output']=='breakpoints:\n  1: line 6 [disabled]\n' and r[15]['output']=='watches:\n  x\n'
assert [r[i]['displays'][0]['enabled'] for i in (4,5,8,9,12,13,16,17)]==[False,False,False,True,True,True,False,False]
"#,
    );
    let shown = human(
        "break 6; watch x; display x; DISABLE ALL; Enable Breaks; disable WATCHES; enable Displays; breaks; watches; displays",
    );
    counts(
        &shown,
        &[
            ("disabled 1 breakpoint, 1 watchpoint, 1 display\n", 1),
            ("enabled 1 breakpoint\n", 1),
            ("disabled 1 watchpoint\n", 1),
            ("enabled 1 display\n", 1),
            (
                "breakpoints:\n  1: line 6\nwatches:\n  x [disabled]\ndisplays:\n  1: x\n",
                1,
            ),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_disable_all_lets_navigation_skip_stops_and_enable_all_restores_them() {
    let commands = format!(
        "{STOPS}; disable all; c; rc; branch; call; restart; until n == 1; goto 22; rc; enable all; c; c; goto 22; rc; restart; branch; restart; call; call; restart; until n == 1; restart; disable breaks; c; disable watches; c"
    );
    script(
        FLOW,
        BUDGET,
        &commands,
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
at=lambda i: (r[i]['step'],r[i]['hit'])
assert [at(i) for i in (6,7,8,9)]==[(22,None),(0,None),(2,'branch'),(17,'uncall')]
assert r[6]['phase']=='completed' and r[7]['phase']=='entry'
assert r[11]['hit']=='until n == 1' and r[11]['vars']['n']==1 and r[11]['step']>6
assert at(13)==(0,None)
assert all('displays:' not in r[i]['output'] and r[i]['displays'][0]['value'] is None for i in range(5,14))
assert r[14]['audit']=={'command':'enable','target':'all','breaks':2,'watches':1,'displays':1}
assert [at(i) for i in (15,16,18,20,22,23,25)]==[(1,'breakpoint 1'),(6,'breakpoint 2'),(20,'breakpoint 1'),(1,'breakpoint 1'),(1,'breakpoint 1, call'),(6,'breakpoint 2'),(1,'breakpoint 1')]
assert all('displays:\n  1: x = ' in r[i]['output'] for i in (15,16,18,20,22,23,25))
assert r[28]['hit']=='watch n' and r[28]['vars']['n']==1 and r[28]['step']==r[11]['step']
assert at(30)==(22,None) and 'displays:\n  1: x = 7 (0x00000007)\n' in r[30]['output']
"#,
    );
    let shown = human(&format!(
        "{STOPS}; disable all; c; rc; branch; call; enable all; restart; c"
    ));
    counts(
        &shown,
        &[
            ("disabled 2 breakpoints, 1 watchpoint, 1 display\n", 1),
            ("step 22 / 22 completed", 1),
            ("hit branch\n", 1),
            ("hit uncall\n", 1),
            ("enabled 2 breakpoints, 1 watchpoint, 1 display\n", 1),
            ("hit breakpoint 1\ndisplays:\n  1: x = 0 (0x00000000)\n", 1),
            ("hit breakpoint", 1),
            ("hit watch", 0),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_bulk_toggle_keeps_the_cursor_and_prev_and_does_not_repeat() {
    let commands = format!(
        "{STOPS}; goto 3; goto 7; disable all; goto prev; enable all; goto prev; disable breaks; enable watches; disable displays; enable displays; goto prev"
    );
    script(
        FLOW,
        BUDGET,
        &commands,
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[5:]]==[3,7,7,3,3,7,7,7,7,7,3]
for i in (7,9,11,12,13,14):
 assert (r[i]['vars'],r[i]['memory'],r[i]['hit'],r[i]['backtrace'],r[i]['last'])==(r[i-1]['vars'],r[i-1]['memory'],r[i-1]['hit'],r[i-1]['backtrace'],r[i-1]['last']), i
 assert 'step ' not in r[i]['output']
"#,
    );
    let shown = human("disable all; goto prev; step 2; goto 5; enable all; goto prev");
    counts(
        &shown,
        &[
            ("error: no previous step\n", 1),
            ("step 2 / 22 running", 2),
            ("step 5 / 22 running", 1),
        ],
    );
    let shown = typed("disable all\n\nenable all\n\n");
    counts(
        &shown,
        &[
            ("step 0 / 22 entry", 3),
            ("disabled 0 breakpoints, 0 watchpoints, 0 displays\n", 1),
            ("enabled 0 breakpoints, 0 watchpoints, 0 displays\n", 1),
        ],
    );
    let shown = typed("break 6\nstep\ndisable all\n\nenable breaks\n\n");
    counts(
        &shown,
        &[
            ("step 1 / 22 running", 1),
            ("step 2 / 22 running", 1),
            ("step 3 / 22 running", 1),
            ("disabled 1 breakpoint, 0 watchpoints, 0 displays\n", 1),
            ("enabled 1 breakpoint\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_bulk_toggle_usage_errors_keep_every_entry_enabled() {
    script(
        FLOW,
        BUDGET,
        "break pick; watch n; display x; step; disable all extra; disable breaks 1; enable watches 0; disable b; enable; disable alls; enable displays x; disable w; DISABLE ALL EXTRA; breaks; watches; displays; rc; c",
        r#"
e=[j.get('error') for j in r]
for j in r[5:14]:
 assert not j['ok'] and 'audit' not in j, j
 assert (j['step'],j['vars'],j['hit'],j['displays'])==(1,r[4]['vars'],r[4]['hit'],r[4]['displays']), j
shape=lambda v: 'expected '+v+' break|b ID | watch|w TARGET | display|d ID'
assert e[5:14]==[shape('disable'),shape('disable'),shape('enable'),shape('disable'),shape('enable'),shape('disable'),shape('enable'),shape('disable'),shape('disable')], e[5:14]
assert r[14]['output']=='breakpoints:\n  1: procedure pick\n' and r[15]['output']=='watches:\n  n\n'
assert r[16]['output']=='displays:\n  1: x\n' and r[16]['displays'][0]['enabled']
assert r[17]['step']==0 and (r[18]['step'],r[18]['hit'])==(1,'breakpoint 1')
"#,
    );
    let shown = human(
        "break pick; disable all extra; disable breaks 1; enable watches 0; disable b; enable; breaks; c",
    );
    counts(
        &shown,
        &[
            (
                "error: expected disable break|b ID | watch|w TARGET | display|d ID\n",
                3,
            ),
            (
                "error: expected enable break|b ID | watch|w TARGET | display|d ID\n",
                2,
            ),
            ("breakpoints:\n  1: procedure pick\n", 1),
            ("hit breakpoint 1\n", 1),
            ("disabled", 0),
        ],
    );
}

#[test]
fn debug_help_documents_bulk_disable_and_enable() {
    let added = "disable breaks|watches|displays|all, enable breaks|watches|displays|all:\ndisable or enable every breakpoint, watch, or display, or all three (case-\ninsensitive), keeping IDs and conditions without moving the cursor, changing\nprev, or repeating on empty input.\n";
    let shown = human("help");
    assert!(shown.ends_with(added), "{shown}");
    counts(
        &shown,
        &[
            (
                "step/s [N], back/b [N], next/n [N], rnext/rn [N]\nfinish, rfinish, continue/c, rcontinue/rc, goto STEP|@NAME|prev, restart\n",
                1,
            ),
            (
                "disable break|b ID | watch|w TARGET, enable break|b ID | watch|w TARGET: a\ndisabled breakpoint or watch stays listed as [disabled] and does not stop\n",
                1,
            ),
            (
                "disable display|d ID, enable display|d ID: a disabled display stays listed as\n",
                1,
            ),
            (
                "clear breaks|b | watches|w | displays|d | marks|m | all: remove every breakpoint,\n",
                1,
            ),
            (
                "branches does not move the cursor, change prev, or repeat on empty input.\ndisable breaks|watches|displays|all,",
                1,
            ),
        ],
    );
    script(
        FLOW,
        BUDGET,
        "help; ?",
        r#"
assert r[1]['ok'] and r[1]['output']==r[2]['output'] and r[1]['step']==0
assert r[1]['output'].endswith('prev, or repeating on empty input.\n')
assert 'disable breaks|watches|displays|all, enable breaks|watches|displays|all:' in r[1]['output']
"#,
    );
}
