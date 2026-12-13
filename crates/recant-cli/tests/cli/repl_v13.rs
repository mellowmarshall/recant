#![doc = "`recant repl` v13 (#1786): the `:calls [PROC]` and `:branches [PROC]` lists of call/uncall sites and of `if` and loop forks, through the real binary."]

use crate::repl_v2::{json, repl};

const DEFS: &str = "x: u32; y: u32; fn leaf() { x += 1 }; \
    fn helper() { call leaf(); uncall leaf() }; \
    fn pick() { if x == 0 { y += 1 } else { y += 2 } fi x == 0 }; \
    fn count() { for k in 0..3 { y += 1 } }; \
    fn main() { call helper(); uncall leaf(); call pick(); call count(); \
    if y == 9 { x += 1 } fi x == 1 }; ";
const DEFS_OUT: &str = "defined x\ndefined y\ndefined leaf\ndefined helper\ndefined pick\n\
    defined count\ndefined main\n";
const CALLS: &str = "calls (6):\n  main: call helper\n  main: uncall leaf\n  main: call pick\n  \
    main: call count\n  helper: call leaf\n  helper: uncall leaf\n";
const CALLS_LEAF: &str = "calls to leaf (3):\n  main: uncall leaf\n  helper: call leaf\n  \
    helper: uncall leaf\n";
const BRANCHES: &str = "branches (5):\n  main: if -> L0, L1\n  pick: if -> L0, L1\n  \
    count: if -> L0, L1\n  count: loop -> L6, L7\n  count: if -> L8, L9\n";
const COUNT: &str = "branches in count (3):\n  count: if -> L0, L1\n  count: loop -> L6, L7\n  \
    count: if -> L8, L9\n";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";

#[doc = "The output of `commands` after the definitions of `DEFS`."]
fn session(commands: &str) -> String {
    let out = repl(&[], &format!("{DEFS}{commands}"));
    out.strip_prefix(DEFS_OUT)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

#[test]
fn repl_v13_an_empty_session_has_no_sites_and_no_main() {
    assert_eq!(
        repl(
            &[],
            ":calls; :branches; :calls main; :branches main; x: u32; :calls; :branches; \
             :calls x"
        ),
        "no calls\nno branches\nerror: unknown procedure `main`\n\
         error: unknown procedure `main`\ndefined x\nno calls\nno branches\n\
         error: unknown procedure `x`\n"
    );
}

#[test]
fn repl_v13_calls_lists_call_and_uncall_sites_by_callee() {
    assert_eq!(
        session(
            ":procs; :calls; :calls leaf; :calls  leaf ; :calls helper; :calls count; \
             :calls main"
        ),
        format!(
            "procedures (5):\n  main\n  leaf\n  helper\n  pick\n  count\n{CALLS}{CALLS_LEAF}\
             {CALLS_LEAF}calls to helper (1):\n  main: call helper\n\
             calls to count (1):\n  main: call count\nno calls to main\n"
        )
    );
    assert_eq!(
        repl(
            &[],
            "x: u32; fn leaf() { x += 1 }; :calls; :calls leaf; \
             fn helper() { uncall leaf() }; :calls; fn main() { call helper() }; :calls; \
             :drop main; :calls; :calls main"
        ),
        "defined x\ndefined leaf\nno calls\nno calls to leaf\ndefined helper\n\
         calls (1):\n  helper: uncall leaf\ndefined main\n\
         calls (2):\n  main: call helper\n  helper: uncall leaf\ndropped main\n\
         calls (1):\n  helper: uncall leaf\nerror: unknown procedure `main`\n"
    );
}

#[test]
fn repl_v13_branches_lists_if_and_loop_forks_by_procedure() {
    assert_eq!(
        session(
            ":branches; :branches pick; :branches count; :branches main; :branches leaf; \
             :branches helper"
        ),
        format!(
            "{BRANCHES}branches in pick (1):\n  pick: if -> L0, L1\n{COUNT}\
             branches in main (1):\n  main: if -> L0, L1\nno branches in leaf\n\
             no branches in helper\n"
        )
    );
    assert_eq!(
        repl(
            &[],
            "x: u32; i: u32; fn spin() { from i == 0 { x += 1 } loop { i += 1 } until i == 3 }; \
             :branches; fn main() { if x == 0 { call spin() } fi x == 3 }; :branches; \
             :drop main; :branches spin; :branches main"
        ),
        "defined x\ndefined i\ndefined spin\nbranches (1):\n  spin: loop -> L2, L3\n\
         defined main\nbranches (2):\n  main: if -> L0, L1\n  spin: loop -> L2, L3\n\
         dropped main\nbranches in spin (1):\n  spin: loop -> L2, L3\n\
         error: unknown procedure `main`\n"
    );
}

#[test]
fn repl_v13_opt_reaches_calls_and_branches() {
    assert_eq!(
        session(
            ":opt on; :calls; :calls leaf; :branches; :branches count; :opt off; :calls; \
             :branches"
        ),
        format!("opt is on\n{CALLS}{CALLS_LEAF}{BRANCHES}{COUNT}opt is off\n{CALLS}{BRANCHES}")
    );
}

#[test]
fn repl_v13_errors_name_the_procedure_or_the_usage() {
    assert_eq!(
        session(
            ":calls nope; :branches nope; :calls Leaf; :branches x; :calls a b; \
             :branches a b; :calls leaf helper; :branches pick  count; :calls leaf; \
             :branches pick"
        ),
        format!(
            "error: unknown procedure `nope`\nerror: unknown procedure `nope`\n\
             error: unknown procedure `Leaf`\nerror: unknown procedure `x`\n\
             error: expected :calls [PROC]\nerror: expected :branches [PROC]\n\
             error: expected :calls [PROC]\nerror: expected :branches [PROC]\n{CALLS_LEAF}\
             branches in pick (1):\n  pick: if -> L0, L1\n"
        )
    );
    assert_eq!(
        repl(
            &[],
            ":calls a b; :branches a b; fn main() { call gone() }; :calls a b"
        ),
        "error: expected :calls [PROC]\nerror: expected :branches [PROC]\n\
         error: R-WF-006 unknown-procedure: no procedure `gone` (R-WF)\n\
         error: expected :calls [PROC]\n"
    );
}

#[test]
fn repl_v13_calls_and_branches_change_nothing() {
    let status = "items: 7, vars: 2, arrays: 0, runs: 1, undo: 8, redo: 1, marks: 1\n";
    let store = "x = 4294967295 (0xffffffff)\ny = 5 (0x00000005)\n";
    let seen = format!("{status}{LIMITS}{store}k  (7 items, 1 runs)\n  1: fn main\n");
    assert_eq!(
        session(
            ":run; :set x 9; :undo; :mark k; :status; :store; :marks; :history; :calls; \
             :calls leaf; :branches; :branches count; :calls a b; :branches a b; \
             :calls nope; :branches nope; :status; :store; :marks; :history; :items; :redo; \
             :store; :undo; :back; :store"
        ),
        format!(
            "x: 0 -> 4294967295 (0xffffffff)\ny: 0 -> 5 (0x00000005)\nx = 9 (0x00000009)\n\
             undone\nmarked k (7 items)\n{seen}{CALLS}{CALLS_LEAF}{BRANCHES}{COUNT}\
             error: expected :calls [PROC]\nerror: expected :branches [PROC]\n\
             error: unknown procedure `nope`\nerror: unknown procedure `nope`\n{seen}\
             declarations:\n  x: u32\n  y: u32\nitems:\n  fn leaf() {{ x += 1 }}\n  \
             fn helper() {{ call leaf(); uncall leaf() }}\n  \
             fn pick() {{ if x == 0 {{ y += 1 }} else {{ y += 2 }} fi x == 0 }}\n  \
             fn count() {{ for k in 0..3 {{ y += 1 }} }}\n  \
             fn main() {{ call helper(); uncall leaf(); call pick(); call count(); \
             if y == 9 {{ x += 1 }} fi x == 1 }}\nredone\nx = 9 (0x00000009)\n\
             y = 5 (0x00000005)\nundone\nx: 4294967295 -> 0 (0x00000000)\n\
             y: 5 -> 0 (0x00000000)\nx = 0 (0x00000000)\ny = 0 (0x00000000)\n"
        )
    );
}

#[test]
fn repl_v13_json_calls_and_branches_fields() {
    json(
        &repl(
            &["--json"],
            &format!(
                ":calls; :branches; :calls main; :branches main; {DEFS}:calls; :branches; \
                 :calls leaf; :branches count; :calls main; :branches leaf; :opt on; :calls; \
                 :branches; :calls leaf; :branches count; :opt off; :calls a b; \
                 :branches a b; :calls nope; :branches nope; :drop main; :calls; :branches"
            ),
        ),
        "c=[j for j in r if j.get('kind')=='calls']\n\
         b=[j for j in r if j.get('kind')=='branches']\n\
         cv=lambda j:[(s['proc'],s['op'],s['callee']) for s in j['sites']]\n\
         bv=lambda j:[(s['proc'],s['kind'],s['then'],s['else']) for s in j['sites']]\n\
         f=lambda j:(j['target'],j['count'],j['opt'],j['sites'],j['text'])\n\
         assert f(c[0])==(None,0,False,[],'no calls\\n'), c[0]\n\
         assert f(b[0])==(None,0,False,[],'no branches\\n'), b[0]\n\
         assert c[1]['ok'] is False and c[1]['error']=='unknown procedure `main`'\n\
         assert b[1]['ok'] is False and b[1]['error']=='unknown procedure `main`'\n\
         calls=[('main','call','helper'),('main','uncall','leaf'),('main','call','pick'),\
         ('main','call','count'),('helper','call','leaf'),('helper','uncall','leaf')]\n\
         leaf=[calls[1]]+calls[4:]\n\
         loop=[('count','if','L0','L1'),('count','loop','L6','L7'),('count','if','L8','L9')]\n\
         forks=[('main','if','L0','L1'),('pick','if','L0','L1')]+loop\n\
         assert cv(c[2])==calls and (c[2]['target'],c[2]['count'])==(None,6), c[2]\n\
         assert bv(b[2])==forks and (b[2]['target'],b[2]['count'])==(None,5), b[2]\n\
         assert cv(c[3])==leaf and (c[3]['target'],c[3]['count'])==('leaf',3), c[3]\n\
         assert bv(b[3])==loop and (b[3]['target'],b[3]['count'])==('count',3), b[3]\n\
         assert c[2]['text']=='calls (6):\\n'+''.join('  %s: %s %s\\n'%s for s in calls)\n\
         assert c[3]['text']=='calls to leaf (3):\\n'+''.join('  %s: %s %s\\n'%s for s in leaf)\n\
         assert b[2]['text']=='branches (5):\\n'+''.join('  %s: %s -> %s, %s\\n'%s for s in forks)\n\
         assert b[3]['text']=='branches in count (3):\\n'+''.join('  %s: %s -> %s, %s\\n'%s for s in loop)\n\
         assert f(c[4])==('main',0,False,[],'no calls to main\\n'), c[4]\n\
         assert f(b[4])==('leaf',0,False,[],'no branches in leaf\\n'), b[4]\n\
         assert [cv(j) for j in c[5:7]]==[calls,leaf] and [bv(j) for j in b[5:7]]==[forks,loop]\n\
         assert [j['opt'] for j in c[2:7]]==[False,False,False,True,True]\n\
         assert [j['opt'] for j in b[2:7]]==[False,False,False,True,True]\n\
         good=c[:1]+c[2:7]+c[9:]+b[:1]+b[2:7]+b[9:]\n\
         assert all(j['ok'] is True and 'value' not in j for j in good)\n\
         assert all(type(j['count']) is int and j['count']==len(j['sites']) for j in good)\n\
         assert all(set(s)=={'proc','op','callee'} for j in c if j['ok'] for s in j['sites'])\n\
         assert all(set(s)=={'proc','kind','then','else'} for j in b if j['ok'] for s in j['sites'])\n\
         assert [j['error'] for j in c[7:9]]==['expected :calls [PROC]','unknown procedure `nope`']\n\
         assert [j['error'] for j in b[7:9]]==['expected :branches [PROC]','unknown procedure `nope`']\n\
         bad=[c[1],b[1]]+c[7:9]+b[7:9]\n\
         assert all(j['ok'] is False for j in bad)\n\
         assert all(k not in j for j in bad for k in ('sites','count','target','opt'))\n\
         assert cv(c[9])==calls[4:] and bv(b[9])==forks[1:]\n\
         assert all(j['store']==c[2]['store'] for j in c[2:]+b[2:])\n\
         assert len(c)==10 and len(b)==10",
    );
}

#[test]
fn repl_v13_help_lists_calls_and_branches() {
    let help = repl(&[], ":help");
    for line in [
        "  :calls [PROC]        list the call and uncall sites of the session by calling\n",
        "                       procedure, in the order of :procs, or only those that call\n",
        "                       PROC (optimized with :opt on); nothing is changed\n",
        "  :branches [PROC]     list the if and loop branches of the session, or only those\n",
        "                       of PROC, each with the labels it goes to when its condition\n",
        "                       is true and false, as :mir names them; nothing is changed\n",
        "  :parks               list the park, parkz, wake and wakez sites of the session by\n",
        "  :ios                 list the in_exch, in_end and out_commit sites of the session and\n",
        "                       their inverses, as :parks lists its sites; nothing is changed\n",
        "  :items | :list       list the session's imports and definitions\n",
        "  :quit | :q           leave\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
