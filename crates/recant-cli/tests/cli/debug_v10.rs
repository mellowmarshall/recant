#![doc = "`recant debug` v10 (#1744): `io`/`rio` navigation, the `ios` I/O event audit, and `flags [TARGET]` park-flag inspection, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const IO: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
p: Pt
x: u32
z: u32
fn main() {
  in_exch p.x;
  x += p.x;
  park x;
  out_commit p.x;
  parkz z;
  wakez z;
  wake x;
  in_exch z;
  x += 2;
}
";

const INPUT: [&str; 2] = ["--input", "7,9"];

const UN_OUT: &str = "x\nprocedure main\n x += 1;\n out_commit x\n";

const UN_IN: &str = "x y\nprocedure main\n x += 1;\n in_exch y\n";

const MEM: &str = "x a z\nprocedure main\n x -= 5; x <=> m[a]; park x; parkz z; wakez z; wake x\n";

const STORE: [&str; 2] = ["--store", "3,0,0 m 9,8"];

const ARRAY: &str =
    "edition \"2027\"\narr: [u32; 2]\nx: u32\nfn main() {\n  arr[1] += 9;\n  x += 1;\n}\n";

const EMPTY: &str = "procedure main\n skip\n";

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v10.rc", source);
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
    let file = Temp::with("debug-v10.rc", source);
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
fn debug_io_and_rio_stop_on_each_input_and_output_step() {
    script(
        IO,
        &INPUT,
        "io; io; io; io; io; rio; rio; rio; rio",
        r#"
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r[1:]]==[1,4,8,10,10,7,3,0,0]
assert [j['hit'] for j in r[1:]]==['in','out','in',None,None,'in','out','in',None]
assert [r[i]['last']['op'] for i in (1,2,3)]==['flag InExch','flag OutCommit','flag InExch']
assert r[1]['last']['deltas']==[{'target':'p__x','before':0,'after':7}]
assert r[3]['last']['deltas']==[{'target':'z','before':0,'after':9}]
assert r[4]['phase']=='completed' and r[8]['phase']=='entry'
assert r[1]['vars']['p__x']==7 and r[3]['vars']['z']==9 and r[6]['vars']['z']==0
assert r[8]['vars']==r[0]['vars'] and r[9]['vars']==r[0]['vars']
"#,
    );
    let shown = human(IO, &INPUT, "io; io; io; rio; rio; rio");
    counts(
        &shown,
        &[
            ("hit in\n", 4),
            ("hit out\n", 2),
            ("step 1 / 10 running", 1),
            ("step 4 / 10 running", 1),
            ("step 8 / 10 running", 1),
            ("step 7 / 10 running", 1),
            ("step 3 / 10 running", 1),
            ("step 0 / 10 entry", 2),
            ("last: main forward flag InExch\n  p__x: 0 -> 7\n", 1),
            ("last: main forward flag OutCommit\n", 1),
        ],
    );
}

#[test]
fn debug_io_and_rio_follow_a_backward_run() {
    script(
        UN_OUT,
        &["--backward", "--store", "3"],
        "io; io; rio; rio; goto prev; ios; flags",
        r#"
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r[1:]]==[1,1,0,0,1,1,1]
assert [j['hit'] for j in r[1:5]]==['out',None,'out',None]
assert r[1]['stop']=='SHorizon' and r[1]['last']['op']=='flag UnOutCommit' and r[1]['last']['dir']=='backward'
a=r[6]['audit']
assert (a['command'],a['count'])==('ios',1)
e=a['events'][0]
assert (e['step'],e['proc'],e['dir'],e['op'],e['deltas'])==(1,'main','backward','flag UnOutCommit',[])
assert e['location'].endswith(':4:2')
assert r[6]['output'].startswith('ios (1):\n  step 1: main backward flag UnOutCommit ')
assert r[7]['audit']=={'command':'flags','target':None,'vars':[{'name':'x','flag':'live'}]}
"#,
    );
    script(
        UN_IN,
        &["--backward", "--store", "3,0"],
        "io; ios; rio; io; IO; RIO",
        r#"
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r[1:]]==[1,1,0,1,1,0]
assert [j['hit'] for j in r[1:]]==['in','in','in','in',None,'in']
assert r[1]['stop']=='SHorizon' and r[1]['last']['op']=='flag UnInExch'
assert [(e['step'],e['op'],e['dir']) for e in r[2]['audit']['events']]==[(1,'flag UnInExch','backward')]
"#,
    );
    let shown = human(UN_IN, &["--backward", "--store", "3,0"], "io; ios");
    counts(
        &shown,
        &[
            (
                "last: main backward flag UnInExch\nhit in\nstop SHorizon\n",
                1,
            ),
            ("ios (1):\n  step 1: main backward flag UnInExch ", 1),
        ],
    );
}

#[test]
fn debug_io_and_rio_stop_first_on_breakpoints_and_watches_and_combine_hits() {
    script(
        IO,
        &INPUT,
        "watch x; io; io; unwatch x; break 10; io; delete 1; watch p.x; goto 0; io; rio; unwatch p.x; break 13; goto 10; rio; rio",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert (r[2]['step'],r[2]['hit'])==(1,'in')
assert (r[3]['step'],r[3]['hit'])==(2,'watch x')
assert (r[6]['step'],r[6]['hit'])==(4,'breakpoint 1, out')
assert (r[10]['step'],r[10]['hit'])==(1,'watch p.x, in')
assert (r[11]['step'],r[11]['hit'])==(0,'watch p.x, in')
assert (r[15]['step'],r[15]['hit'])==(7,'in')
assert (r[16]['step'],r[16]['hit'])==(6,'breakpoint 2')
"#,
    );
    let shown = human(IO, &INPUT, "break 10; io; io; watch z; io");
    counts(
        &shown,
        &[
            ("hit in\n", 1),
            ("hit breakpoint 1, out\n", 1),
            ("hit watch z\n", 1),
            ("step 5 / 10 running", 1),
        ],
    );
}

#[test]
fn debug_io_and_rio_keep_prev_when_they_do_not_move() {
    script(
        IO,
        &INPUT,
        "io; io; io; io; io; io; goto prev; goto 3; goto 0; rio; rio; goto prev",
        r#"
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r[1:]]==[1,4,8,10,10,10,8,3,0,0,0,3]
assert r[5]['hit'] is None and r[10]['hit'] is None
"#,
    );
    script(
        MEM,
        &STORE,
        "step 2; goto 4; io; rio; goto prev; ios; goto prev",
        r#"
assert all(j['ok'] for j in r[1:])
assert [j['step'] for j in r[1:]]==[2,4,7,0,7,7,0]
assert r[3]['hit'] is None and r[3]['phase']=='completed' and r[4]['hit'] is None
assert r[6]['output']=='no I/O events\n' and r[6]['audit']=={'command':'ios','count':0,'events':[]}
"#,
    );
}

#[test]
fn debug_io_and_rio_repeat_on_empty_input_and_the_audits_do_not() {
    let shown = typed(
        IO,
        &INPUT,
        "io\n\n\nios\n\nflags\n\nflags p\n\nrio\n\nIOS\n\nquit\n",
    );
    counts(
        &shown,
        &[
            ("step 0 / 10 entry", 2),
            ("step 1 / 10 running", 1),
            ("step 4 / 10 running", 1),
            ("step 8 / 10 running", 1),
            ("step 10 / 10 completed", 3),
            ("step 7 / 10 running", 1),
            ("step 3 / 10 running", 1),
            ("ios (3):\n", 2),
            (
                "flags:\n  p__x: live\n  p__y: live\n  x: live\n  z: live\n",
                1,
            ),
            ("flags:\n  p__x: live\n  p__y: live\n", 2),
            ("hit in\n", 4),
            ("hit out\n", 2),
            ("bye\n", 1),
        ],
    );
}

#[test]
fn debug_ios_lists_every_input_and_output_step() {
    script(
        IO,
        &INPUT,
        "ios; step 2; goto 5; ios; IOS; Ios; goto prev; ios; goto prev",
        r#"
assert all(j['ok'] for j in r[1:])
a=r[1]['audit']
assert (a['command'],a['count'])==('ios',3)
assert [(e['step'],e['proc'],e['dir'],e['op']) for e in a['events']]==[(1,'main','forward','flag InExch'),(4,'main','forward','flag OutCommit'),(8,'main','forward','flag InExch')]
assert [e['deltas'] for e in a['events']]==[[{'target':'p__x','before':0,'after':7}],[],[{'target':'z','before':0,'after':9}]]
assert [e['location'].rsplit(':',2)[1:] for e in a['events']]==[['7','3'],['10','3'],['14','3']]
for i in (4,5,6,8):
 assert r[i]['audit']==a and r[i]['output']==r[1]['output'], i
assert r[1]['output'].startswith('ios (3):\n  step 1: main forward flag InExch ')
assert '\n    p__x: 0 -> 7\n  step 4: main forward flag OutCommit ' in r[1]['output']
assert r[1]['output'].endswith('\n    z: 0 -> 9\n')
assert [j['step'] for j in r[1:]]==[0,2,5,5,5,5,2,2,5]
for j in r[4:7]:
 assert (j['hit'],j['vars'],j['parks'])==(r[3]['hit'],r[3]['vars'],r[3]['parks']), j
"#,
    );
    let shown = human(IO, &INPUT, "step 5; ios");
    counts(
        &shown,
        &[
            ("ios (3):\n  step 1: main forward flag InExch ", 1),
            (
                ":7:3\n    p__x: 0 -> 7\n  step 4: main forward flag OutCommit ",
                1,
            ),
            (":14:3\n    z: 0 -> 9\n", 1),
            ("step 5 / 10 running", 1),
        ],
    );
}

#[test]
fn debug_ios_reports_a_trace_without_io_and_keeps_the_other_empty_audits() {
    script(
        EMPTY,
        &[],
        "ios; burns; parks; io; rio; ios",
        r#"
assert all(j['ok'] for j in r[1:])
assert [r[i]['output'] for i in (1,2,3,6)]==['no I/O events\n','no burns\n','no park/wake events\n','no I/O events\n']
assert r[1]['audit']=={'command':'ios','count':0,'events':[]}
assert r[2]['audit']['command']=='burns' and r[3]['audit']['command']=='parks'
assert (r[4]['step'],r[4]['hit'],r[4]['phase'])==(1,None,'completed') and (r[5]['step'],r[5]['hit'])==(0,None)
"#,
    );
    let shown = human(MEM, &STORE, "ios; parks; burns");
    counts(
        &shown,
        &[
            ("no I/O events\n", 1),
            ("parks (4):\n", 1),
            ("no burns\n", 1),
        ],
    );
}

#[test]
fn debug_flags_shows_each_park_flag_across_park_and_wake_steps() {
    script(
        IO,
        &INPUT,
        "flags; step 3; flags; step 2; flags; FLAGS; Flags; step; flags; step; flags; back 2; flags",
        r#"
assert all(j['ok'] for j in r[1:])
names=['p__x','p__y','x','z']
def want(*f): return {'command':'flags','target':None,'vars':[{'name':n,'flag':v} for n,v in zip(names,f)]}
def text(*f): return 'flags:\n'+''.join('  '+n+': '+v+'\n' for n,v in zip(names,f))
rows={1:('live','live','live','live'),3:('live','live','peak','live'),5:('live','live','peak','NullZero'),6:('live','live','peak','NullZero'),7:('live','live','peak','NullZero'),9:('live','live','peak','live'),11:('live','live','live','live'),13:('live','live','peak','NullZero')}
for i,f in rows.items():
 assert r[i]['audit']==want(*f) and r[i]['output']==text(*f), (i,r[i])
assert [r[i]['parks'] for i in (3,5,9,11)]==[[0,0,1,0],[0,0,1,2],[0,0,1,0],[0,0,0,0]]
for i in (1,3,5,6,7,9,11,13):
 assert (r[i]['step'],r[i]['vars'],r[i]['parks'])==(r[i-1]['step'],r[i-1]['vars'],r[i-1]['parks']), i
"#,
    );
    let shown = human(IO, &INPUT, "step 5; flags; FLAGS z; c; flags");
    counts(
        &shown,
        &[
            (
                "flags:\n  p__x: live\n  p__y: live\n  x: peak\n  z: NullZero\n",
                1,
            ),
            ("flags:\n  z: NullZero\n", 1),
            (
                "flags:\n  p__x: live\n  p__y: live\n  x: live\n  z: live\n",
                1,
            ),
        ],
    );
}

#[test]
fn debug_flags_target_resolves_scalars_prefixes_paths_and_lowered_names() {
    script(
        IO,
        &INPUT,
        "step 5; flags x; flags z; flags p; flags p.x; flags p__x; flags p.y; flags nope; flags p.nope; flags m[0]; flags P; flags p",
        r#"
def want(t,*v): return {'command':'flags','target':t,'vars':[{'name':n,'flag':f} for n,f in v]}
a=[j.get('audit') for j in r]
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert a[2]==want('x',('x','peak')) and o[2]=='flags:\n  x: peak\n'
assert a[3]==want('z',('z','NullZero')) and o[3]=='flags:\n  z: NullZero\n'
assert a[4]==a[12]==want('p',('p__x','live'),('p__y','live')) and o[4]=='flags:\n  p__x: live\n  p__y: live\n'
assert a[5]==want('p.x',('p__x','live')) and o[5]=='flags:\n  p__x: live\n'
assert a[6]==want('p__x',('p__x','live')) and o[6]==o[5]
assert a[7]==want('p.y',('p__y','live'))
assert e[8]=='unknown watch target `nope`' and e[9]=='unknown field `nope`'
assert e[10]=='unknown watch target `m[0]`' and e[11]=='unknown watch target `P`'
assert all('audit' not in r[i] and not r[i]['ok'] for i in (8,9,10,11))
for j in r[2:]:
 assert (j['step'],j['vars'],j['parks'])==(5,r[1]['vars'],r[1]['parks']), j
"#,
    );
}

#[test]
fn debug_flags_refuses_memory_targets_and_reports_no_variables() {
    script(
        MEM,
        &STORE,
        "step 4; flags; flags m[0]; flags m[1]; flags m[2]; flags x; flags z; flags a",
        r#"
e=[j.get('error') for j in r]
assert r[2]['output']=='flags:\n  x: peak\n  a: live\n  z: NullZero\n'
assert e[3]=='target `m[0]` has no park flags' and e[4]=='target `m[1]` has no park flags'
assert e[5]=='unknown watch target `m[2]`'
assert [r[i]['output'] for i in (6,7,8)]==['flags:\n  x: peak\n','flags:\n  z: NullZero\n','flags:\n  a: live\n']
assert all(j['step']==4 for j in r[1:])
"#,
    );
    script(
        ARRAY,
        &[],
        "flags; flags arr; flags arr[1]; flags x",
        r#"
e=[j.get('error') for j in r]
assert r[1]['output']=='flags:\n  x: live\n  _arr: live\n'
assert e[2]=='target `arr` has no park flags' and e[3]=='target `arr[1]` has no park flags'
assert r[4]['audit']=={'command':'flags','target':'x','vars':[{'name':'x','flag':'live'}]}
"#,
    );
    script(
        EMPTY,
        &[],
        "flags; FLAGS; flags x",
        r#"
assert r[1]['output']==r[2]['output']=='no variables\n'
assert r[1]['audit']==r[2]['audit']=={'command':'flags','target':None,'vars':[]}
assert r[3]['error']=='unknown watch target `x`'
"#,
    );
    let shown = human(EMPTY, &[], "flags");
    counts(&shown, &[("no variables\n", 1), ("flags:", 0)]);
    let shown = human(MEM, &STORE, "flags m[0]; flags arr");
    counts(
        &shown,
        &[
            ("error: target `m[0]` has no park flags\n", 1),
            ("error: unknown watch target `arr`\n", 1),
        ],
    );
}

#[test]
fn debug_ios_and_flags_keep_the_cursor_prev_and_displays() {
    script(
        IO,
        &INPUT,
        "display x; step 2; goto 5; flags; flags x; flags nope; flags a b; ios; ios x; goto prev; flags; ios; goto prev",
        r#"
assert [j['step'] for j in r[1:]]==[0,2,5,5,5,5,5,5,5,2,2,2,5]
assert [j['ok'] for j in r[4:10]]==[True,True,False,False,True,False]
for j in r[4:10]:
 assert (j['hit'],j['vars'],j['parks'],j['displays'])==(r[3]['hit'],r[3]['vars'],r[3]['parks'],r[3]['displays']), j
 assert 'displays:' not in j.get('output',''), j
"#,
    );
}

#[test]
fn debug_v10_commands_ignore_case_and_check_their_arguments() {
    script(
        IO,
        &INPUT,
        "io 1; rio 1; ios x; flags a b; IO 2; RIO now; IOS 1 2; FLAGS x z; IO; Io; RIO; rIo; IOS; FLAGS; FLAGS x",
        r#"
e=[j.get('error') for j in r]
assert e[1]==e[2]==e[3]==e[5]==e[6]==e[7]=='too many arguments'
assert e[4]==e[8]=='expected at most one target'
assert all(not j['ok'] and j['step']==0 and 'audit' not in j for j in r[1:9])
assert all(j['ok'] for j in r[9:])
assert [(j['step'],j['hit']) for j in r[9:13]]==[(1,'in'),(4,'out'),(3,'out'),(0,'in')]
assert r[13]['audit']['command']=='ios' and r[13]['audit']['count']==3
assert r[14]['audit']['command']=='flags' and r[14]['audit']['target'] is None
assert r[15]['audit']['target']=='x'
"#,
    );
    let shown = human(IO, &INPUT, "io 1; rio 1; ios x; flags a b; IO; RIO");
    counts(
        &shown,
        &[
            ("error: too many arguments\n", 3),
            ("error: expected at most one target\n", 1),
            ("hit in\n", 2),
        ],
    );
}

#[test]
fn debug_v10_help_documents_the_commands_and_keeps_the_older_lines() {
    let shown = human(IO, &INPUT, "help");
    for needle in [
        "io, rio: run to the next or previous input or output step (hit in or hit out).",
        "They repeat on empty input, and a breakpoint or watch stops them first.",
        "ios: list every input and output step of the trace.",
        "flags [TARGET]: show the park flag (live, peak, or NullZero) of each variable, or\nof the variables under TARGET (a variable, struct prefix, or PATH).",
        "ios and flags are read-only: they do not move the cursor, change prev, or repeat\non empty input.",
        "step/s [N], back/b [N], next/n [N], rnext/rn [N]",
        "burn, rburn, park, rpark: run to the next or previous burn, or park/wake",
        "burns, parks, history/hist [TARGET], stats",
        "procs/procedures: list the procedure names that break PROC accepts, main first.",
        "state/FMT, mem/FMT, and procs do not move the cursor and do not repeat on empty\ninput.",
    ] {
        assert!(shown.contains(needle), "{needle}: {shown}");
    }
    script(
        IO,
        &INPUT,
        "help; HELP",
        r#"
assert r[1]['ok'] and r[1]['step']==0 and r[1]['output']==r[2]['output']
for t in ('io, rio:','ios:','flags [TARGET]:','ios and flags are read-only'):
 assert t in r[1]['output'], t
"#,
    );
}
