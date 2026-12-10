#![doc = "`recant debug` v5 (#1634): `eval COND`, `disable`/`enable` for breakpoints and watches, and `print/x|u|d` formatted integers, through the real binary."]

use crate::debug::script;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const SRC: &str = "edition \"2027\"
enum Mode { A, B, C }
struct Cfg { ok: bool, mode: Mode }
struct Pt { x: u32, y: u32 }
mode: Mode
cfgs: [Cfg; 2]
p: Pt
pts: [Pt; 2]
t: (u32, i32)
x: u32
flag: bool
s: i32
s8: i8
pos8: i8
h: u16
wide: u64
swide: i64
arr: [u32; 2]
fn leaf() {
  x += 1;
}
fn main() {
  x += 1;
  s -= 3;
  s8 -= 3;
  pos8 += 5;
  h += 65535;
  wide += 4294967298;
  swide -= 2;
  p.x += 255;
  t.0 += 7;
  t.1 -= 1;
  pts[1].y += 9;
  retag mode: Mode::A -> Mode::B;
  retag cfgs[0].mode: Mode::A -> Mode::C;
  flag ^= 1;
  arr[1] += 4000000000;
  call leaf();
  x += 1;
  call leaf();
  x += 1;
}
";

fn line_of(needle: &str) -> usize {
    1 + SRC.lines().position(|l| l.contains(needle)).unwrap()
}

#[test]
fn debug_eval_reports_conditions_without_moving_the_cursor() {
    script(
        SRC,
        &[],
        "eval x == 0; until flag; eval 3 < x; eval flag; eval !flag; eval mode == Mode::B; eval cfgs[0].mode.tag == Mode::C; eval !(x==1&&!flag) || s8 < 0; eval (x == 9 || flag) && wide >= 0x100000002; back; eval flag; goto 1; eval x == 1; eval !x == 0; EVAL x==1; eval; eval x; eval (x == 1; eval nope == 1",
        r#"
assert all(j['ok'] for j in r[1:16]), [j for j in r if not j['ok']]
assert r[1]['output']=='x == 0 = true\n' and (r[1]['step'],r[1]['hit'])==(0,None)
assert r[2]['hit']=='until flag'
shown=['3 < x = false','flag = true','!flag = false','mode == Mode::B = true','cfgs[0].mode.tag == Mode::C = true','!(x == 1 && !flag) || s8 < 0 = true','(x == 9 || flag) && wide >= 0x100000002 = true']
assert [j['output'] for j in r[3:10]]==[t+'\n' for t in shown]
for j in r[3:10]:
 assert (j['step'],j['hit'],j['vars'],j['memory'])==(r[2]['step'],'until flag',r[2]['vars'],r[2]['memory']), j
assert r[10]['step']==r[2]['step']-1 and r[11]['output']=='flag = false\n' and r[11]['step']==r[10]['step']
assert r[13]['output']=='x == 1 = true\n' and r[13]['step']==1
assert r[14]['output']=='!(x == 0) = true\n' and r[15]['output']=='x == 1 = true\n'
e=[j.get('error') for j in r]
assert e[16]=='expected eval COND' and e[17]=='malformed condition `x`: expected LHS OP RHS'
assert e[18]=='malformed condition `(x == 1`: missing `)`' and e[19]=='unknown variable `nope`'
for j in r[16:20]:
 assert not j['ok'] and (j['step'],j['vars'],j['memory'])==(1,r[13]['vars'],r[13]['memory']), j
"#,
    );
}

#[test]
fn debug_disabled_breakpoints_do_not_stop_until_enabled() {
    let leaf = line_of("x += 1");
    script(
        SRC,
        &[],
        &format!(
            "break {leaf}; break leaf; disable b 1; disable break 2; breaks; c; rc; enable b 1; breaks; c; restart; breaks; goto 2; enable break 2; disable b 1; c; c; c; rc; rc; rc; enable b 1; breaks"
        ),
        &format!(
            r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
total=r[0]['total_steps']
assert r[3]['output']=='disabled breakpoint 1\n' and r[4]['output']=='disabled breakpoint 2\n'
assert r[5]['output']=='breakpoints:\n  1: line {leaf} [disabled]\n  2: procedure leaf [disabled]\n'
assert (r[6]['hit'],r[6]['step'],r[6]['phase'])==(None,total,'completed')
assert (r[7]['hit'],r[7]['step'])==(None,0)
assert r[8]['output']=='enabled breakpoint 1\n'
one='breakpoints:\n  1: line {leaf}\n  2: procedure leaf [disabled]\n'
assert r[9]['output']==one
assert r[10]['hit']=='breakpoint 1' and r[10]['vars']['x']==2
assert r[12]['output']==one and r[12]['step']==0
assert r[13]['step']==2 and r[14]['output']=='enabled breakpoint 2\n'
assert r[16]['hit']==r[17]['hit']=='breakpoint 2' and (r[16]['vars']['x'],r[17]['vars']['x'])==(1,3)
assert r[16]['step']<r[10]['step']<r[17]['step']
assert (r[18]['hit'],r[18]['step'])==(None,total)
assert [j['hit'] for j in r[19:22]]==['breakpoint 2']*3
assert r[23]['output']=='breakpoints:\n  1: line {leaf}\n  2: procedure leaf\n'
"#
        ),
    );
    script(
        SRC,
        &[],
        &format!("break {leaf} if x >= 4; disable b 1; c; enable b 1; rc; c; breaks"),
        &format!(
            r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
assert (r[3]['hit'],r[3]['phase'])==(None,'completed')
assert (r[5]['hit'],r[5]['step'])==(None,0)
assert r[6]['hit']=='breakpoint 1' and r[6]['vars']['x']==4
assert r[7]['output']=='breakpoints:\n  1: line {leaf} if x >= 4\n'
"#
        ),
    );
}

#[test]
fn debug_disabled_watches_do_not_stop_until_enabled_or_watched_again() {
    script(
        SRC,
        &[],
        "watch x if x >= 2; watch p; watch m[9]; watch pts[1].y; disable w x; disable watch p; disable w m[9]; disable w pts[1].y; watches; c; rc; enable w p; enable watch m[9]; watches; c; c; c; restart; watches; goto 1; enable w x; enable w pts[1].y; disable w p; disable w m[9]; c; c; c; c; rc; watch p; watches; disable w x; watch x if x >= 2; watches",
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
total=r[0]['total_steps']
names=['m[9]','p','pts[1].y','x if x >= 2']
def listed(off):
 return 'watches:\n'+''.join('  '+n+(' [disabled]' if n in off else '')+'\n' for n in names)
assert [j['output'] for j in r[5:9]]==['disabled watch '+n+'\n' for n in ('x','p','m[9]','pts[1].y')]
assert r[9]['output']==listed(names)
assert (r[10]['hit'],r[10]['step'],r[10]['phase'])==(None,total,'completed')
assert (r[11]['hit'],r[11]['step'])==(None,0)
assert r[12]['output']=='enabled watch p\n' and r[13]['output']=='enabled watch m[9]\n'
assert r[14]['output']==listed(['pts[1].y','x if x >= 2'])
assert r[15]['hit']=='watch p' and r[15]['vars']['p__x']==255 and r[15]['memory'][7]==0
assert r[16]['hit']=='watch m[9]' and r[16]['memory'][9]==4000000000 and r[16]['vars']['x']==1
assert (r[17]['hit'],r[17]['step'])==(None,total)
assert r[19]['output']==r[14]['output'] and r[19]['step']==0
assert r[25]['hit']=='watch pts[1].y' and r[25]['memory'][7]==9 and r[25]['vars']['p__x']==255
assert [j['hit'] for j in r[26:30]]==['watch x if x >= 2']*4
assert [j['vars']['x'] for j in r[26:30]]==[2,3,4,3]
assert r[26]['memory'][9]==4000000000
assert r[30]['output']=='watch p\n' and r[31]['output']==listed(['m[9]'])
assert r[33]['output']=='watch x if x >= 2\n' and r[34]['output']==r[31]['output']
"#,
    );
}

#[test]
fn debug_disable_and_enable_report_clear_errors_and_keep_state() {
    script(
        SRC,
        &[],
        "break leaf; watch x; step; disable; disable b; disable foo 1; enable b 9; disable b x; enable w nope; enable w s; disable b 1 2; enable; disable watch; enable w m[999]; breaks; watches; c",
        r#"
e=[j.get('error') for j in r]
for j in r[4:15]:
 assert not j['ok'] and (j['step'],j['vars'],j['memory'])==(1,r[3]['vars'],r[3]['memory']), j
shape=lambda v: 'expected '+v+' break|b ID | watch|w TARGET | display|d ID'
assert e[4]==e[5]==e[6]==e[11]==e[13]==shape('disable') and e[12]==shape('enable')
assert e[7]=='unknown breakpoint 9' and e[8]=='expected an unsigned integer, got `x`'
assert e[9]=='unknown watch target `nope`' and e[10]=='unknown watch s'
assert e[14]=='unknown watch target `m[999]`'
assert r[15]['output']=='breakpoints:\n  1: procedure leaf\n' and r[16]['output']=='watches:\n  x\n'
assert r[17]['hit']=='breakpoint 1'
"#,
    );
}

#[test]
fn debug_formatted_print_shows_integers_at_their_declared_width() {
    let targets = [
        "p/x x",
        "p/u s",
        "p/d s",
        "p/x s",
        "p/d s8",
        "p/u s8",
        "p/x s8",
        "p/d pos8",
        "p/u pos8",
        "p/x pos8",
        "p/x h",
        "p/u h",
        "p/d h",
        "p/x wide",
        "p/u wide",
        "p/d wide",
        "p/d swide",
        "p/u swide",
        "p/x swide",
        "print/x p.x",
        "print/u p.x",
        "print/d t.0",
        "p/d t.1",
        "p/x t.1",
        "p/x pts[1].y",
        "p/u cfgs[0].mode.tag",
        "p/x mode.tag",
        "p/x p__x",
        "p/d swide__lo",
        "p/x m[9]",
        "p/u m[9]",
        "p/d m[9]",
        "p/d arr[1]",
        "P/X arr[1]",
    ];
    script(
        SRC,
        &[],
        &format!(
            "c; {}; p x; print p; back; p/d s; restart; p/x wide",
            targets.join("; ")
        ),
        r#"
assert all(j['ok'] for j in r[1:]), [j for j in r if not j['ok']]
want=['x = 0x00000005','s = 4294967293','s = -3','s = 0xfffffffd','s8 = -3','s8 = 253','s8 = 0x000000fd','pos8 = 5','pos8 = 5','pos8 = 0x00000005','h = 0x0000ffff','h = 65535','h = -1','wide = 0x0000000100000002','wide = 4294967298','wide = 4294967298','swide = -2','swide = 18446744073709551614','swide = 0xfffffffffffffffe','p.x = 0x000000ff','p.x = 255','t.0 = 7','t.1 = -1','t.1 = 0xffffffff','pts[1].y = 0x00000009','cfgs[0].mode.tag = 2','mode.tag = 0x00000001','p__x = 0x000000ff','swide__lo = -2','m[9] = 0xee6b2800','m[9] = 4000000000','m[9] = -294967296','arr[1] = -294967296','arr[1] = 0xee6b2800']
n=len(want)
assert [j['output'] for j in r[2:2+n]]==[t+'\n' for t in want]
for j in r[2:4+n]:
 assert (j['step'],j['hit'],j['vars'],j['memory'])==(r[1]['step'],None,r[1]['vars'],r[1]['memory']), j
assert r[2+n]['output']=='x = 5 (0x00000005)\n'
assert r[3+n]['output']=='p__x = 255 (0x000000ff)\np__y = 0 (0x00000000)\n'
assert r[5+n]['output']=='s = -3\n' and r[5+n]['step']==r[1]['step']-1
assert r[7+n]['output']=='wide = 0x0000000000000000\n' and r[7+n]['step']==0
"#,
    );
    script(
        "x a\nprocedure main\n x -= 5; x <=> m[a]\n",
        &["--store", "3,0 m 9,8"],
        "c; p/x x; p/u x; p/x m[0]; p/u m[0]; p/d m[0]; p/d m[1]; p/x a; p/x nope; p/x m[2]; p x",
        r#"
assert all(j['ok'] for j in r[1:9]), [j for j in r if not j['ok']]
assert [j['output'] for j in r[2:9]]==[t+'\n' for t in ['x = 0x00000009','x = 9','m[0] = 0xfffffffe','m[0] = 4294967294','m[0] = -2','m[1] = 8','a = 0x00000000']]
assert not r[9]['ok'] and r[9]['error']=='unknown variable or struct prefix'
assert not r[10]['ok'] and r[10]['error']=='memory address `m[2]` is out of range'
assert r[11]['output']=='x = 9 (0x00000009)\n'
"#,
    );
}

#[test]
fn debug_formatted_print_refuses_bad_formats_and_non_integer_targets() {
    script(
        SRC,
        &[],
        "step; p/x; print/d; p/x a b; p/z x; p/ x; print/foo x; p/xx x; p/x flag; p/u mode; p/d p; p/x arr; p/x t; p/x pts; p/x cfgs[0]; p/x cfgs[0].ok; p/x nope; p/x m[999]; p/x p.nope; p/x pts[5].y; p/x m[x]; p/x x",
        r#"
e=[j.get('error') for j in r]
for j in r[2:22]:
 assert not j['ok'] and (j['step'],j['vars'],j['memory'])==(1,r[1]['vars'],r[1]['memory']), j
assert e[2]=='format requires a target: p/x TARGET' and e[3]=='format requires a target: print/d TARGET'
assert e[4]=='expected one target'
for i,v in ((5,'p/z'),(6,'p/'),(7,'print/foo'),(8,'p/xx')):
 assert e[i]=='unknown print format in `'+v+'`: use /x, /u, /d, or /b', e[i]
refused=lambda f,t: 'format `/'+f+'` applies to integer targets, not `'+t+'`'
assert e[9]==refused('x','flag') and e[10]==refused('u','mode') and e[11]==refused('d','p')
assert [e[i] for i in range(12,17)]==[refused('x',t) for t in ('arr','t','pts','cfgs[0]','cfgs[0].ok')]
assert e[17]=='unknown variable or struct prefix'
assert e[18]=='memory address `m[999]` is out of range' and e[19]=='unknown field `nope`'
assert 'pts' in e[20] and e[21]=='expected an unsigned integer, got `x`'
assert r[22]['ok'] and r[22]['output']=='x = 0x00000001\n'
"#,
    );
}

#[test]
fn debug_v5_commands_do_not_repeat_on_empty_input_and_show_in_help() {
    let file = Temp::with("debug-v5.rc", SRC);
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
        .write_all(b"break leaf\nstep\neval x == 1\n\np/x x\n\ndisable b 1\n\nenable b 1\n\nbreaks\np x\nquit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let shown = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{shown}");
    for (needle, count) in [
        ("x == 1 = true\n", 1),
        ("x = 0x00000001\n", 1),
        ("disabled breakpoint 1\n", 1),
        ("enabled breakpoint 1\n", 1),
        ("breakpoints:\n  1: procedure leaf\n", 1),
        ("x = 1 (0x00000001)\n", 1),
        ("step 1 / ", 1),
        ("step 2 / ", 1),
        ("step 3 / ", 1),
        ("step 4 / ", 1),
        ("step 5 / ", 1),
        ("step 6 / ", 0),
    ] {
        assert_eq!(shown.matches(needle).count(), count, "{needle}: {shown}");
    }
    let r = recant(&[
        "debug",
        file.path().to_str().unwrap(),
        "--commands",
        "watch p; disable w p; watches; c; eval !flag == false; p/x wide; help",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for needle in [
        "disabled watch p\nwatches:\n  p [disabled]\n",
        " completed truncated=false",
        "!(flag == false) = true\n",
        "wide = 0x0000000100000002\n",
        "eval COND: print whether COND holds at the cursor",
        "Comparisons bind tighter than !: !x == 0 is !(x == 0).",
        "disable break|b ID | watch|w TARGET, enable break|b ID | watch|w TARGET",
        "print/x|u|d TARGET (p/x|u|d TARGET)",
        "step/s [N], back/b [N], next/n [N], rnext/rn [N]",
        "until LHS OP RHS, runtil LHS OP RHS",
        "break LINE|PROC [if LHS OP RHS], breaks, delete ID",
        "watch PATH|VAR|STRUCT|m[ADDR] [if LHS OP RHS], watches, unwatch TARGET",
        "print/p [VAR|PATH], state [PATH], mem [ADDR [LEN]], bt/backtrace, list/l [RADIUS]",
        "Combine conditions with !, &&, ||, and ( )",
        "goto and restart ignore breakpoints and watches.",
    ] {
        assert!(r.out.contains(needle), "{needle}: {}", r.out);
    }
    assert!(!r.out.contains("hit watch p"), "{}", r.out);
}
