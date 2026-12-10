#![doc = "`recant debug` v7 (#1663): named step marks (`mark`/`marks`/`unmark`), `@NAME` and `prev` step references in `goto` and `diff`, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const THERMO: &str = "a b x z\nprocedure main\n a += 3;\n b += a;\n burn a;\n park x;\n parkz z;\n a += 5;\n wakez z;\n wake x;\n burn a;\n b += 1\n";

const MEM: &str =
    "x a z\nprocedure main\n x += 2; x <=> m[a]; park x; parkz z; wakez z; wake x; a += 1\n";

const NAMED: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
p: Pt
x: u32
fn main() {
  x += 1;
  p.x += 3;
  park x;
  p.y += 2;
  wake x;
}
";

#[test]
fn debug_marks_are_named_sorted_replaced_and_removed() {
    script(
        THERMO,
        &[],
        "marks; step 2; mark b2; MARK B2; step 3; mark b2; mark _x-1; marks; unmark B2; MARKS; mark 123; mark @a; mark a/b; mark -a; mark; mark a b; unmark; unmark a b; UNMARK B2; unmark nope; goto @; diff @; goto @nope; diff @nope 0; marks x; marks",
        r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert o[1]=='marks:\n' and r[1]['audit']=={'command':'marks','kind':'marks','marks':[]}
assert r[2]['step']==2 and o[3]=='marked b2 at step 2\n' and o[4]=='marked B2 at step 2\n'
assert r[5]['step']==5 and o[6]=='marked b2 at step 5\n' and o[7]=='marked _x-1 at step 5\n'
assert o[8]=='marks:\n  B2: step 2\n  _x-1: step 5\n  b2: step 5\n', o[8]
assert r[8]['audit']['marks']==[{'name':'B2','step':2},{'name':'_x-1','step':5},{'name':'b2','step':5}]
assert o[9]=='unmarked B2\n' and o[10]=='marks:\n  _x-1: step 5\n  b2: step 5\n'
bad='invalid mark name `{}`: start with a letter or _, then use letters, digits, _, or -'
assert e[11:15]==[bad.format(n) for n in ('123','@a','a/b','-a')], e[11:15]
assert e[15:17]==['expected mark NAME']*2 and e[17:19]==['expected unmark NAME']*2
assert e[19]=='no mark `B2`' and e[20]=='no mark `nope`'
assert e[21:23]==["empty mark name after '@'"]*2 and e[23:25]==['no mark `nope`']*2
assert e[25]=='too many arguments' and o[26]==o[10] and r[26]['audit']==r[10]['audit']
for j in r[6:]:
 assert (j['step'],j['vars'],j['parks'],j['hit'])==(5,r[5]['vars'],r[5]['parks'],None), j
"#,
    );
}

#[test]
fn debug_goto_marks_and_prev_toggle_and_failures_keep_prev() {
    script(
        THERMO,
        &[],
        "goto prev; GOTO PREV; diff prev; display a; burn; mark burned; park; mark parked; break 4; watch b; restart; goto @parked; goto @burned; goto prev; goto prev; goto Prev; marks; goto 9999; goto @nope; goto @; until nosuch == 1; p a; state; eval a == 0; diff 0; mark z; marks; unmark z; status; where; list; bt; stats; help; breaks; watches; p/x a; frobnicate; goto prev; goto prev",
        r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert e[1:4]==['no previous step']*3 and all(r[i]['step']==0 for i in (1,2,3))
assert (r[5]['step'],r[5]['hit'],r[7]['step'],r[7]['hit'])==(3,'burn',4,'park')
assert o[6]=='marked burned at step 3\n' and o[8]=='marked parked at step 4\n'
assert r[11]['step']==0
assert (r[12]['step'],r[12]['hit'])==(4,None) and 'displays:\n  1: a = 0 (0x00000000)\n' in o[12], o[12]
assert r[12]['displays'][0]['value']=='a = 0 (0x00000000)'
assert [r[i]['step'] for i in range(13,17)]==[3,4,3,4]
assert all(r[i]['hit'] is None for i in range(12,17))
assert o[17]=='marks:\n  burned: step 3\n  parked: step 4\n'
assert e[18]=='step is outside the retained trace' and e[19]=='no mark `nope`'
assert e[20]=="empty mark name after '@'" and not r[21]['ok'] and not r[38]['ok']
assert all(r[i]['ok'] for i in range(22,38)), [j for j in r[22:38] if not j['ok']]
for j in r[17:39]:
 assert (j['step'],j['vars'],j['parks'])==(4,r[16]['vars'],r[16]['parks']), j
assert r[39]['step']==3 and r[40]['step']==4
"#,
    );
}

#[test]
fn debug_until_and_runtil_set_prev_only_when_they_run() {
    script(
        THERMO,
        &["--opt"],
        "step; until b == 3; goto prev; goto prev; runtil a == 0; goto prev; until nosuch == 1; until a ==; goto prev; burn; mark b; park; diff @b; diff prev; goto @b; goto prev",
        r#"
assert [r[i]['step'] for i in range(1,7)]==[1,2,1,2,0,2]
assert r[2]['hit']=='until b == 3' and r[5]['hit']=='runtil a == 0'
assert not r[7]['ok'] and not r[8]['ok'] and r[9]['step']==0
assert (r[10]['step'],r[12]['step'])==(3,4)
assert r[13]['audit']==r[14]['audit'] and (r[13]['audit']['from'],r[13]['audit']['to'])==(3,4)
assert r[13]['audit']['kind']=='diff' and 'source unavailable' in r[15]['output']
assert (r[15]['step'],r[16]['step'])==(3,4)
"#,
    );
}

#[test]
fn debug_diff_resolves_marks_prev_and_steps() {
    script(
        MEM,
        &["--store", "3,0,0 m 9,8"],
        "step 2; mark ex; step 2; mark pk; diff @ex; diff @ex @pk; diff 0 @pk; diff @pk 0; diff prev; diff prev 0; DIFF 0 PREV; diff prev @EX; diff @ex @ex; diff; diff 1 2 3; diff @a @b @c; diff 9999 @ex; mark prev; diff @prev 0; diff prev 0; goto prev; goto @prev",
        r#"
o=[j.get('output') for j in r]
a=[j.get('audit') for j in r]
e=[j.get('error') for j in r]
assert (r[1]['step'],r[3]['step'])==(2,4)
parks='  x: 9 -> 9 (park live -> peak)\n  z: 0 -> 0 (park live -> NullZero)\n'
assert o[5]=='diff step 2 -> step 4\n'+parks and o[6]==o[5] and o[9]==o[5], o[5]
assert a[5]=={'command':'diff','kind':'diff','from':2,'to':4,'vars':[{'name':'x','before':9,'after':9,'park_before':0,'park_after':1},{'name':'z','before':0,'after':0,'park_before':0,'park_after':2}],'memory':[]}, a[5]
assert o[7]=='diff step 0 -> step 4\n  x: 3 -> 9 (park live -> peak)\n  z: 0 -> 0 (park live -> NullZero)\n  m[0]: 9 -> 5\n', o[7]
assert a[7]['memory']==[{'addr':0,'before':9,'after':5}] and (a[8]['from'],a[8]['to'])==(4,0)
assert a[8]['memory']==[{'addr':0,'before':5,'after':9}]
assert o[10]=='diff step 2 -> step 0\n  x: 9 -> 3\n  m[0]: 5 -> 9\n', o[10]
assert o[11]=='diff step 0 -> step 2\n  x: 3 -> 9\n  m[0]: 9 -> 5\n', o[11]
assert e[12]=='no mark `EX`' and o[13]=='diff step 2 -> step 2\nno differences\n'
assert e[14:17]==['expected diff STEP_A [STEP_B]']*3 and e[17]=='step is outside the retained trace'
assert o[18]=='marked prev at step 4\n'
assert (a[19]['from'],a[19]['to'],a[20]['from'],a[20]['to'])==(4,0,2,0)
for j in r[4:21]:
 assert (j['step'],j['vars'],j['memory'],j['parks'])==(4,r[3]['vars'],r[3]['memory'],r[3]['parks']), j
assert (r[21]['step'],r[22]['step'])==(2,4)
"#,
    );
    script(
        NAMED,
        &["--named"],
        "step 2; mark m; step; diff @m; diff prev; goto @m; goto prev",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert all('named' in j for j in r)
assert r[4]['audit']['kind']=='diff' and (r[4]['audit']['from'],r[4]['audit']['to'])==(2,3)
assert r[5]['audit']==r[4]['audit']
assert {v['name']:(v['park_before'],v['park_after']) for v in r[4]['audit']['vars']}=={'x':(0,1)}
assert (r[6]['step'],r[7]['step'])==(2,3) and r[6]['named']==r[2]['named']
"#,
    );
}

#[test]
fn debug_v7_commands_do_not_repeat_on_empty_input_and_show_in_help() {
    let file = Temp::with("debug-v7.rc", THERMO);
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
        .write_all(
            b"step\nmark m\n\nmarks\n\ndiff prev\n\ngoto @m\n\nunmark m\n\nGOTO PREV\n\nquit\n",
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    for (needle, count) in [
        ("marked m at step 1\n", 1),
        ("marks:\n  m: step 1\n", 1),
        ("diff step 2 -> step 3\n", 1),
        ("unmarked m\n", 1),
        ("step 0 / ", 1),
        ("step 1 / ", 2),
        ("step 2 / ", 3),
        ("step 3 / ", 3),
        ("step 4 / ", 1),
        ("step 5 / ", 0),
    ] {
        assert_eq!(shown.matches(needle).count(), count, "{needle}: {shown}");
    }
    let r = recant(&["debug", file.path().to_str().unwrap(), "--commands", "help"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for needle in [
        "goto STEP|@NAME|prev, restart",
        "diff STEP_A|@NAME|prev [STEP_B|@NAME|prev]",
        "mark NAME, marks, unmark NAME",
        "@NAME is the step marked NAME; restart keeps marks.",
        "goto prev goes back and forth.",
    ] {
        assert!(r.out.contains(needle), "{needle}: {}", r.out);
    }
}
