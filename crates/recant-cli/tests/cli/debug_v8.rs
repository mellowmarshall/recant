#![doc = "`recant debug` v8 (#1683): navigation that does not move keeps `prev`, `init` and `now` step references in `goto` and `diff`, case-insensitive sub-keywords, and `display m[ADDR]` range errors, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const THERMO: &str = "a b x z\nprocedure main\n a += 3;\n b += a;\n burn a;\n park x;\n parkz z;\n a += 5;\n wakez z;\n wake x;\n burn a;\n b += 1\n";

const MEM: &str =
    "x a z\nprocedure main\n x += 2; x <=> m[a]; park x; parkz z; wakez z; wake x; a += 1\n";

#[test]
fn debug_navigation_that_does_not_move_keeps_prev_unset() {
    script(
        THERMO,
        &[],
        "back; b 3; rcontinue; runtil a == 9; restart; goto 0; goto now; goto init; rnext; rburn; rpark; goto prev; diff prev; continue; goto prev; goto prev",
        r#"
e=[j.get('error') for j in r]
assert all(j['ok'] and j['step']==0 and j['hit'] is None for j in r[1:12]), r[1:12]
assert e[12]==e[13]=='no previous step' and r[12]['step']==r[13]['step']==0
assert r[14]['step']==r[14]['total_steps']==11 and r[14]['phase']=='completed'
assert (r[15]['step'],r[16]['step'])==(0,11)
"#,
    );
}

#[test]
fn debug_navigation_that_does_not_move_keeps_an_earlier_prev() {
    script(
        THERMO,
        &[],
        "step 2; restart; back; rcontinue; runtil a == 9; restart; goto INIT; goto 0; goto prev; goto prev; continue; step; s 4; next; continue; until a == 99; burn; park; goto NOW; goto 11; goto prev; goto 5; goto 5; goto now; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert (r[1]['step'],r[2]['step'])==(2,0)
assert all(j['step']==0 and j['hit'] is None for j in r[3:9]), r[3:9]
assert (r[9]['step'],r[10]['step'],r[11]['step'])==(2,0,11)
assert all(j['step']==11 and j['hit'] is None for j in r[12:21]), r[12:21]
assert r[21]['step']==0
assert [r[i]['step'] for i in (22,23,24,25)]==[5,5,5,0]
"#,
    );
}

#[test]
fn debug_navigation_stopped_by_a_hit_still_sets_prev() {
    script(
        THERMO,
        &[],
        "step 2; restart; break 4; watch b; continue; goto prev; goto 2; until a == 99; goto prev; rcontinue; goto prev; runtil a == 99; goto prev; goto 11; continue; until a == 99; goto prev; back; goto prev; delete 1; unwatch b; goto 3; burn; goto prev; goto 9; rburn; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert (r[5]['step'],r[5]['hit'],r[6]['step'])==(2,'breakpoint 1, watch b',0)
assert r[7]['step']==2 and (r[8]['step'],r[8]['hit'],r[9]['step'])==(10,'watch b',2)
assert (r[10]['step'],r[10]['hit'],r[11]['step'])==(1,'breakpoint 1, watch b',2)
assert (r[12]['step'],r[12]['hit'],r[13]['step'])==(1,'breakpoint 1, watch b',2)
assert [r[i]['step'] for i in (14,15,16,17)]==[11,11,11,2]
assert (r[18]['step'],r[19]['step'])==(1,2)
assert r[22]['step']==3 and (r[23]['hit'],r[24]['step'])==('burn',3) and r[23]['step']>3
assert r[25]['step']==9 and (r[26]['hit'],r[27]['step'])==('burn',9) and r[26]['step']<9
"#,
    );
}

#[test]
fn debug_init_and_now_resolve_in_goto_and_diff() {
    script(
        MEM,
        &["--store", "3,0,0 m 9,8"],
        "step 4; diff init; diff INIT; diff 0; diff now; diff NOW; diff init now; diff INIT NOW; diff now init; diff Now Init; diff 4 0; diff now now; goto now; goto NOW; goto init; diff now; goto prev; goto INIT; goto Init; goto prev; step; diff prev now; diff prev; goto init now; diff init now 3; goto @Init; goto initial; goto nowhere",
        r#"
o=[j.get('output') for j in r]
a=[j.get('audit') for j in r]
e=[j.get('error') for j in r]
assert r[1]['step']==4 and o[2]==o[3]==o[4]==o[7]==o[8] and a[2]==a[3]==a[4]==a[7]==a[8]
assert o[2].startswith('diff step 0 -> step 4\n') and (a[2]['from'],a[2]['to'])==(0,4)
assert o[5]==o[6]==o[12]=='diff step 4 -> step 4\nno differences\n'
assert o[9]==o[10]==o[11] and a[9]==a[10]==a[11] and (a[9]['from'],a[9]['to'])==(4,0)
for j in r[2:14]:
 assert j['ok'] and (j['step'],j['vars'],j['memory'],j['parks'])==(4,r[1]['vars'],r[1]['memory'],r[1]['parks']), j
assert r[14]['step']==4 and r[15]['step']==0 and o[16]=='diff step 0 -> step 0\nno differences\n'
assert (r[15]['vars'],r[15]['memory'],r[15]['parks'])==(r[0]['vars'],r[0]['memory'],r[0]['parks'])
assert [r[i]['step'] for i in (17,18,19,20,21)]==[4,0,0,4,5]
assert o[22]==o[23] and a[22]==a[23] and (a[22]['from'],a[22]['to'])==(4,5)
assert e[24]=='expected one argument' and e[25]=='expected diff STEP_A [STEP_B]'
assert e[26]=='no mark `Init`'
assert e[27]=='expected an unsigned integer, got `initial`' and e[28]=='expected an unsigned integer, got `nowhere`'
assert all(j['step']==5 for j in r[21:])
"#,
    );
}

#[test]
fn debug_marks_named_init_and_now_do_not_collide_with_the_references() {
    script(
        THERMO,
        &[],
        "goto @init; goto @now; step 3; mark init; step 2; mark now; step 2; marks; goto @init; goto @now; goto init; goto now; diff @init @now; diff init now; diff @init; diff @now init; goto @INIT; unmark init; goto @init; goto init; unmark now; diff @now; diff now",
        r#"
o=[j.get('output') for j in r]
a=[j.get('audit') for j in r]
e=[j.get('error') for j in r]
assert e[1]=='no mark `init`' and e[2]=='no mark `now`'
assert o[4]=='marked init at step 3\n' and o[6]=='marked now at step 5\n' and r[7]['step']==7
assert o[8]=='marks:\n  init: step 3\n  now: step 5\n'
assert [r[i]['step'] for i in (9,10,11,12)]==[3,5,0,0]
assert (a[13]['from'],a[13]['to'])==(3,5) and (a[14]['from'],a[14]['to'])==(0,0)
assert (a[15]['from'],a[15]['to'])==(3,0) and (a[16]['from'],a[16]['to'])==(5,0)
assert e[17]=='no mark `INIT`' and o[18]=='unmarked init\n' and e[19]=='no mark `init`'
assert r[20]['ok'] and r[20]['step']==0 and e[22]=='no mark `now`'
assert o[23]=='diff step 0 -> step 0\nno differences\n'
"#,
    );
}

#[test]
fn debug_sub_keywords_ignore_case_in_every_branch() {
    script(
        THERMO,
        &[],
        "break 4 IF a == 3; watch b IF b == 3; display a; DISABLE BREAK 1; DISABLE WATCH b; DISABLE DISPLAY 1; breaks; watches; displays; continue; restart; ENABLE B 1; ENABLE W b; ENABLE D 1; breaks; watches; displays; continue; Disable b 1; disable Watch b; Disable d 1; continue; restart; enable Break 1; Enable w b; enable Display 1; BREAK 8 If a == 5; WATCH a iF a == 5; continue; continue; DISABLE BREAKS 1; ENABLE X 1; disable BREAK; break 4 WHEN a == 3; watch b IFF b == 3; break 4 IF",
        r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert o[1]=='breakpoint 1: 4 if a == 3\n' and o[2]=='watch b if b == 3\n'
assert o[4:7]==['disabled breakpoint 1\n','disabled watch b\n','disabled display 1\n']
assert o[7]=='breakpoints:\n  1: line 4 if a == 3 [disabled]\n'
assert o[8]=='watches:\n  b if b == 3 [disabled]\n' and o[9]=='displays:\n  1: a [disabled]\n'
assert (r[10]['step'],r[10]['hit'])==(11,None) and 'displays:' not in o[10]
assert r[10]['displays']==[{'id':1,'target':'a','format':None,'enabled':False,'value':None}]
assert o[12:15]==['enabled breakpoint 1\n','enabled watch b\n','enabled display 1\n']
assert o[15]=='breakpoints:\n  1: line 4 if a == 3\n'
assert o[16]=='watches:\n  b if b == 3\n' and o[17]=='displays:\n  1: a\n'
assert (r[18]['step'],r[18]['hit'])==(2,'breakpoint 1, watch b if b == 3')
assert 'displays:\n  1: a = 3 (0x00000003)\n' in o[18] and r[18]['displays'][0]['enabled']
assert o[19:22]==['disabled breakpoint 1\n','disabled watch b\n','disabled display 1\n']
assert (r[22]['step'],r[22]['hit'])==(11,None)
assert o[24:27]==['enabled breakpoint 1\n','enabled watch b\n','enabled display 1\n']
assert o[27]=='breakpoint 2: 8 if a == 5\n' and o[28]=='watch a if a == 5\n'
assert (r[29]['step'],r[29]['hit'])==(2,'breakpoint 1, watch b if b == 3')
assert r[30]['hit']=='breakpoint 2, watch a if a == 5' and r[30]['vars']['a']==5
assert e[31]=='expected disable break|b ID | watch|w TARGET | display|d ID'
assert e[32]=='expected enable break|b ID | watch|w TARGET | display|d ID' and e[33]==e[31]
assert e[34]==e[36]=='expected break LINE|PROC [if LHS OP RHS]'
assert e[35]=='expected watch TARGET [if LHS OP RHS]'
"#,
    );
}

#[test]
fn debug_display_memory_word_range_errors_match_the_address() {
    script(
        MEM,
        &["--store", "3,0,0 m 9,8"],
        "display m[2]; display m[99]; display/x m[2]; p/x m[2]; display/x m[99]; p/x m[99]; displays; display m[1]; display/x m[1]; p/x m[1]",
        r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert e[1]==e[2]=='memory address out of range'
assert e[3]==e[4]=='memory address `m[2]` is out of range'
assert e[5]==e[6]=='memory address `m[99]` is out of range'
assert o[7]=='displays:\n' and all('displays' not in j for j in r[:8])
assert o[8]=='display 1: m[1]\n  1: m[1] = 8 (0x00000008)\n'
assert o[9]=='display 2: /x m[1]\n  2: m[1] = 0x00000008\n' and o[10]=='m[1] = 0x00000008\n'
"#,
    );
    script(
        THERMO,
        &[],
        "display m[0]; display m[1]; display/x m[0]; p/x m[0]; displays",
        r#"
e=[j.get('error') for j in r]
assert e[1]==e[2]=='memory address out of range'
assert e[3]==e[4]=='memory address `m[0]` is out of range'
assert r[5]['output']=='displays:\n'
"#,
    );
}

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v8.rc", source);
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

fn steps(shown: &str) -> Vec<&str> {
    shown
        .lines()
        .filter_map(|l| l.strip_prefix("step "))
        .filter_map(|l| l.split(' ').next())
        .collect()
}

#[test]
fn debug_v8_human_output_keeps_prev_and_resolves_init_and_now() {
    let shown = human(
        THERMO,
        &[],
        "back; restart; goto NOW; step 2; back 9; rcontinue; goto init; continue; continue; until a == 99; goto now; goto prev; goto prev; diff INIT now; diff NOW",
    );
    assert_eq!(
        steps(&shown),
        [
            "0", "0", "0", "0", "2", "0", "0", "0", "11", "11", "11", "11", "0", "11"
        ],
        "{shown}"
    );
    assert!(!shown.contains("no previous step"), "{shown}");
    assert!(shown.contains("diff step 0 -> step 11\n"), "{shown}");
    assert!(
        shown.contains("diff step 11 -> step 11\nno differences\n"),
        "{shown}"
    );
    let shown = human(THERMO, &[], "back; restart; goto now; goto prev");
    assert_eq!(steps(&shown), ["0", "0", "0", "0"], "{shown}");
    assert_eq!(shown.matches("no previous step").count(), 1, "{shown}");
}

#[test]
fn debug_v8_human_output_accepts_upper_case_sub_keywords_and_reports_display_errors() {
    let shown = human(
        MEM,
        &["--store", "3,0,0 m 9,8"],
        "break 3 IF x == 5; watch x IF x == 5; display m[0]; DISABLE BREAK 1; DISABLE WATCH x; DISABLE DISPLAY 1; breaks; watches; displays; ENABLE B 1; ENABLE W x; ENABLE D 1; breaks; watches; displays; display m[2]; display/x m[2]; p/x m[2]",
    );
    for needle in [
        "breakpoint 1: 3 if x == 5\n",
        "watch x if x == 5\n",
        "display 1: m[0]\n  1: m[0] = 9 (0x00000009)\n",
        "disabled breakpoint 1\n",
        "disabled watch x\n",
        "disabled display 1\n",
        "breakpoints:\n  1: line 3 if x == 5 [disabled]\n",
        "watches:\n  x if x == 5 [disabled]\n",
        "displays:\n  1: m[0] [disabled]\n",
        "enabled breakpoint 1\n",
        "enabled watch x\n",
        "enabled display 1\n",
        "breakpoints:\n  1: line 3 if x == 5\n",
        "watches:\n  x if x == 5\n",
        "displays:\n  1: m[0]\n",
    ] {
        assert_eq!(shown.matches(needle).count(), 1, "{needle}: {shown}");
    }
    assert_eq!(
        shown.matches("memory address out of range").count(),
        1,
        "{shown}"
    );
    assert_eq!(
        shown
            .matches("memory address `m[2]` is out of range")
            .count(),
        2,
        "{shown}"
    );
    assert!(!shown.contains("memory range out of bounds"), "{shown}");
}

#[test]
fn debug_v8_help_names_init_now_and_kept_prev() {
    let shown = human(THERMO, &[], "help");
    for needle in [
        "goto STEP|@NAME|prev, restart",
        "diff STEP_A|@NAME|prev [STEP_B|@NAME|prev]",
        "@NAME is the step marked NAME; restart keeps marks.",
        "goto prev goes back and forth.",
        "A navigation command that does not move the cursor keeps prev.",
        "init is step 0 and now is the cursor step (INIT and NOW also work) in goto and\ndiff; a mark named init or now is @init or @now.",
        "Sub-keywords ignore case: IF in break and watch; BREAK, B, WATCH, W, DISPLAY, and\nD in disable and enable.",
    ] {
        assert!(shown.contains(needle), "{needle}: {shown}");
    }
    script(
        THERMO,
        &[],
        "help",
        r#"
assert r[1]['ok'] and 'init is step 0 and now is the cursor step' in r[1]['output']
assert 'keeps prev.' in r[1]['output'] and r[1]['step']==0
"#,
    );
}
