#![doc = "`recant debug` v12 (#1775): `branch`/`rbranch` and `call`/`rcall` navigation and the `branches [PROC]` branch audit, through the real binary."]

use crate::debug::{check, script};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

#[doc = "22 steps with `--budget 8`: `call` at 1, `uncall` at 17, and branch steps at 2, 4 (the `if` in `pick`), 6 to 16 (the loop in `main`), 18, and 20 (the `if` run backward)."]
const FLOW: &str = "x n\nprocedure pick\n if x == 0 then x += 5 else x += 1 fi x == 5\nprocedure main\n call pick;\n from n == 0 do x += 1 loop n += 1 until n == 2;\n uncall pick\n";

const BUDGET: &[&str] = &["--budget", "8"];

#[doc = "12 steps without a branch: `call` at 1 and 2, `uncall` at 6 and 7."]
const NESTED: &str = "x\nprocedure leaf\n x += 3\nprocedure outer\n call leaf\nprocedure main\n call outer;\n uncall outer;\n x += 9\n";

#[doc = "2 steps without a branch or a call."]
const PLAIN: &str = "x\nprocedure main\n x += 1\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v12.rc", source);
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
    let file = Temp::with("debug-v12.rc", source);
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
fn debug_branch_runs_forward_over_if_and_loop_branches() {
    script(
        FLOW,
        BUDGET,
        "branch; branch; BRANCH; Branch; branch; branch; branch; branch; branch; branch; branch; branch",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:]]==[2,4,6,8,10,12,14,16,18,20,22,22]
assert [j['hit'] for j in r[1:]]==['branch']*10+[None,None]
assert all(j['last']['op']=='branch' for j in r[1:11])
assert [j['last']['proc'] for j in r[1:11]]==['pick']*2+['main']*6+['pick']*2
assert [j['last']['dir'] for j in r[1:11]]==['forward']*8+['backward']*2
assert [j['phase'] for j in r[10:13]]==['running','completed','completed']
assert r[11]['last']['op']=='return' and r[11]['stop'] is None
assert all('audit' not in j for j in r[1:])
assert 'hit branch\n' in r[1]['output'] and 'hit ' not in r[11]['output']
"#,
    );
    let shown = human(FLOW, BUDGET, "branch; BRANCH; branch");
    counts(
        &shown,
        &[
            ("step 2 / 22 running", 1),
            ("step 4 / 22 running", 1),
            ("step 6 / 22 running", 1),
            ("last: pick forward branch\nhit branch\n", 2),
            ("last: main forward branch\nhit branch\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_rbranch_runs_backward_to_the_state_before_each_branch() {
    script(
        FLOW,
        BUDGET,
        "c; rbranch; RBRANCH; Rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; branch",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:]]==[22,19,17,15,13,11,9,7,5,3,1,0,0,2]
assert [j['hit'] for j in r[2:]]==['branch']*10+[None,None,'branch']
assert [j['phase'] for j in r[11:14]]==['running','entry','entry']
assert (r[12]['vars'],r[12]['last'])==(r[0]['vars'],None)
assert r[2]['vars']=={'x':7,'n':2} and r[11]['vars']=={'x':0,'n':0}
assert r[14]['vars']==r[0]['vars'] and r[14]['last']['op']=='branch'
"#,
    );
    let shown = human(FLOW, BUDGET, "c; rbranch; RBRANCH; goto 1; rbranch");
    counts(
        &shown,
        &[
            ("step 22 / 22 completed", 1),
            ("step 19 / 22 running", 1),
            ("step 17 / 22 running", 1),
            ("step 1 / 22 running", 1),
            ("step 0 / 22 entry", 2),
            ("hit branch\n", 2),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_branch_and_rbranch_set_prev_only_when_the_cursor_moves() {
    script(
        FLOW,
        BUDGET,
        "rbranch; goto prev; branch; branch; goto prev; goto prev; rbranch; goto prev; goto prev; c; branch; goto prev",
        r#"
assert [j['ok'] for j in r[1:]]==[True,False]+[True]*10
assert r[2]['error']=='no previous step'
assert [j['step'] for j in r[1:]]==[0,0,2,4,2,4,3,4,3,22,22,3]
assert [j['hit'] for j in r[1:]]==[None,None,'branch','branch',None,None,'branch',None,None,None,None,None]
"#,
    );
    let shown = human(
        FLOW,
        BUDGET,
        "branch; branch; goto prev; rbranch; goto prev",
    );
    counts(
        &shown,
        &[
            ("step 2 / 22 running", 3),
            ("step 4 / 22 running", 1),
            ("step 1 / 22 running", 1),
            ("hit branch\n", 3),
        ],
    );
}

#[test]
fn debug_branch_and_rbranch_stop_first_at_a_breakpoint_or_watch() {
    script(
        FLOW,
        BUDGET,
        "watch x; branch; branch; branch; rbranch; rbranch; rbranch; disable watch x; branch; branch; clear all; break 7; goto 14; branch; branch; branch; rbranch; rbranch; disable b 1; goto 16; branch",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [(j['step'],j['hit']) for j in r[2:8]]==[(2,'branch'),(3,'watch x'),(4,'branch'),(3,'branch'),(2,'watch x'),(1,'branch')]
assert [(j['step'],j['hit']) for j in r[9:11]]==[(2,'branch'),(4,'branch')]
assert [(j['step'],j['hit']) for j in r[14:19]]==[(16,'branch'),(17,'breakpoint 1'),(18,'branch'),(17,'branch'),(16,'breakpoint 1')]
assert (r[21]['step'],r[21]['hit'])==(18,'branch')
assert 'hit watch x\n' in r[3]['output'] and 'hit breakpoint 1\n' in r[15]['output']
"#,
    );
    script(
        FLOW,
        BUDGET,
        "break 3; branch; branch; branch; watch n if n == 2; goto 12; branch; branch",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [(j['step'],j['hit']) for j in r[2:5]]==[(2,'breakpoint 1, branch'),(3,'breakpoint 1'),(4,'breakpoint 1, branch')]
assert [(j['step'],j['hit']) for j in r[7:9]]==[(13,'watch n if n == 2'),(14,'branch')]
assert 'hit breakpoint 1, branch\n' in r[2]['output']
"#,
    );
    let shown = human(FLOW, BUDGET, "watch x; branch; branch; rbranch; rbranch");
    counts(
        &shown,
        &[
            ("hit branch\n", 2),
            ("hit watch x\n", 2),
            ("step 3 / 22 running", 1),
            ("step 2 / 22 running", 2),
            ("step 1 / 22 running", 1),
        ],
    );
}

#[test]
fn debug_branch_and_rbranch_finish_a_branchless_trace_without_a_hit() {
    for source in [PLAIN, NESTED] {
        script(
            source,
            &[],
            "rbranch; branch; branch; rbranch; rbranch; goto prev",
            r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
t=r[0]['total_steps']
assert [j['step'] for j in r[1:]]==[0,t,t,0,0,t]
assert [j['phase'] for j in r[1:]]==['entry','completed','completed','entry','entry','completed']
assert all(j['hit'] is None and j['stop'] is None for j in r[1:])
assert r[4]['vars']==r[0]['vars']
"#,
        );
    }
    let shown = human(PLAIN, &[], "branch; rbranch");
    counts(
        &shown,
        &[
            ("step 2 / 2 completed", 1),
            ("step 0 / 2 entry", 2),
            ("hit ", 0),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_call_runs_forward_to_each_call_and_uncall() {
    script(
        FLOW,
        BUDGET,
        "call; CALL; Call; call",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [(j['step'],j['hit'],j['last']['op']) for j in r[1:]]==[(1,'call','call'),(17,'uncall','uncall'),(22,None,'return'),(22,None,'return')]
assert [len(j['backtrace']) for j in r[1:3]]==[2,2] and r[2]['backtrace'][1]['dir']=='backward'
assert r[3]['phase']=='completed' and all('audit' not in j for j in r[1:])
assert 'hit call\n' in r[1]['output'] and 'hit uncall\n' in r[2]['output'] and 'hit ' not in r[3]['output']
"#,
    );
    script(
        NESTED,
        &[],
        "call; call; call; call; call",
        r#"
assert [(j['step'],j['hit']) for j in r[1:]]==[(1,'call'),(2,'call'),(6,'uncall'),(7,'uncall'),(12,None)]
assert [j['last']['proc'] for j in r[1:5]]==['main','outer','main','outer']
assert [j['last']['dir'] for j in r[1:5]]==['forward','forward','forward','backward']
"#,
    );
    script(
        NESTED,
        &["--backward"],
        "call; call; call; call; call",
        r#"
assert [(j['step'],j['hit']) for j in r[1:]]==[(2,'call'),(3,'call'),(7,'uncall'),(8,'uncall'),(12,None)]
assert [j['last']['dir'] for j in r[1:5]]==['backward','forward','backward','backward']
"#,
    );
    let shown = human(FLOW, BUDGET, "call; CALL; call");
    counts(
        &shown,
        &[
            ("step 1 / 22 running", 1),
            ("step 17 / 22 running", 1),
            ("step 22 / 22 completed", 1),
            ("last: main forward call\nhit call\n", 1),
            ("last: main forward uncall\nhit uncall\n", 1),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_rcall_runs_backward_to_the_state_before_each_call_and_uncall() {
    script(
        NESTED,
        &[],
        "rcall; goto prev; c; rcall; RCALL; Rcall; rcall; rcall; goto prev; goto prev; call",
        r#"
assert [j['ok'] for j in r[1:]]==[True,False]+[True]*9
assert r[2]['error']=='no previous step'
assert [(j['step'],j['hit']) for j in r[3:9]]==[(12,None),(6,'uncall'),(5,'uncall'),(1,'call'),(0,'call'),(0,None)]
assert [len(j['backtrace']) for j in r[4:8]]==[2,1,2,1]
assert (r[7]['phase'],r[7]['vars'],r[7]['last'])==('entry',r[0]['vars'],None)
assert [j['step'] for j in r[9:12]]==[1,0,1] and r[11]['hit']=='call'
assert all('audit' not in j for j in r[1:])
"#,
    );
    script(
        FLOW,
        BUDGET,
        "c; rcall; rcall; rcall",
        r#"
assert [(j['step'],j['hit']) for j in r[1:]]==[(22,None),(16,'uncall'),(0,'call'),(0,None)]
assert r[2]['vars']=={'x':8,'n':2} and r[3]['vars']==r[0]['vars']
"#,
    );
    let shown = human(NESTED, &[], "c; rcall; RCALL; rcall; rcall; rcall");
    counts(
        &shown,
        &[
            ("step 12 / 12 completed", 1),
            ("step 6 / 12 running", 1),
            ("step 5 / 12 running", 1),
            ("step 1 / 12 running", 1),
            ("step 0 / 12 entry", 3),
            ("hit uncall\n", 2),
            ("hit call\n", 2),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_call_and_rcall_stop_first_at_a_breakpoint_or_watch() {
    script(
        NESTED,
        &[],
        "watch x; goto 2; call; call; rcall; rcall; disable w x; goto 2; call; clear all; break leaf; call; call; rcall; disable break 1; restart; break 9; c; delete 2; rcall; break 3 if x == 3; goto 0; call; call; call",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [(j['step'],j['hit']) for j in r[3:7]]==[(3,'watch x'),(6,'uncall'),(5,'uncall'),(2,'watch x')]
assert (r[9]['step'],r[9]['hit'])==(6,'uncall')
assert [(j['step'],j['hit']) for j in r[12:15]]==[(7,'breakpoint 1, uncall'),(12,None),(8,'breakpoint 1')]
assert (r[18]['step'],r[18]['hit'])==(11,'breakpoint 2')
assert (r[20]['step'],r[20]['hit'])==(6,'uncall')
assert [(j['step'],j['hit']) for j in r[23:26]]==[(1,'call'),(2,'call'),(3,'breakpoint 3')]
assert 'hit watch x\n' in r[3]['output'] and 'hit breakpoint 1, uncall\n' in r[12]['output']
"#,
    );
    let shown = human(NESTED, &[], "watch x; goto 2; call; call; rcall; rcall");
    counts(
        &shown,
        &[
            ("hit watch x\n", 2),
            ("hit uncall\n", 2),
            ("step 3 / 12 running", 1),
            ("step 6 / 12 running", 1),
            ("step 5 / 12 running", 1),
            ("step 2 / 12 running", 2),
        ],
    );
}

#[test]
fn debug_call_and_rcall_finish_a_trace_without_calls_without_a_hit() {
    script(
        PLAIN,
        &[],
        "rcall; call; call; rcall; rcall; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['step'] for j in r[1:]]==[0,2,2,0,0,2]
assert [j['phase'] for j in r[1:]]==['entry','completed','completed','entry','entry','completed']
assert all(j['hit'] is None and j['stop'] is None for j in r[1:])
assert r[4]['vars']==r[0]['vars'] and r[2]['vars']=={'x':1}
"#,
    );
    let shown = human(PLAIN, &[], "call; rcall");
    counts(
        &shown,
        &[
            ("step 2 / 2 completed", 1),
            ("step 0 / 2 entry", 2),
            ("hit ", 0),
            ("error:", 0),
        ],
    );
}

#[test]
fn debug_branch_and_call_navigation_reject_extra_arguments() {
    script(
        FLOW,
        BUDGET,
        "step; branch 2; rbranch 1; BRANCH x; call 2; rcall pick; RCALL 1 2; branch branch; goto prev; step",
        r#"
assert [j['ok'] for j in r[1:]]==[True]+[False]*7+[True,True]
for j in r[2:9]:
 assert j['error']=='too many arguments' and j['step']==1 and j['hit'] is None and 'audit' not in j, j
assert [j['step'] for j in r[9:11]]==[0,1]
"#,
    );
    let shown = human(
        FLOW,
        BUDGET,
        "branch 2; RBRANCH 2; call 2; Rcall x y; status",
    );
    counts(
        &shown,
        &[
            ("error: too many arguments\n", 4),
            ("step 0 / 22 entry", 2),
            ("hit ", 0),
        ],
    );
}

#[test]
fn debug_branch_and_call_navigation_repeat_on_empty_input() {
    let shown = typed(
        FLOW,
        BUDGET,
        "branch\n\n\nrbranch\n\ncall\n\n\nrcall\n\n\nquit\n",
    );
    counts(
        &shown,
        &[
            ("step 2 / 22 running", 1),
            ("step 4 / 22 running", 1),
            ("step 6 / 22 running", 1),
            ("step 5 / 22 running", 1),
            ("step 3 / 22 running", 1),
            ("step 17 / 22 running", 1),
            ("step 22 / 22 completed", 2),
            ("step 16 / 22 running", 1),
            ("step 0 / 22 entry", 3),
            ("hit branch\n", 5),
            ("hit uncall\n", 2),
            ("hit call\n", 1),
            ("bye\n", 1),
            ("error:", 0),
        ],
    );
    let lines = typed(
        FLOW,
        &[BUDGET, &["--json"]].concat(),
        "BRANCH\n\nRBRANCH\n\nCALL\n\nRCALL\n\n",
    );
    check(
        &lines,
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['command'] for j in r[1:]]==['BRANCH','BRANCH','RBRANCH','RBRANCH','CALL','CALL','RCALL','RCALL']
assert [(j['step'],j['hit']) for j in r[1:]]==[(2,'branch'),(4,'branch'),(3,'branch'),(1,'branch'),(17,'uncall'),(22,None),(16,'uncall'),(0,'call')]
"#,
    );
}

#[test]
fn debug_branches_lists_every_branch_step() {
    script(
        FLOW,
        BUDGET,
        "branches; BRANCHES; Branches",
        r#"
assert all(j['ok'] for j in r[1:])
a=r[1]['audit']
assert (a['command'],a['target'],a['count'])==('branches',None,10)
assert set(a)=={'command','target','count','events'}
assert [(e['step'],e['proc'],e['dir'],e['op'],e['depth']) for e in a['events']]==[
 (2,'pick','forward','branch',1),(4,'pick','forward','branch',1),
 (6,'main','forward','branch',0),(8,'main','forward','branch',0),(10,'main','forward','branch',0),
 (12,'main','forward','branch',0),(14,'main','forward','branch',0),(16,'main','forward','branch',0),
 (18,'pick','backward','branch',1),(20,'pick','backward','branch',1)]
assert all(set(e)=={'step','proc','dir','op','depth','location'} for e in a['events'])
assert [e['location'].rsplit(':',2)[1] for e in a['events']]==['3','3','6','6','6','6','6','6','3','3']
assert a['events'][0]['location']==r[0]['backtrace'][0]['file']+':3:5'
lines=r[1]['output'].split('\n')
assert lines[0]=='branches (10):' and lines[11]=='' and len(lines)==12
assert lines[1]=='  step 2: pick forward branch '+a['events'][0]['location']
assert lines[10]=='  step 20: pick backward branch '+a['events'][9]['location']
assert [l for l in lines[1:11]]==['  step %d: %s %s branch %s'%(e['step'],e['proc'],e['dir'],e['location']) for e in a['events']]
assert r[2]['audit']==a==r[3]['audit'] and r[2]['output']==r[1]['output']==r[3]['output']
assert all(j['step']==0 and j['hit'] is None for j in r[1:])
"#,
    );
    let shown = human(FLOW, BUDGET, "branches");
    counts(
        &shown,
        &[
            ("branches (10):\n  step 2: pick forward branch ", 1),
            (":3:5\n  step 4: pick forward branch ", 1),
            ("\n  step 6: main forward branch ", 1),
            ("\n  step 16: main forward branch ", 1),
            ("\n  step 18: pick backward branch ", 1),
            ("\n  step 20: pick backward branch ", 1),
            (" branch ", 10),
        ],
    );
}

#[test]
fn debug_branches_follows_a_backward_run_and_a_run_without_a_source_map() {
    script(
        FLOW,
        &["--budget", "8", "--backward", "--store", "8,2"],
        "branches; branches pick",
        r#"
assert all(j['ok'] for j in r[1:])
a=r[1]['audit']
assert a['count']==10 and [e['proc'] for e in a['events']]==['pick']*2+['main']*6+['pick']*2
assert [e['dir'] for e in a['events']]==['forward']*2+['backward']*6+['backward']*2
assert (r[2]['audit']['target'],r[2]['audit']['count'])==('pick',4)
assert r[1]['output'].startswith('branches (10):\n  step ')
"#,
    );
    script(
        FLOW,
        &["--budget", "8", "--opt"],
        "branches; branches main",
        r#"
assert all(j['ok'] for j in r[1:])
a=r[1]['audit']
assert a['count']>0 and all(e['location'] is None and e['op']=='branch' for e in a['events'])
assert r[1]['output'].count(' branch source unavailable\n')==a['count']
assert r[2]['audit']['target']=='main' and all(e['proc']=='main' for e in r[2]['audit']['events'])
"#,
    );
}

#[test]
fn debug_branches_filters_by_the_procedure_that_branches() {
    script(
        FLOW,
        BUDGET,
        "branches pick; branches main; branches nope; branches a b; branches PICK; branches pick main; BRANCHES Main",
        r#"
a=[j.get('audit') for j in r]
assert (a[1]['command'],a[1]['target'],a[1]['count'],[e['step'] for e in a[1]['events']])==('branches','pick',4,[2,4,18,20])
assert all(e['proc']=='pick' and e['depth']==1 and e['op']=='branch' for e in a[1]['events'])
assert [e['dir'] for e in a[1]['events']]==['forward','forward','backward','backward']
assert (a[2]['target'],a[2]['count'],[e['step'] for e in a[2]['events']])==('main',6,[6,8,10,12,14,16])
assert all(e['proc']=='main' and e['depth']==0 and e['dir']=='forward' for e in a[2]['events'])
assert r[1]['output'].startswith('branches in pick (4):\n  step 2: pick forward branch ')
assert r[1]['output'].count('\n')==5 and 'main' not in r[1]['output']
assert r[2]['output'].startswith('branches in main (6):\n  step 6: main forward branch ')
assert r[2]['output'].count('\n')==7 and 'pick' not in r[2]['output']
assert [j['ok'] for j in r[1:]]==[True,True,False,False,False,False,False]
assert r[3]['error']=='unknown procedure `nope`' and r[5]['error']=='unknown procedure `PICK`'
assert r[7]['error']=='unknown procedure `Main`'
assert r[4]['error']==r[6]['error']=='expected at most one procedure'
assert all('audit' not in j for j in r[3:])
assert all(j['step']==0 for j in r[1:])
"#,
    );
    let shown = human(
        FLOW,
        BUDGET,
        "branches pick; branches main; branches nope; branches a b",
    );
    counts(
        &shown,
        &[
            ("branches in pick (4):\n  step 2: pick forward branch ", 1),
            ("\n  step 20: pick backward branch ", 1),
            ("branches in main (6):\n  step 6: main forward branch ", 1),
            ("error: unknown procedure `nope`\n", 1),
            ("error: expected at most one procedure\n", 1),
            (" branch ", 10),
        ],
    );
}

#[test]
fn debug_branches_reports_a_trace_and_a_procedure_without_branches() {
    script(
        NESTED,
        &[],
        "branches; branches leaf; branches main; branches pick",
        r#"
assert r[1]['output']=='no branches\n' and r[1]['audit']=={'command':'branches','target':None,'count':0,'events':[]}
assert r[2]['output']=='no branches in leaf\n' and r[2]['audit']=={'command':'branches','target':'leaf','count':0,'events':[]}
assert r[3]['output']=='no branches in main\n' and r[3]['audit']['target']=='main'
assert not r[4]['ok'] and r[4]['error']=='unknown procedure `pick`'
"#,
    );
    script(
        "x\nprocedure leaf\n x += 3\nprocedure main\n call leaf;\n if x == 0 then skip else x += 1 fi x == 0\n",
        &[],
        "branches; branches leaf; branches main",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[1]['audit']['count']==2 and all(e['proc']=='main' for e in r[1]['audit']['events'])
assert r[2]['output']=='no branches in leaf\n' and r[2]['audit']['count']==0
assert r[3]['audit']['events']==r[1]['audit']['events'] and r[3]['output'].startswith('branches in main (2):\n')
"#,
    );
    script(
        FLOW,
        &["--budget", "8", "--max-events", "3"],
        "branches; branches main",
        r#"
assert r[1]['ok'] and r[1]['truncated'] and [e['step'] for e in r[1]['audit']['events']]==[2]
assert r[2]['output']=='no branches in main\n'
"#,
    );
    let shown = human(NESTED, &[], "branches; branches leaf; branches pick");
    counts(
        &shown,
        &[
            ("no branches\n", 1),
            ("no branches in leaf\n", 1),
            ("error: unknown procedure `pick`\n", 1),
            ("branches (", 0),
        ],
    );
}

#[test]
fn debug_branches_is_read_only_and_keeps_prev() {
    script(
        FLOW,
        BUDGET,
        "display x; break 7; mark a; branch; goto 5; branches; branches pick; branches nope; branches a b; goto prev; branches; goto prev; breaks; marks",
        r#"
assert [j['step'] for j in r[1:]]==[0,0,0,2,5,5,5,5,5,2,2,5,5,5]
for j in r[6:10]:
 assert (j['hit'],j['vars'],j['backtrace'],j['phase'])==(r[5]['hit'],r[5]['vars'],r[5]['backtrace'],r[5]['phase']), j
 assert 'displays:' not in j.get('output',''), j
assert r[4]['hit']=='branch' and r[11]['hit'] is None
assert r[13]['output']=='breakpoints:\n  1: line 7\n' and r[14]['audit']['marks']==[{'name':'a','step':0}]
"#,
    );
    let shown = human(
        FLOW,
        BUDGET,
        "branch; goto 5; branches pick; goto prev; branches; goto prev",
    );
    counts(
        &shown,
        &[
            ("branches in pick (4):\n", 1),
            ("branches (10):\n", 1),
            ("step 2 / 22 running", 2),
            ("step 5 / 22 running", 2),
            ("hit branch\n", 1),
        ],
    );
}

#[test]
fn debug_branches_does_not_repeat_on_empty_input() {
    let shown = typed(
        FLOW,
        BUDGET,
        "branch\nbranches\n\nbranches pick\n\nBRANCHES main\n\nbranches nope\n\nquit\n",
    );
    counts(
        &shown,
        &[
            ("branches (10):\n", 1),
            ("branches in pick (4):\n", 1),
            ("branches in main (6):\n", 1),
            ("error: unknown procedure `nope`\n", 1),
            ("step 2 / 22 running", 1),
            ("step 4 / 22 running", 1),
            ("step 6 / 22 running", 1),
            ("step 8 / 22 running", 1),
            ("step 10 / 22 running", 1),
            ("hit branch\n", 5),
            ("bye\n", 1),
        ],
    );
    let shown = typed(FLOW, BUDGET, "branches\n\nbranches pick\n\nquit\n");
    counts(
        &shown,
        &[
            ("branches (10):\n", 1),
            ("branches in pick (4):\n", 1),
            ("step 0 / 22 entry", 3),
        ],
    );
}

#[test]
fn debug_v12_help_documents_the_commands_and_keeps_the_older_lines() {
    let shown = human(FLOW, BUDGET, "help");
    for needle in [
        "branch, rbranch: run to the next or previous branch step (hit branch).\n",
        "call, rcall: run to the next or previous call or uncall step (hit call or hit\nuncall). They repeat on empty input, and a breakpoint or watch stops them first.\n",
        "branches [PROC]: list every branch step of the trace, or only those in PROC.\n",
        "branches does not move the cursor, change prev, or repeat on empty input.\n",
        "step/s [N], back/b [N], next/n [N], rnext/rn [N]",
        "io, rio: run to the next or previous input or output step (hit in or hit out).",
        "calls [PROC]: list every call and uncall step of the trace with the procedure it\nenters, or only the steps that enter PROC (a name that procs lists).",
        "clear and calls do not move the cursor, change prev, or repeat on empty input.\n",
    ] {
        assert!(shown.contains(needle), "{needle}: {shown}");
    }
    script(
        FLOW,
        BUDGET,
        "help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step']==0 and r[1]['output']==r[2]['output']
for t in ('branch, rbranch:','call, rcall:','branches [PROC]:','branches does not move'):
 assert t in r[1]['output'], t
"#,
    );
}
