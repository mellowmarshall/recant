#![doc = "`recant debug` v6 (#1646): `display`/`displays`/`undisplay` auto-displays with `disable`/`enable`, the `/b` binary format, park marks in formatted prints, and case-insensitive sub-keywords, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const SRC: &str = "edition \"2027\"
enum Mode { A, B, C }
struct Pt { x: u32, y: u32 }
mode: Mode
p: Pt
t: (u32, i32)
x: u32
flag: bool
s8: i8
h: u16
wide: u64
arr: [u32; 2]
fn leaf() {
  x += 1;
}
fn main() {
  x += 1;
  s8 -= 3;
  h += 65535;
  wide += 4294967298;
  p.x += 3;
  arr[1] += 5;
  call leaf();
  x += 1;
}
";

const PARKED: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
p: Pt
x: u32
w: u64
z: u32
q: u32
fn main() {
  x += 2;
  w += 4294967298;
  p.x += 1;
  park x;
  parkz z;
  park p.x;
  park w;
  q += 1;
  wake w;
  wake p.x;
  wakez z;
  wake x;
}
";

const ZEROS: &str = "0000000000000000000000000000000";

#[test]
fn debug_displays_follow_every_navigation_command_and_status() {
    script(
        SRC,
        &[],
        "status; display x; Display/X p.x; display p; DISPLAY/b s8; display m[1]; display/d s8; display/u h; displays; step 2; status; info; c; back; goto 1; restart; until x == 2; eval x == 2; p x; breaks",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert 'displays' not in r[0] and 'displays' not in r[1] and 'displays:' not in r[1]['output']
assert r[2]['output']=='display 1: x\n  1: x = 0 (0x00000000)\n'
assert r[3]['output']=='display 2: /x p.x\n  2: p.x = 0x00000000\n'
assert r[4]['output']=='display 3: p\n  3: p__x = 0 (0x00000000)\n     p__y = 0 (0x00000000)\n'
assert r[5]['output']=='display 4: /b s8\n  4: s8 = 0b00000000\n'
assert r[6]['output']=='display 5: m[1]\n  5: m[1] = 0 (0x00000000)\n'
assert r[7]['output']=='display 6: /d s8\n  6: s8 = 0\n' and r[8]['output']=='display 7: /u h\n  7: h = 0\n'
assert r[2]['displays']==[{'id':1,'target':'x','format':None,'enabled':True,'value':'x = 0 (0x00000000)'}]
assert r[9]['output']=='displays:\n  1: x\n  2: /x p.x\n  3: p\n  4: /b s8\n  5: m[1]\n  6: /d s8\n  7: /u h\n'
for j in r[2:10]:
 assert (j['step'],j['hit'],j['vars'],j['memory'])==(0,None,r[0]['vars'],r[0]['memory']), j
block=lambda vals: 'displays:\n'+''.join('  '+str(i+1)+': '+v.replace('\n','\n     ')+'\n' for i,v in enumerate(vals))
two=['x = 1 (0x00000001)','p.x = 0x00000000','p__x = 0 (0x00000000)\np__y = 0 (0x00000000)','s8 = 0b11111101','m[1] = 0 (0x00000000)','s8 = -3','h = 0']
assert r[10]['step']==2 and r[10]['output'].endswith('  s8: 0 -> 4294967293\n'+block(two))
assert r[11]['output']==r[10]['output']==r[12]['output']
done=['x = 3 (0x00000003)','p.x = 0x00000003','p__x = 3 (0x00000003)\np__y = 0 (0x00000000)','s8 = 0b11111101','m[1] = 5 (0x00000005)','s8 = -3','h = 65535']
assert r[13]['phase']=='completed' and r[13]['output'].endswith(block(done))
assert r[14]['output'].endswith(block(done))
assert r[15]['step']==1 and r[15]['output'].endswith(block(['x = 1 (0x00000001)']+two[1:3]+['s8 = 0b00000000','m[1] = 0 (0x00000000)','s8 = 0','h = 0']))
assert r[16]['step']==0 and r[16]['output'].endswith(block(['x = 0 (0x00000000)']+two[1:3]+['s8 = 0b00000000','m[1] = 0 (0x00000000)','s8 = 0','h = 0']))
assert r[17]['hit']=='until x == 2' and r[17]['output'].endswith('hit until x == 2\n'+block(['x = 2 (0x00000002)']+done[1:]))
for j in r[18:21]:
 assert 'displays:' not in j['output'] and j['step']==r[17]['step'], j
for j in r[8:]:
 d=j['displays']
 assert [e['id'] for e in d]==[1,2,3,4,5,6,7] and [e['format'] for e in d]==[None,'x',None,'b',None,'d','u']
 assert [e['target'] for e in d]==['x','p.x','p','s8','m[1]','s8','h'] and all(e['enabled'] for e in d)
assert [e['value'] for e in r[13]['displays']]==done
assert [e['value'] for e in r[18]['displays']]==['x = 2 (0x00000002)']+done[1:]
"#,
    );
}

#[test]
fn debug_display_ids_are_monotonic_and_disabled_displays_are_hidden() {
    script(
        SRC,
        &[],
        "display x; display/x h; display p; disable d 2; Disable Display 3; displays; step; undisplay 1; display s8; displays; ENABLE D 2; enable display 3; step 2; undisplay 2; undisplay 3; undisplay 4; displays; status; display x; disable d 5; status",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[4]['output']=='disabled display 2\n' and r[5]['output']=='disabled display 3\n'
assert r[6]['output']=='displays:\n  1: x\n  2: /x h [disabled]\n  3: p [disabled]\n'
assert r[5]['displays']==[{'id':1,'target':'x','format':None,'enabled':True,'value':'x = 0 (0x00000000)'},{'id':2,'target':'h','format':'x','enabled':False,'value':None},{'id':3,'target':'p','format':None,'enabled':False,'value':None}]
assert r[7]['output'].endswith('  x: 0 -> 1\ndisplays:\n  1: x = 1 (0x00000001)\n')
assert r[8]['output']=='removed display 1\n'
assert r[9]['output']=='display 4: s8\n  4: s8 = 0 (0x00000000)\n'
assert r[10]['output']=='displays:\n  2: /x h [disabled]\n  3: p [disabled]\n  4: s8\n'
assert r[11]['output']=='enabled display 2\n' and r[12]['output']=='enabled display 3\n'
assert r[13]['output'].endswith('displays:\n  2: h = 0x0000ffff\n  3: p__x = 0 (0x00000000)\n     p__y = 0 (0x00000000)\n  4: s8 = 4294967293 (0xfffffffd)\n')
assert [e['id'] for e in r[13]['displays']]==[2,3,4]
assert r[17]['output']=='displays:\n' and 'displays' not in r[16] and 'displays' not in r[18]
assert 'displays:' not in r[18]['output']
assert r[19]['output']=='display 5: x\n  5: x = 1 (0x00000001)\n'
assert 'displays:' not in r[21]['output']
assert r[21]['displays']==[{'id':5,'target':'x','format':None,'enabled':False,'value':None}]
"#,
    );
}

#[test]
fn debug_display_errors_add_nothing_and_keep_state() {
    script(
        SRC,
        &[],
        "step; display; display/x; display a b; display/x a b; display/z x; display/ x; display/xx x; display nope; display/x flag; display/b mode; display/x p; display/u arr; display m[99]; display/x m[99]; display p.nope; display m[x]; displays x; undisplay; undisplay x; undisplay 1; disable d 1; enable display 9; disable display; disable d x; displays; display x; undisplay 1; undisplay 1",
        r#"
e=[j.get('error') for j in r]
for j in r[2:26]:
 assert not j['ok'] and 'displays' not in j and (j['step'],j['vars'],j['memory'])==(1,r[1]['vars'],r[1]['memory']), j
assert e[2]=='expected display TARGET' and e[3]=='format requires a target: display/x TARGET'
assert e[4]==e[5]=='expected one target'
for i,v in ((6,'display/z'),(7,'display/'),(8,'display/xx')):
 assert e[i]=='unknown display format in `'+v+'`: use /x, /u, /d, or /b', e[i]
refused=lambda f,t: 'format `/'+f+'` applies to integer targets, not `'+t+'`'
assert e[9]=='unknown variable or struct prefix'
assert [e[i] for i in range(10,14)]==[refused('x','flag'),refused('b','mode'),refused('x','p'),refused('u','arr')]
assert e[14]=='memory address out of range' and e[15]=='memory address `m[99]` is out of range'
assert e[16]=='unknown field `nope`' and e[17]=='expected an unsigned integer, got `x`'
assert e[18]=='too many arguments' and e[19]=='expected one argument'
assert e[20]=='expected an unsigned integer, got `x`' and e[21]==e[22]=='unknown display 1'
assert e[23]=='unknown display 9' and e[24]=='expected disable break|b ID | watch|w TARGET | display|d ID'
assert e[25]=='expected an unsigned integer, got `x`'
assert r[26]['ok'] and r[26]['output']=='displays:\n'
assert r[27]['output']=='display 1: x\n  1: x = 1 (0x00000001)\n'
assert r[28]['output']=='removed display 1\n' and e[29]=='unknown display 1'
"#,
    );
}

#[test]
fn debug_binary_format_uses_the_declared_width() {
    script(
        SRC,
        &[],
        "c; p/b s8; p/b h; p/b x; P/B p.x; print/b t.1; p/b wide; p/b wide__lo; p/b m[1]; p/b arr[1]; p/b mode.tag; p/b flag; p/b p; p/z x; print/q x",
        &format!(
            r#"
z='{ZEROS}'
assert all(j['ok'] for j in r[1:12]), [j for j in r if not j['ok']]
want=['s8 = 0b11111101','h = 0b1111111111111111','x = 0b'+z[:29]+'011','p.x = 0b'+z[:30]+'11','t.1 = 0b'+z+'0','wide = 0b'+z+'1'+z[:30]+'10','wide__lo = 0b'+z[:30]+'10','m[1] = 0b'+z[:29]+'101','arr[1] = 0b'+z[:29]+'101','mode.tag = 0b'+z+'0']
assert [j['output'] for j in r[2:12]]==[t+'\n' for t in want]
assert [len(t.split('0b')[1]) for t in want]==[8,16,32,32,32,64,32,32,32,32]
e=[j.get('error') for j in r]
assert e[12]=='format `/b` applies to integer targets, not `flag`' and e[13]=='format `/b` applies to integer targets, not `p`'
assert e[14]=='unknown print format in `p/z`: use /x, /u, /d, or /b'
assert e[15]=='unknown print format in `print/q`: use /x, /u, /d, or /b'
for j in r[2:]:
 assert (j['step'],j['hit'],j['vars'],j['memory'])==(r[1]['step'],None,r[1]['vars'],r[1]['memory']), j
"#
        ),
    );
}

#[test]
fn debug_formatted_prints_and_displays_mark_parked_variables() {
    script(
        PARKED,
        &[],
        "display/x x; display z; display/b q; until q == 1; p/x x; p/b z; p/u p.x; p/d w; p/x w; p/x w__lo; p/b q; p/u p.y; p x; c; p/x x; p/b z",
        &format!(
            r#"
z='{ZEROS}'
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert r[1]['output']=='display 1: /x x\n  1: x = 0x00000000\n'
assert r[4]['hit']=='until q == 1'
assert r[4]['output'].endswith('displays:\n  1: x = 0x00000002 park=peak\n  2: z = 0 (0x00000000) park=NullZero\n  3: q = 0b'+z+'1\n')
assert [e['value'] for e in r[4]['displays']]==['x = 0x00000002 park=peak','z = 0 (0x00000000) park=NullZero','q = 0b'+z+'1']
want=['x = 0x00000002 park=peak','z = 0b'+z+'0 park=NullZero','p.x = 1 park=peak','w = 4294967298 park=peak','w = 0x0000000100000002 park=peak','w__lo = 0x00000002 park=peak','q = 0b'+z+'1','p.y = 0','x = 2 (0x00000002) park=peak']
assert [j['output'] for j in r[5:14]]==[t+'\n' for t in want]
assert r[14]['phase']=='completed'
assert r[14]['output'].endswith('displays:\n  1: x = 0x00000002\n  2: z = 0 (0x00000000)\n  3: q = 0b'+z+'1\n')
assert r[15]['output']=='x = 0x00000002\n' and r[16]['output']=='z = 0b'+z+'0\n'
"#
        ),
    );
    script(
        "x a z\nprocedure main\n x += 2; x <=> m[a]; park x; parkz z; wakez z; wake x\n",
        &["--store", "3,0,0 m 9,8"],
        "step 4; p/x x; p/u z; p/d z; p/x m[0]; p/b a; display/d x; display m[0]",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert [j['output'] for j in r[2:7]]==[t+'\n' for t in ['x = 0x00000009 park=peak','z = 0 park=NullZero','z = 0 park=NullZero','m[0] = 0x00000005','a = 0b'+'0'*32]]
assert r[7]['output']=='display 1: /d x\n  1: x = 9 park=peak\n'
assert r[8]['output']=='display 2: m[0]\n  2: m[0] = 5 (0x00000005)\n'
"#,
    );
}

#[test]
fn debug_sub_keywords_ignore_case() {
    let leaf = 1 + SRC.lines().position(|l| l.contains("x += 1")).unwrap();
    script(
        SRC,
        &[],
        &format!(
            "break {leaf} IF x == 2; BREAK leaf If x >= 1; watch x iF x > 2; WATCH p.x IF p.x == 3; breaks; watches; DISABLE B 1; Disable Break 2; DISABLE W x; disable WATCH p.x; breaks; watches; c; rc; ENABLE B 1; Enable BREAK 2; ENABLE W x; enable Watch p.x; display x; DISABLE D 1; ENABLE DISPLAY 1; breaks; watches; c; c; break {leaf} iff x == 2; watch x IFF x > 2; disable BRK 1; break {leaf} IF; watch x if"
        ),
        &format!(
            r#"
assert all(j['ok'] for j in r[1:26]), [j for j in r if not j['ok']]
assert r[1]['output']=='breakpoint 1: {leaf} if x == 2\n' and r[2]['output']=='breakpoint 2: leaf if x >= 1\n'
assert r[3]['output']=='watch x if x > 2\n' and r[4]['output']=='watch p.x if p.x == 3\n'
on=('breakpoints:\n  1: line {leaf} if x == 2\n  2: procedure leaf if x >= 1\n','watches:\n  p.x if p.x == 3\n  x if x > 2\n')
assert (r[5]['output'],r[6]['output'])==on
assert [j['output'] for j in r[7:11]]==['disabled breakpoint 1\n','disabled breakpoint 2\n','disabled watch x\n','disabled watch p.x\n']
assert r[11]['output']==on[0].replace('\n  2',' [disabled]\n  2')[:-1]+' [disabled]\n'
assert r[12]['output']=='watches:\n  p.x if p.x == 3 [disabled]\n  x if x > 2 [disabled]\n'
assert (r[13]['hit'],r[13]['phase'])==(None,'completed') and (r[14]['hit'],r[14]['step'])==(None,0)
assert [j['output'] for j in r[15:19]]==['enabled breakpoint 1\n','enabled breakpoint 2\n','enabled watch x\n','enabled watch p.x\n']
assert r[20]['output']=='disabled display 1\n' and r[21]['output']=='enabled display 1\n'
assert (r[22]['output'],r[23]['output'])==on
assert r[24]['hit']=='watch p.x if p.x == 3' and r[24]['vars']['p__x']==3
assert r[25]['hit']=='breakpoint 2' and r[25]['vars']['x']==1
e=[j.get('error') for j in r]
assert e[26]=='expected break LINE|PROC [if LHS OP RHS]' and e[27]=='expected watch TARGET [if LHS OP RHS]'
assert e[28]=='expected disable break|b ID | watch|w TARGET | display|d ID'
assert e[29]==e[26] and e[30]==e[27]
"#
        ),
    );
}

#[test]
fn debug_v6_commands_do_not_repeat_on_empty_input_and_show_in_help() {
    let file = Temp::with("debug-v6.rc", SRC);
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
        .write_all(b"step\ndisplay x\n\ndisplays\n\ndisable d 1\n\nenable d 1\n\np/b s8\n\nundisplay 1\n\nquit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    for (needle, count) in [
        ("display 1: x\n  1: x = 1 (0x00000001)\n", 1),
        ("displays:\n  1: x\n", 1),
        ("disabled display 1\n", 1),
        ("enabled display 1\n", 1),
        ("removed display 1\n", 1),
        ("s8 = 0b", 1),
        ("displays:\n  1: x = 1 (0x00000001)\n", 4),
        ("step 1 / ", 1),
        ("step 2 / ", 1),
        ("step 3 / ", 1),
        ("step 4 / ", 1),
        ("step 5 / ", 1),
        ("step 6 / ", 1),
        ("step 7 / ", 1),
        ("step 8 / ", 0),
    ] {
        assert_eq!(shown.matches(needle).count(), count, "{needle}: {shown}");
    }
    let r = recant(&[
        "debug",
        file.path().to_str().unwrap(),
        "--opt",
        "--commands",
        "display x; display/b s8; step 2; help",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for needle in [
        "source unavailable\nlast: main forward update Sub\n  s8: 0 -> 4294967293\ndisplays:\n  1: x = 1 (0x00000001)\n  2: s8 = 0b11111101\n",
        "print/b TARGET (p/b TARGET): binary with a 0b prefix at the declared width",
        "display TARGET, display/x|u|d|b TARGET: show TARGET after each navigation command",
        "displays, undisplay ID: list or remove them.",
        "disable display|d ID, enable display|d ID",
        "Sub-keywords ignore case: IF in break and watch",
        "disable break|b ID | watch|w TARGET, enable break|b ID | watch|w TARGET",
        "print/x|u|d TARGET (p/x|u|d TARGET)",
        "goto and restart ignore breakpoints and watches.",
    ] {
        assert!(r.out.contains(needle), "{needle}: {}", r.out);
    }
}
