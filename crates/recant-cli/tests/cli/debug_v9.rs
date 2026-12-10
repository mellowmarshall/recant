#![doc = "`recant debug` v9 (#1709): `state/x|u|d|b TARGET`, `mem/x|u|d|b [ADDR [LEN]]`, and the `procs`/`procedures` listing, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const WIDTHS: &str = "edition \"2027\"
struct Pt { x: u32, y: i16 }
p: Pt
a8: u8
b8: i8
a16: u16
b16: i16
a32: u32
b32: i32
a64: u64
b64: i64
flag: bool
arr: [u32; 2]
x: u32
z: u32
fn leaf() {
  x += 1;
}
fn main() {
  a8 += 200;
  b8 -= 3;
  a16 += 65535;
  b16 -= 2;
  a32 += 4000000000;
  b32 -= 7;
  a64 += 4294967298;
  b64 -= 2;
  p.x += 255;
  p.y -= 1;
  arr[1] += 9;
  flag ^= 1;
  call leaf();
  park x;
  parkz z;
  wakez z;
  wake x;
}
";

const MEM: &str =
    "x a z\nprocedure main\n x -= 5; x <=> m[a]; park x; parkz z; wakez z; wake x; a += 1\n";

const STORE: [&str; 2] = ["--store", "3,0,0 m 9,8,4294967295"];

const NESTED: &str = "x\nprocedure leaf\n x += 3\nprocedure outer\n call leaf\nprocedure main\n call outer;\n uncall outer;\n x += 9\n";

const ONES: &str = "11111111111111111111111111111111";

#[test]
fn debug_state_format_shows_every_integer_width() {
    script(
        WIDTHS,
        &[],
        "until x == 1; state/x a8; state/d a8; state/u a8; state/b a8; state/x b8; state/d b8; state/u b8; state/b b8; state/x a16; state/d a16; state/u b16; state/d b16; state/x b16; state/x a32; state/d a32; state/u a32; state/d b32; state/x b32; state/x a64; state/u a64; state/d b64; state/x b64; state/u b64; STATE/X a8; State/D b8; state/x b64__lo",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
want=['a8 = 0x000000c8','a8 = -56','a8 = 200','a8 = 0b11001000','b8 = 0x000000fd','b8 = -3','b8 = 253','b8 = 0b11111101']
want+=['a16 = 0x0000ffff','a16 = -1','b16 = 65534','b16 = -2','b16 = 0x0000fffe']
want+=['a32 = 0xee6b2800','a32 = -294967296','a32 = 4000000000','b32 = -7','b32 = 0xfffffff9']
want+=['a64 = 0x0000000100000002','a64 = 4294967298','b64 = -2','b64 = 0xfffffffffffffffe','b64 = 18446744073709551614']
want+=['a8 = 0x000000c8','b8 = -3','b64__lo = 0xfffffffe']
assert [j['output'] for j in r[2:]]==[t+'\n' for t in want]
for j in r[2:]:
 assert (j['step'],j['vars'],j['memory'],j['parks'])==(r[1]['step'],r[1]['vars'],r[1]['memory'],r[1]['parks']), j
"#,
    );
}

#[test]
fn debug_state_format_matches_formatted_print_on_paths_memory_and_parks() {
    script(
        WIDTHS,
        &[],
        "until x == 1; park; park; state/x p.x; p/x p.x; state/d p.y; p/d p.y; state/u arr[1]; p/u arr[1]; state/b arr[1]; p/b arr[1]; state/x x; p/x x; state/d z; p/d z; state/b z; p/b z; c; state/x x; state/d z",
        r#"
o=[j.get('output') for j in r]
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
for i in range(4,18,2):
 assert o[i]==o[i+1], (o[i],o[i+1])
assert [o[i] for i in (4,6,8,10)]==['p.x = 0x000000ff\n','p.y = -1\n','arr[1] = 9\n','arr[1] = 0b'+'0'*28+'1001\n']
assert o[12]=='x = 0x00000001 park=peak\n' and o[14]=='z = 0 park=NullZero\n'
assert o[16]=='z = 0b'+'0'*32+' park=NullZero\n'
assert r[18]['phase']=='completed' and o[19]=='x = 0x00000001\n' and o[20]=='z = 0\n'
"#,
    );
    script(
        MEM,
        &STORE,
        "step 4; state/x m[0]; state/d m[0]; state/u m[0]; state/b m[2]; state/d m[2]; state/x x; state/d z; state/x a; state/x m[3]; state/x m[x]; p/x m[0]",
        &format!(
            r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert o[2:10]==[t+'\n' for t in ['m[0] = 0xfffffffe','m[0] = -2','m[0] = 4294967294','m[2] = 0b{ONES}','m[2] = -1','x = 0x00000009 park=peak','z = 0 park=NullZero','a = 0x00000000']]
assert e[10]=='memory address `m[3]` is out of range'
assert e[11]=='expected an unsigned integer, got `x`' and o[12]==o[2]
"#
        ),
    );
}

#[test]
fn debug_state_format_refuses_bad_formats_arguments_and_non_integer_targets() {
    script(
        WIDTHS,
        &[],
        "step; state/x; STATE/D; state/x a8 b8; state/z x; state/ x; state/xx x; state/foo x; state/x flag; state/u p; state/d arr; state/b flag; state/x nope; state/x p.nope; state/x arr[5]; p/x; print/d; state/x a8; state",
        r#"
e=[j.get('error') for j in r]
for j in r[2:18]:
 assert not j['ok'] and (j['step'],j['vars'],j['memory'])==(1,r[1]['vars'],r[1]['memory']), j
assert e[2]=='format requires a target: state/x TARGET' and e[3]=='format requires a target: state/d TARGET'
assert e[4]=='expected one target'
for i,v in ((5,'state/z'),(6,'state/'),(7,'state/xx'),(8,'state/foo')):
 assert e[i]=='unknown state format in `'+v+'`: use /x, /u, /d, or /b', e[i]
refused=lambda f,t: 'format `/'+f+'` applies to integer targets, not `'+t+'`'
assert [e[i] for i in (9,10,11,12)]==[refused('x','flag'),refused('u','p'),refused('d','arr'),refused('b','flag')]
assert e[13]=='unknown variable or struct prefix' and e[14]=='unknown field `nope`' and 'arr' in e[15]
assert e[16]=='format requires a target: p/x TARGET' and e[17]=='format requires a target: print/d TARGET'
assert r[18]['ok'] and r[18]['output']=='a8 = 0x000000c8\n'
assert r[19]['ok'] and 'a8' in r[19]['output'] and 'flag' in r[19]['output']
"#,
    );
}

#[test]
fn debug_mem_format_shows_windows_in_each_format() {
    script(
        MEM,
        &STORE,
        "step 2; mem; mem/x; MEM/X; mem/d; mem/u; mem/b; mem/x 1; mem/d 2; mem/u 2 1; mem/b 2 1; mem/d 1 2; mem/x 0 3; Mem/U 0 1",
        &format!(
            r#"
o=[j.get('output') for j in r]
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert o[2]=='m[0] = 4294967294 (0xfffffffe)\nm[1] = 8 (0x00000008)\nm[2] = 4294967295 (0xffffffff)\n'
assert o[3]==o[4]==o[13]=='m[0] = 0xfffffffe\nm[1] = 0x00000008\nm[2] = 0xffffffff\n'
assert o[5]=='m[0] = -2\nm[1] = 8\nm[2] = -1\n'
assert o[6]=='m[0] = 4294967294\nm[1] = 8\nm[2] = 4294967295\n'
assert o[7]=='m[0] = 0b'+'1'*31+'0\nm[1] = 0b'+'0'*28+'1000\nm[2] = 0b{ONES}\n'
assert o[8]=='m[1] = 0x00000008\nm[2] = 0xffffffff\n' and o[9]=='m[2] = -1\n'
assert o[10]=='m[2] = 4294967295\n' and o[11]=='m[2] = 0b{ONES}\n'
assert o[12]=='m[1] = 8\nm[2] = -1\n' and o[14]=='m[0] = 4294967294\n'
for j in r[2:]:
 assert (j['step'],j['vars'],j['memory'],j['parks'])==(2,r[1]['vars'],r[1]['memory'],r[1]['parks']), j
"#
        ),
    );
}

#[test]
fn debug_mem_format_keeps_the_bounds_and_argument_errors_of_mem() {
    script(
        MEM,
        &STORE,
        "mem/x 1 0; mem/d 0 0; mem 1 0; mem/x 3; mem 3; mem/x 4; mem/x 1 5; mem 1 5; mem/x 0 4; mem/x 1 2 3; MEM/D 1 2 3; mem 1 2 3; mem/z; mem/; mem/xx 0; mem/foo 0 1; mem/x q; mem/x 0 q; mem/x 2",
        r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert o[1]==o[2]==o[3]=='no memory words\n'
assert e[4]==e[5]==e[6]=='memory address out of range'
assert e[7]==e[8]==e[9]=='memory range out of bounds'
assert e[10]=='expected mem/x [ADDR [LEN]]' and e[11]=='expected mem/d [ADDR [LEN]]'
assert e[12]=='expected mem [ADDR [LEN]]'
for i,v in ((13,'mem/z'),(14,'mem/'),(15,'mem/xx'),(16,'mem/foo')):
 assert e[i]=='unknown mem format in `'+v+'`: use /x, /u, /d, or /b', e[i]
assert e[17]==e[18]=='expected an unsigned integer, got `q`'
assert o[19]=='m[2] = 0xffffffff\n' and all(j['step']==0 for j in r)
"#,
    );
    script(
        "a b\nprocedure main\n a += 3;\n b += a\n",
        &[],
        "mem; mem/x; mem/d 0; mem/b 0 0; mem/x 1; mem/x 0 1",
        r#"
o=[j.get('output') for j in r]
e=[j.get('error') for j in r]
assert o[1]==o[2]==o[3]==o[4]=='no memory words\n'
assert e[5]=='memory address out of range' and e[6]=='memory range out of bounds'
"#,
    );
}

#[test]
fn debug_procs_lists_the_names_that_break_accepts() {
    script(
        NESTED,
        &[],
        "procs; procedures; PROCS; Procedures; procs x; procedures 1 2; break leaf; break outer; break main; break nope; continue; procs",
        r#"
o=[j.get('output') for j in r]
a=[j.get('audit') for j in r]
e=[j.get('error') for j in r]
assert o[1]==o[2]==o[3]==o[4]==o[12]=='procedures (3):\n  main\n  leaf\n  outer\n'
want={'command':'procs','count':3,'procedures':['main','leaf','outer']}
assert a[1]==a[2]==a[3]==a[4]==a[12]==want
assert e[5]==e[6]=='too many arguments' and 'audit' not in r[5]
assert o[7:10]==['breakpoint 1: leaf\n','breakpoint 2: outer\n','breakpoint 3: main\n']
assert not r[10]['ok'] and 'nope' in e[10]
assert r[11]['hit'] is not None and r[11]['step']>0 and r[12]['step']==r[11]['step']
assert all(j['step']==0 for j in r[:11])
"#,
    );
    script(
        WIDTHS,
        &[],
        "procs",
        r#"
assert r[1]['output']=='procedures (2):\n  main\n  leaf\n'
assert r[1]['audit']=={'command':'procs','count':2,'procedures':['main','leaf']}
"#,
    );
    script(
        MEM,
        &STORE,
        "procs",
        r#"
assert r[1]['output']=='procedures (1):\n  main\n'
assert r[1]['audit']=={'command':'procs','count':1,'procedures':['main']}
"#,
    );
}

#[test]
fn debug_every_listed_procedure_sets_a_breakpoint() {
    let file = Temp::with("debug-v9.rc", NESTED);
    let path = file.path().to_str().unwrap();
    let listed = recant(&["debug", path, "--commands", "procs"]);
    assert_eq!(listed.code, Exit::Ok, "{listed:?}");
    let names: Vec<_> = listed
        .out
        .lines()
        .skip_while(|l| *l != "procedures (3):")
        .skip(1)
        .map(str::trim)
        .collect();
    assert_eq!(names, ["main", "leaf", "outer"], "{}", listed.out);
    let commands: Vec<_> = names.iter().map(|n| format!("break {n}")).collect();
    let r = recant(&[
        "debug",
        path,
        "--commands",
        &format!("{}; breaks", commands.join("; ")),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.contains(
            "breakpoints:\n  1: procedure main\n  2: procedure leaf\n  3: procedure outer\n"
        ),
        "{}",
        r.out
    );
    assert!(!r.out.contains("error:"), "{}", r.out);
}

#[test]
fn debug_v9_commands_keep_the_cursor_prev_and_displays() {
    script(
        MEM,
        &STORE,
        "display/x x; step 3; goto 1; state/x x; state/d m[0]; mem/x; mem/d 1 2; procs; procedures; state/x nope; mem/x 9; procs x; goto prev; state/u x; mem/b 0 1; procs; goto prev; displays",
        r#"
o=[j.get('output') for j in r]
assert (r[2]['step'],r[3]['step'])==(3,1)
for j in r[4:13]:
 assert (j['step'],j['hit'],j['vars'],j['memory'],j['parks'])==(1,r[3]['hit'],r[3]['vars'],r[3]['memory'],r[3]['parks']), j
 assert 'displays:' not in j.get('output','') and j['displays']==r[3]['displays'], j
assert [j['ok'] for j in r[4:13]]==[True]*6+[False]*3
assert r[13]['step']==3
for j in r[14:17]:
 assert j['ok'] and j['step']==3 and 'displays:' not in j['output'], j
assert r[17]['step']==1 and o[18]=='displays:\n  1: /x x\n'
"#,
    );
}

fn human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug-v9.rc", source);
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

#[test]
fn debug_v9_human_output_shows_formats_listing_and_errors() {
    let shown = human(
        MEM,
        &STORE,
        "step 4; STATE/X x; state/d m[2]; MEM/X 1; mem/d 2 1; mem/u 0 0; PROCS; procedures; state/x; state/q x; mem/q; mem/x 1 2 3; procs now",
    );
    for (needle, count) in [
        ("x = 0x00000009 park=peak\n", 1),
        ("m[2] = -1\n", 2),
        ("m[1] = 0x00000008\nm[2] = 0xffffffff\n", 1),
        ("no memory words\n", 1),
        ("procedures (1):\n  main\n", 2),
        ("error: format requires a target: state/x TARGET\n", 1),
        (
            "error: unknown state format in `state/q`: use /x, /u, /d, or /b\n",
            1,
        ),
        (
            "error: unknown mem format in `mem/q`: use /x, /u, /d, or /b\n",
            1,
        ),
        ("error: expected mem/x [ADDR [LEN]]\n", 1),
        ("error: too many arguments\n", 1),
        ("step 4 / ", 1),
    ] {
        assert_eq!(shown.matches(needle).count(), count, "{needle}: {shown}");
    }
}

#[test]
fn debug_v9_commands_do_not_repeat_on_empty_input() {
    let file = Temp::with("debug-v9.rc", MEM);
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", file.path().to_str().unwrap()])
        .args(STORE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"step\nstate/x x\n\nmem/d 2\n\nprocs\n\nprocedures\n\nquit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    for (needle, count) in [
        ("x = 0xfffffffe\n", 1),
        ("m[2] = -1\n", 1),
        ("procedures (1):\n  main\n", 2),
        ("step 1 / ", 1),
        ("step 2 / ", 1),
        ("step 3 / ", 1),
        ("step 4 / ", 1),
        ("step 5 / ", 1),
        ("step 6 / ", 0),
    ] {
        assert_eq!(shown.matches(needle).count(), count, "{needle}: {shown}");
    }
}

#[test]
fn debug_v9_commands_run_from_a_script_file() {
    let file = Temp::with("debug-v9.rc", MEM);
    let path = file.path().to_str().unwrap();
    let lines = Temp::with(
        "debug-v9.cmds",
        "# v9\nstep 2\n\nstate/x x\nmem/d\nprocs\nmem/x 7\nquit\nprocs\n",
    );
    let lines = lines.path().to_str().unwrap();
    let r = recant(&[&["debug", path, "--script", lines][..], &STORE[..]].concat());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.ends_with(
            "x = 0x00000009\nm[0] = -2\nm[1] = 8\nm[2] = -1\nprocedures (1):\n  main\nerror: memory address out of range\nbye\n"
        ),
        "{}",
        r.out
    );
    let r = recant(
        &[
            &["debug", path, "--json", "--script", lines][..],
            &STORE[..],
        ]
        .concat(),
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    crate::debug::check(
        &r.out,
        r#"
assert [j.get('command') for j in r[1:]]==['step 2','state/x x','mem/d','procs','mem/x 7','quit']
assert r[2]['output']=='x = 0x00000009\n' and r[3]['output']=='m[0] = -2\nm[1] = 8\nm[2] = -1\n'
assert r[4]['audit']=={'command':'procs','count':1,'procedures':['main']}
assert r[5]['error']=='memory address out of range' and all(j['step']==2 for j in r[1:])
"#,
    );
}

#[test]
fn debug_v9_help_documents_the_commands_and_keeps_the_older_lines() {
    let shown = human(MEM, &STORE, "help");
    for needle in [
        "state/x|u|d|b TARGET: show one integer target as print/x|u|d|b does (STATE/X also\nworks).",
        "mem/x|u|d|b [ADDR [LEN]]: show each memory word of the mem window in one\nformat at 32 bits (MEM/X also works).",
        "procs/procedures: list the procedure names that break PROC accepts, main first.",
        "state/FMT, mem/FMT, and procs do not move the cursor and do not repeat on empty\ninput.",
        "step/s [N], back/b [N], next/n [N], rnext/rn [N]",
        "print/p [VAR|PATH], state [PATH], mem [ADDR [LEN]], bt/backtrace, list/l [RADIUS]",
        "print/x|u|d TARGET (p/x|u|d TARGET)",
        "print/b TARGET (p/b TARGET)",
        "display TARGET, display/x|u|d|b TARGET",
        "init is step 0 and now is the cursor step (INIT and NOW also work) in goto and\ndiff; a mark named init or now is @init or @now.",
    ] {
        assert!(shown.contains(needle), "{needle}: {shown}");
    }
    script(
        MEM,
        &STORE,
        "help",
        r#"
assert r[1]['ok'] and r[1]['step']==0
for t in ('state/x|u|d|b TARGET','mem/x|u|d|b [ADDR [LEN]]','procs/procedures'):
 assert t in r[1]['output'], t
"#,
    );
}
