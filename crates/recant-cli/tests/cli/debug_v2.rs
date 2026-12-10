//! `recant debug` v2 (#1402): typed `state`, structured `print`, structured
//! watches, conditional breakpoints and `--named`, through the real binary.

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SRC: &str = "edition \"2027\"
struct Point { x: i32, y: i32, big: u64 }
x: u32
flag: bool
wide: u64
p: Point
t: (u32, i64)
arr: [u32; 3]
grid: [[u32; 3]; 2]
pts: [Point; 2]
small: u8
tiny: i8
fn main() {
    x += 1;
    p.x -= 5;
    arr[2] += 7;
    grid[1][2] += 3;
    pts[0].y += 4;
    wide += 1;
    t.1 -= 2;
    p.big += 9;
    flag ^= 1;
    x += 1;
}
";

const MEM: &[&str] = &["--set", "x=0"];

#[test]
fn debug_state_and_print_decode_typed_paths() {
    script(
        SRC,
        &[
            "--set",
            "x=0",
            "--set",
            "p.x=-3",
            "--set",
            "wide=0x100000002",
            "--set",
            "t.1=-7",
            "--set",
            "grid[1][2]=5",
            "--set",
            "pts[0].y=-1",
            "--set",
            "flag=true",
            "--set",
            "tiny=-2",
        ],
        "state; state p.x; state pts[0]; state pts[0].y; state grid[1]; state grid[1][2]; state wide; state t.1; state arr[2]; state flag; print x; print p.x; print p; c; state p; state arr; print pts[0].y; state wide; state t; state flag; restart; state p.x; state tiny",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
o=[j.get('output') for j in r]
for text in ['x = 0\n','flag = true\n','wide = 4294967298\n','p = { x: -3, y: 0, big: 0 }\n','t = (0, -7)\n','arr = [0, 0, 0]\n','grid = [[0, 0, 0], [0, 0, 5]]\n','pts = [{ x: 0, y: -1, big: 0 }, { x: 0, y: 0, big: 0 }]\n','small = 0\n','tiny = -2\n']:
 assert text in o[1], (text, o[1])
assert o[2:11]==['p.x = -3\n','pts[0] = { x: 0, y: -1, big: 0 }\n','pts[0].y = -1\n','grid[1] = [0, 0, 5]\n','grid[1][2] = 5\n','wide = 4294967298\n','t.1 = -7\n','arr[2] = 0\n','flag = true\n']
assert o[11]=='x = 0 (0x00000000)\n' and o[12]=='p.x = -3\n'
assert 'p__x = 4294967293 (0xfffffffd)' in o[13] and 'p__big__lo = 0' in o[13]
assert r[14]['phase']=='completed'
assert o[15:21]==['p = { x: -8, y: 0, big: 9 }\n','arr = [0, 0, 7]\n','pts[0].y = 3\n','wide = 4294967299\n','t = (0, -9)\n','flag = false\n']
assert r[21]['step']==0 and o[22]=='p.x = -3\n' and o[23]=='tiny = -2\n'
"#,
    );
    script(
        SRC,
        MEM,
        "step; state tup.1; state arr[3]; state grid[1][2][0]; state x[0]; state p.z; state pts[2]; state pts.x; state p.x.y; state a b; print p.zz; print nope; print grid[2]; state",
        r#"
assert r[1]['ok'] and r[-1]['ok']
for j in r[2:-1]:
 assert not j['ok'], j
 assert (j['vars'],j['memory'],j['step'])==(r[1]['vars'],r[1]['memory'],r[1]['step'])
e=[j.get('error') for j in r]
assert e[2]=='unknown variable `tup`' and 'out of bounds' in e[3] and 'dimension' in e[4]
assert 'not an array' in e[5] and e[6]=='unknown field `z`' and 'out of bounds' in e[7]
assert 'select an element' in e[8] and 'no fields' in e[9]
assert e[11]=='unknown field `zz`' and e[12]=='unknown variable or struct prefix'
"#,
    );
}

#[test]
fn debug_structured_watches_fire_in_both_directions() {
    script(
        SRC,
        &["--set", "x=0", "--set", "wide=0xffffffff"],
        "watch arr[2]; watch grid[1]; watch wide; watch p.big; watch pts[0].y; watch t.1; watch p.x; watch pts[1]; watch grid[0]; watches; c; c; c; c; c; c; c; c; c; c; c; c; rc; rc; rc; rc; rc; rc; rc; rc; rc; rc; rc; rc; unwatch t.1; unwatch t.1; unwatch nope; unwatch p.q; watches",
        r#"
names=['arr[2]','grid[1]','wide','p.big','pts[0].y','t.1','p.x','pts[1]','grid[0]']
assert all(r[i]['ok'] for i in range(1,35))
assert [r[i]['output'] for i in range(1,10)]==['watch %s\n' % n for n in names]
assert r[10]['output']=='watches:\n'+''.join('  %s\n' % n for n in sorted(names))
fw=[j['hit'] for j in r[11:23] if j['hit']]
rv=[j['hit'] for j in r[23:35] if j['hit']]
assert r[22]['phase']=='completed' and r[34]['step']==0
assert set(fw)=={'watch '+n for n in names[:7]}, fw
assert fw.index('watch p.x')<fw.index('watch arr[2]')<fw.index('watch grid[1]')<fw.index('watch pts[0].y')<fw.index('watch wide')<fw.index('watch t.1')<fw.index('watch p.big')
assert fw.count('watch wide')==2 and fw.count('watch t.1')==2
assert rv==fw[::-1]
hit=lambda name: next(j for j in r[11:23] if j['hit']=='watch '+name)
assert hit('arr[2]')['memory'][2]==7 and hit('p.x')['vars']['p__x']==2**32-5
assert r[35]['output']=='removed watch t.1\n'
assert not r[36]['ok'] and r[36]['error']=='unknown watch t.1'
assert not r[37]['ok'] and r[37]['error']=='unknown watch target `nope`'
assert not r[38]['ok'] and r[38]['error']=='unknown field `q`'
assert '  t.1\n' not in r[39]['output'] and '  wide\n' in r[39]['output']
"#,
    );
    script(
        SRC,
        MEM,
        "watch p; watch pts[0]; c; c; rc; watch m[00]; watch grid[01]; watch grid[1]; watches; unwatch grid[1]; watches; state grid[01]",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[3]['hit']=='watch p' and r[4]['hit']=='watch pts[0]' and r[4]['memory'][11]==4
assert r[5]['hit']=='watch pts[0]'
assert r[7]['output']=='watch grid[1]\n' and r[8]['output']=='watch grid[1]\n'
assert r[9]['output']=='watches:\n  grid[1]\n  m[0]\n  p\n  pts[0]\n'
assert r[10]['output']=='removed watch grid[1]\n'
assert r[11]['output']=='watches:\n  m[0]\n  p\n  pts[0]\n'
assert r[12]['output']=='grid[1] = [0, 0, 3]\n'
"#,
    );
}

#[test]
fn debug_conditional_breakpoints_in_both_directions() {
    script(
        SRC,
        MEM,
        "break 15 if p.x == 1; break 15 if p.x == -5; break 23 if x>=2; breaks; c; c; c; break 15 if p.x == 0; rc; rc; delete 2; delete 3; delete 4; break 16 if arr[2] != 0; break 16 if m[2]==7; c",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [r[i]['output'] for i in (1,2,3)]==['breakpoint 1: 15 if p.x == 1\n','breakpoint 2: 15 if p.x == -5\n','breakpoint 3: 23 if x >= 2\n']
assert r[4]['output']=='breakpoints:\n  1: line 15 if p.x == 1\n  2: line 15 if p.x == -5\n  3: line 23 if x >= 2\n'
assert r[5]['hit']=='breakpoint 2' and r[5]['vars']['p__x']==2**32-5
assert r[6]['hit']=='breakpoint 3' and r[6]['vars']['x']==2
assert r[7]['phase']=='completed' and r[7]['hit'] is None
assert r[9]['hit']=='breakpoint 4' and r[9]['vars']['p__x']==0 and r[9]['step']==r[5]['step']-1
assert r[10]['step']==0 and r[10]['hit'] is None
assert r[14]['output']=='breakpoint 5: 16 if arr[2] != 0\n'
assert r[16]['hit']=='breakpoint 5' and r[16]['memory'][2]==7
"#,
    );
    script(
        SRC,
        MEM,
        "c; break main if flag == false; break main if flag != false; break main if wide == 1; breaks; rc",
        r#"
assert all(j['ok'] for j in r[1:])
assert r[5]['output']=='breakpoints:\n  1: procedure main if flag == false\n  2: procedure main if flag != false\n  3: procedure main if wide == 1\n'
assert r[6]['hit']=='breakpoint 2'
"#,
    );
}

#[test]
fn debug_conditional_breakpoint_validation_leaves_breaks_unchanged() {
    script(
        SRC,
        MEM,
        "break 15 if x == 1; break 15 if; break 15 if x; break 15 if x = 1; break 15 if x == 1 2; break 15 if x == 1 == 2; break 15 iff x == 1; break 15 if == 1; break 15 if x ==; break 15 if p == 1; break 15 if pts[0] == 1; break 15 if grid[1] == 0; break 15 if arr == 0; break 15 if flag < true; break 15 if flag >= flag; break 15 if flag == 1; break 15 if x == true; break 15 if x == flag; break 15 if flag == x; break 15 if p.x == 2147483648; break 15 if x == -1; break 15 if small == 300; break 15 if small == -1; break 15 if tiny == 128; break 15 if wide == 18446744073709551616; break 15 if t.1 == -9223372036854775809; break 15 if m[99] == 0; break 15 if m[x] == 0; break 15 if nope == 0; break 15 if p.z == 0; break 15 if arr[3] == 0; break 15 if x == 0x; break 15 if x == 12ab; break 0 if x == 1; break 999 if x == 1; break nope if x == 1; breaks",
        r#"
assert r[1]['ok'] and r[-1]['ok']
for j in r[2:-1]:
 assert not j['ok'], j
assert r[-1]['output']=='breakpoints:\n  1: line 15 if x == 1\n'
e={j['command']:j.get('error') for j in r[2:-1]}
assert 'not a scalar' in e['break 15 if p == 1'] and 'not a scalar' in e['break 15 if grid[1] == 0']
assert 'type mismatch' in e['break 15 if flag == 1'] and 'type mismatch' in e['break 15 if x == flag']
assert 'does not apply to bool' in e['break 15 if flag < true']
assert 'out of range for u8' in e['break 15 if small == 300'] and 'out of range for i8' in e['break 15 if tiny == 128']
assert 'out of range for u64' in e['break 15 if wide == 18446744073709551616']
assert 'malformed condition' in e['break 15 if x = 1'] and e['break 999 if x == 1']=='source line is out of range'
"#,
    );
    script(
        SRC,
        MEM,
        "break 15 if small == 255; break 15 if tiny == -128; break 15 if wide == 18446744073709551615; break 15 if wide == 0xffffffffffffffff; break 15 if t.1 == -9223372036854775808; break 15 if p__x != 0; break 15 if m[0] == 0; break 15 if flag != false; break 15 if flag == flag; break 15 if p.x < x; break 15 if pts[1].big >= 0",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[11]['output']=='breakpoint 11: 15 if pts[1].big >= 0\n'
"#,
    );
    script(
        SRC,
        &["--set", "x=0", "--opt"],
        "break 15 if x == 1; break main if p.x == -5; watch p.x; c; state p.x; breaks",
        r#"
assert not r[1]['ok'] and r[1]['error']=='source map is unavailable with --opt'
assert all(j['ok'] for j in r[2:])
assert r[4]['hit']=='watch p.x' and r[5]['output']=='p.x = -5\n'
assert r[6]['output']=='breakpoints:\n  1: procedure main if p.x == -5\n'
"#,
    );
}

#[test]
fn debug_named_flag_decodes_globals_in_json_and_human_status() {
    script(
        SRC,
        &["--set", "x=0", "--named"],
        "step; c; restart",
        r#"
assert r[0]['named']['x']==0 and r[0]['named']['flag'] is False and r[0]['named']['t']==[0,0]
assert r[1]['named']['x']==1
n=r[2]['named']
assert n['p']=={'x':-5,'y':0,'big':9} and n['arr']==[0,0,7] and n['grid']==[[0,0,0],[0,0,3]]
assert n['pts'][0]=={'x':0,'y':4,'big':0} and n['wide']==1 and n['t']==[0,-2] and n['flag'] is True
assert r[3]['named']==r[0]['named']
"#,
    );
    script(SRC, MEM, "step", "assert all('named' not in j for j in r)");
    let file = Temp::with("debug-named.rc", SRC);
    let path = file.path().to_str().unwrap();
    let r = recant(&[
        "debug",
        path,
        "--set",
        "x=0",
        "--named",
        "--commands",
        "step",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    assert_eq!(
        r.out.matches("p = { x: 0, y: 0, big: 0 }\n").count(),
        2,
        "{r:?}"
    );
    assert!(
        r.out.contains("x = 0\n") && r.out.contains("x = 1\n"),
        "{r:?}"
    );
    let r = recant(&["debug", path, "--set", "x=0", "--commands", "step"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(!r.out.contains("p = {"), "{r:?}");
    let r = recant(&["debug", path, "--named", "--named"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    for (args, text) in [
        (
            vec!["--help"],
            "[--script FILE | --commands CMDS] [--json] [--named]",
        ),
        (
            vec!["completions", "bash"],
            "--commands --script --json --named\"",
        ),
        (
            vec!["completions", "zsh"],
            "'--named[Decode declared globals",
        ),
        (
            vec!["completions", "fish"],
            "__fish_seen_subcommand_from debug' -l named",
        ),
        (vec!["man"], "debug: every status"),
    ] {
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok);
        assert!(r.out.contains(text), "{text}: {r:?}");
    }
}

const THERMO: &str = "a b x z\nprocedure main\n a += 3;\n b += a;\n burn a;\n park x;\n parkz z;\n a += 5;\n wakez z;\n wake x;\n burn a;\n b += 1\n";

#[test]
fn debug_burn_and_park_navigation_in_both_directions() {
    script(
        THERMO,
        &[],
        "burns; burn; burn; burn; rburn; rburn; rburn; restart; break 4; burn; burn; delete 1; burn_count; burn 2",
        r#"
o=[j.get('output') for j in r]
a=r[1]['audit']
assert a['command']=='burns' and a['count']==2 and [e['step'] for e in a['events']]==[3,9]
e=a['events'][0]
assert e['location'].endswith('.rc:5:2')
assert {k:e[k] for k in ('step','proc','dir','op','deltas')}=={'step':3,'proc':'main','dir':'forward','op':'flag Burn','deltas':[{'target':'a','before':3,'after':0}]}
assert o[1].startswith('burns (2):\n  step 3: main forward flag Burn ')
assert (r[2]['step'],r[2]['hit'],r[2]['vars']['a'])==(3,'burn',0)
assert (r[3]['step'],r[3]['hit'])==(9,'burn')
assert r[4]['phase']=='completed' and r[4]['hit'] is None
assert (r[5]['step'],r[5]['hit'],r[5]['vars']['a'])==(8,'burn',5)
assert (r[6]['step'],r[6]['hit'],r[6]['vars']['a'])==(2,'burn',3)
assert r[7]['step']==0 and r[7]['hit'] is None
assert r[10]['step']==2 and r[10]['hit']=='breakpoint 1'
assert r[11]['step']==3 and r[11]['hit']=='burn'
assert not r[13]['ok'] and r[13]['error']=='unknown debugger command `burn_count`'
assert not r[14]['ok'] and r[14]['error']=='too many arguments'
"#,
    );
    script(
        THERMO,
        &[],
        "parks; park; park; park; park; park; rpark; rpark; rpark; rpark; rpark; stats",
        r#"
a=r[1]['audit']
assert a['count']==4 and [e['op'] for e in a['events']]==['flag Park { z: false }','flag Park { z: true }','flag Wake { z: true }','flag Wake { z: false }']
assert [(r[i]['step'],r[i]['hit']) for i in range(2,6)]==[(4,'park'),(5,'park'),(7,'wake'),(8,'wake')]
assert r[3]['parks']==[0,0,1,2] and r[5]['parks']==[0,0,0,0]
assert r[6]['phase']=='completed' and r[6]['hit'] is None
assert [(r[i]['step'],r[i]['hit']) for i in range(7,11)]==[(7,'wake'),(6,'wake'),(4,'park'),(3,'park')]
assert r[11]['step']==0
"#,
    );
    script(
        "a\nprocedure main\n a += 1\n",
        &[],
        "burns; parks; burn; rpark",
        r#"
assert r[1]['output']=='no burns\n' and r[1]['audit']['count']==0
assert r[2]['output']=='no park/wake events\n' and r[2]['audit']['events']==[]
assert r[3]['phase']=='completed' and r[4]['step']==0
"#,
    );
    let file = Temp::with("thermo.rc", THERMO);
    let path = file.path().to_str().unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", path])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), b"burn\n\nrburn\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{text}");
    let steps: Vec<_> = text.lines().filter(|l| l.starts_with("step ")).collect();
    assert_eq!(
        steps,
        [
            "step 0 / 11 entry truncated=false executed=11",
            "step 3 / 11 running truncated=false executed=11",
            "step 9 / 11 running truncated=false executed=11",
            "step 8 / 11 running truncated=false executed=11",
        ],
        "{text}"
    );
}

const AUDIT: &str = "edition \"2027\"
struct Point { x: i32, y: i32 }
x: u32
p: Point
arr: [u32; 3]
fn main() {
    x += 1;
    p.x -= 5;
    arr[1] += 7;
    p.y += 2;
    x += 1;
}
";

#[test]
fn debug_history_follows_typed_targets() {
    script(
        AUDIT,
        &["--set", "x=0"],
        "history x; hist p.x; history p; history arr[1]; history m[1]; history arr[0]; history; history nope; history p.z; history a b; goto 7",
        r#"
o=[j.get('output') for j in r]
a=[j.get('audit') for j in r]
assert [e['step'] for e in a[1]['events']]==[1,11] and a[1]['target']=='x' and a[1]['count']==2
assert a[1]['events'][0]['deltas']==[{'target':'x','before':0,'after':1}]
assert o[1].startswith('history x (2 events):\n  step 1: x: 0 -> 1 (main ')
assert a[2]['target']=='p.x' and a[2]['count']==1 and a[2]['events'][0]['deltas'][0]['after']==2**32-5
assert a[3]['target']=='p' and [e['step'] for e in a[3]['events']]==[2,10]
s=a[4]['events'][0]['step']
assert a[4]['target']=='arr[1]' and a[4]['count']==1 and a[4]['events'][0]['deltas']==[{'target':'m[1]','before':0,'after':7}]
assert a[5]['events']==a[4]['events'] and a[5]['target']=='m[1]'
assert o[6]=='no history for arr[0]\n' and a[6]['count']==0
assert a[7]['target'] is None and a[7]['count']==6 and [e['step'] for e in a[7]['events']]==[1,2,6,7,10,11]
assert all(len(e['deltas'])>0 for e in a[7]['events'])
assert not r[8]['ok'] and r[8]['error']=='unknown watch target `nope`'
assert not r[9]['ok'] and r[9]['error']=='unknown field `z`'
assert not r[10]['ok'] and r[10]['error']=='expected at most one target'
assert s==7 and r[11]['step']==7 and r[11]['memory'][1]==7
assert all('audit' not in r[i] for i in (8,9,10,11))
"#,
    );
    script(
        "a\nprocedure main\n skip\n",
        &[],
        "history; history a",
        "assert r[1]['output']=='no history\\n' and r[2]['output']=='no history for a\\n'",
    );
}

#[test]
fn debug_diff_compares_recorded_states_without_moving() {
    script(
        THERMO,
        &[],
        "goto 6; diff 0; diff 0 3; diff 9 0; diff 4 4; diff 3 5; diff 0 12; diff 12; diff x; diff 1 2 3; diff; status",
        r#"
o=[j.get('output') for j in r]
a=[j.get('audit') for j in r]
base=(r[1]['step'],r[1]['vars'],r[1]['parks'],r[1]['hit'])
for j in r[2:]:
 assert (j['step'],j['vars'],j['parks'],j['hit'])==base, j
assert a[2]['from']==0 and a[2]['to']==6
assert {v['name']:(v['before'],v['after'],v['park_before'],v['park_after']) for v in a[2]['vars']}=={'a':(0,5,0,0),'b':(0,3,0,0),'x':(0,0,0,1),'z':(0,0,0,2)}
assert o[2]=='diff step 0 -> step 6\n  a: 0 -> 5\n  b: 0 -> 3\n  x: 0 -> 0 (park live -> peak)\n  z: 0 -> 0 (park live -> NullZero)\n', o[2]
assert {v['name']:(v['before'],v['after']) for v in a[3]['vars']}=={'b':(0,3)}
assert {v['name']:(v['before'],v['after']) for v in a[4]['vars']}=={'b':(3,0)} and a[4]['from']==9 and a[4]['to']==0
assert o[5]=='diff step 4 -> step 4\nno differences\n' and a[5]['vars']==[] and a[5]['memory']==[]
assert 'z: 0 -> 0 (park live -> NullZero)' in o[6]
assert [r[i]['error'] for i in (7,8)]==['step is outside the retained trace']*2
assert not r[9]['ok'] and not r[10]['ok'] and r[11]['error']=='expected diff STEP_A [STEP_B]'
"#,
    );
    script(
        "x a\nprocedure main\n x <=> m[a]\n",
        &["--store", "3,0 m 9"],
        "diff 0 1; diff 1 0",
        r#"
assert r[1]['audit']['memory']==[{'addr':0,'before':9,'after':3}]
assert {v['name']:(v['before'],v['after']) for v in r[1]['audit']['vars']}=={'x':(3,9)}
assert 'm[0]: 3 -> 9\n' in r[2]['output']
"#,
    );
}

#[test]
fn debug_stats_summarizes_the_trace() {
    let source = "a b x\nprocedure leaf\n b += 1;\n burn b\nprocedure main\n a += 1;\n call leaf;\n park x;\n wake x;\n in_exch x;\n out_commit x\n";
    script(
        source,
        &["--input", "4"],
        "break leaf; watch a; watch b; c; stats",
        r#"
s=r[5]['audit']
assert s=={'command':'stats','cursor':r[5]['step'],'events':r[5]['total_steps'],'executed':r[5]['executed_steps'],'truncated':False,'burns':1,'parks':2,'io':2,'max_depth':1,'breaks':1,'watches':2}, s
assert r[4]['hit']=='watch a'
assert 'burns      1\n' in r[5]['output'] and 'max_depth  1\n' in r[5]['output']
"#,
    );
    script(
        source,
        &["--input", "0", "--max-events", "3"],
        "stats",
        "s=r[1]['audit']\nassert s['truncated'] is True and s['events']==3 and s['executed']>3",
    );
}
