#![doc = "`recant repl` v7 (#1653): `:p/x|u|d|b` formatted inspection, `:diff [zero]`, `:limits reset` with `:limits budget 0`, and the linear-time held `:quit` scan, through the real binary."]

use crate::repl_v2::{json, repl};
use std::time::{Duration, Instant};

const DEFS: &str = "enum Mode { A, B }; struct Point { x: i32, y: i32 }; x: u32; b8: u8; s8: i8; \
    h: u16; sh: i16; si: i32; flag: bool; wide: u64; swide: i64; md: Mode; p: Point; \
    t: (u32, i64); a: [u32; 2]; grid: [[u32; 3]; 2]; pts: [Point; 2]";

const SETS: &str = ":set x 0xdeadbeef; :set b8 200; :set s8 -2; :set h 0x8001; :set sh -3; \
    :set si -5; :set flag true; :set wide 0x123456789abcdef0; :set swide -3; :set p.x -7; \
    :set t.0 9; :set t.1 -5; :set a[0] 3; :set grid[1][2] 5; :set pts[1].x -7";

const LOOP: &str = "x: u32; fn main() { for i in 0..50 { x += 1 } }";

fn after<'a>(out: &'a str, mark: &str) -> &'a str {
    let at = out
        .rfind(mark)
        .unwrap_or_else(|| panic!("{mark:?} not in {out}"));
    &out[at + mark.len()..]
}

fn formatted(commands: &str) -> String {
    let out = repl(&[], &format!("{DEFS}; {SETS}; :items; {commands}"));
    after(&out, "  pts: [Point; 2]\n").to_owned()
}

#[test]
fn repl_v7_formats_every_integer_width() {
    assert_eq!(
        formatted(
            ":p/x x; :p/u x; :p/d x; :p/b x; :p/x b8; :p/u b8; :p/d b8; :p/b b8; :p/x s8; \
             :p/u s8; :p/d s8; :p/b s8; :p/x h; :p/u h; :p/d h; :p/b h; :p/x sh; :p/d sh; \
             :p/x si; :p/u si; :p/d si; :p/x wide; :p/u wide; :p/d wide; :p/b wide; \
             :p/x swide; :p/u swide; :p/d swide"
        ),
        "x = 0xdeadbeef\nx = 3735928559\nx = -559038737\n\
         x = 0b11011110101011011011111011101111\n\
         b8 = 0x000000c8\nb8 = 200\nb8 = -56\nb8 = 0b11001000\n\
         s8 = 0x000000fe\ns8 = 254\ns8 = -2\ns8 = 0b11111110\n\
         h = 0x00008001\nh = 32769\nh = -32767\nh = 0b1000000000000001\n\
         sh = 0x0000fffd\nsh = -3\n\
         si = 0xfffffffb\nsi = 4294967291\nsi = -5\n\
         wide = 0x123456789abcdef0\nwide = 1311768467463790320\nwide = 1311768467463790320\n\
         wide = 0b0001001000110100010101100111100010011010101111001101111011110000\n\
         swide = 0xfffffffffffffffd\nswide = 18446744073709551613\nswide = -3\n"
    );
}

#[test]
fn repl_v7_formats_paths_lowered_words_and_memory() {
    assert_eq!(
        formatted(
            ":print/d p.x; :state/x p.x; :state/x t.0; :p/d t.1; :p/x t.1; :p/x a[0]; \
             :p/b a[1]; :p/u grid[1][2]; :print/d pts[1].x; :p/x pts[1].x; :p/x p__x; \
             :p/d p__x; :p/u wide__hi; :p/x m[0]; :p/d m[0x9]; :p/u m[7]; :p/b m[1]; \
             :p/x   x  ; :store"
        ),
        "p.x = -7\np.x = 0xfffffff9\nt.0 = 0x00000009\nt.1 = -5\nt.1 = 0xfffffffffffffffb\n\
         a[0] = 0x00000003\na[1] = 0b00000000000000000000000000000000\ngrid[1][2] = 5\n\
         pts[1].x = -7\npts[1].x = 0xfffffff9\np__x = 0xfffffff9\np__x = -7\n\
         wide__hi = 305419896\nm[0] = 0x00000003\nm[9] = -7\nm[7] = 5\n\
         m[1] = 0b00000000000000000000000000000000\nx = 0xdeadbeef\n\
         x = 3735928559 (0xdeadbeef)\nb8 = 200 (0x000000c8)\ns8 = 4294967294 (0xfffffffe)\n\
         h = 32769 (0x00008001)\nsh = 4294967293 (0xfffffffd)\nsi = 4294967291 (0xfffffffb)\n\
         flag = 1 (0x00000001)\nwide.lo = 2596069104 (0x9abcdef0)\n\
         wide.hi = 305419896 (0x12345678)\nswide.lo = 4294967293 (0xfffffffd)\n\
         swide.hi = 4294967295 (0xffffffff)\nmd.tag = 0 (0x00000000)\n\
         p.x = 4294967289 (0xfffffff9)\np.y = 0 (0x00000000)\nt.0 = 9 (0x00000009)\n\
         t.1.lo = 4294967291 (0xfffffffb)\nt.1.hi = 4294967295 (0xffffffff)\n\
         a = [3, 0]\n  a[0] = 3 (0x00000003)\ngrid = [0, 0, 0, 0, 0, 5]\n\
         \x20 grid[5] = 5 (0x00000005)\npts__x = [0, 4294967289]\n\
         \x20 pts__x[1] = 4294967289 (0xfffffff9)\npts__y = [0, 0]\n"
    );
}

#[test]
fn repl_v7_format_refuses_what_is_not_one_integer() {
    assert_eq!(
        formatted(
            ":p/x flag; :p/d md; :p/x p; :p/u t; :p/x a; :p/b grid[1]; :p/x pts[1]; :p/x pts; \
             :p/z x; :state/foo x; :print/ x; :p/xx x; :p/X x; :p/x; :print/d; :state/b; \
             :p/x x y; :state/u x 1; :p/x nope; :p/x p.q; :p/x a[9]; :p/x x.y; :p/x m[12]; \
             :p/x m[z]; :p/x m[-1]; :p/x m[18446744073709551616]; :p/x $t; :p x; :foo/x x; \
             :diff/x x; :p/x x"
        ),
        "error: format `/x` applies to integer targets, not `flag`\n\
         error: format `/d` applies to integer targets, not `md`\n\
         error: format `/x` applies to integer targets, not `p`\n\
         error: format `/u` applies to integer targets, not `t`\n\
         error: format `/x` applies to integer targets, not `a`\n\
         error: format `/b` applies to integer targets, not `grid[1]`\n\
         error: format `/x` applies to integer targets, not `pts[1]`\n\
         error: format `/x` applies to integer targets, not `pts`\n\
         error: unknown format in `:p/z`: use /x, /u, /d, or /b\n\
         error: unknown format in `:state/foo`: use /x, /u, /d, or /b\n\
         error: unknown format in `:print/`: use /x, /u, /d, or /b\n\
         error: unknown format in `:p/xx`: use /x, /u, /d, or /b\n\
         error: unknown format in `:p/X`: use /x, /u, /d, or /b\n\
         error: :p/x requires a target\n\
         error: :print/d requires a target\n\
         error: :state/b requires a target\n\
         error: :p/x takes one target\n\
         error: :state/u takes one target\n\
         error: `nope`: unknown variable `nope`\n\
         error: `p.q`: unknown field `q`\n\
         error: `a[9]`: index 9 is out of bounds for axis 0 of `a` (length 2)\n\
         error: `x.y`: `x` has no fields\n\
         error: m[12] is outside the data memory (12 words)\n\
         error: `m[z]` is not a memory address\n\
         error: `m[-1]` is not a memory address\n\
         error: `m[18446744073709551616]` is not a memory address\n\
         error: `$t` is internal compiler scratch and cannot be inspected\n\
         error: unknown command `:p`; :help lists the commands\n\
         error: unknown command `:foo/x`; :help lists the commands\n\
         error: unknown command `:diff/x`; :help lists the commands\n\
         x = 0xdeadbeef\n"
    );
    assert_eq!(
        repl(&[], ":p/x x; :p/x m[0]; :state/d p.x"),
        "error: `x`: the store is empty\n\
         error: m[0] is outside the data memory (0 words)\n\
         error: `p.x`: the store is empty\n"
    );
}

#[test]
fn repl_v7_format_json_and_redo_preservation() {
    json(
        &repl(
            &["--json"],
            "s: i8; a: [u32; 2]; :set s -2; :set a[1] 7; :undo; :p/x s; :print/d s; \
             :state/b s; :p/u m[0x1]; :p/z s; :p/x; :p/x a; :redo; :p/u m[1]; :p/d s",
        ),
        "p=[j for j in r if j.get('kind')=='print']\n\
         assert len(p)==9 and r[5]['kind']=='undo' and r[13]['kind']=='redo' and r[13]['ok'] is True\n\
         assert [(j['target'],j['format'],j['text']) for j in p[:4]]==[('s','x','s = 0x000000fe\\n'),\
         ('s','d','s = -2\\n'),('s','b','s = 0b11111110\\n'),('m[1]','u','m[1] = 0\\n')]\n\
         assert all(j['ok'] is True and 'value' not in j for j in p[:4])\n\
         assert all(j['store']==r[5]['store'] for j in p[:7])\n\
         assert [j['error'] for j in p[4:7]]==['unknown format in `:p/z`: use /x, /u, /d, or /b',\
         ':p/x requires a target','format `/x` applies to integer targets, not `a`']\n\
         assert all(j['ok'] is False and 'target' not in j for j in p[4:7])\n\
         assert (p[7]['target'],p[7]['format'],p[7]['text'])==('m[1]','u','m[1] = 7\\n')\n\
         assert p[8]['text']=='s = -2\\n' and p[8]['store']['arrays']['a']==[0,7]",
    );
}

#[test]
fn repl_v7_diff_compares_with_the_previous_state() {
    assert_eq!(
        repl(
            &[],
            ":diff; :diff zero; x: u32; :diff; :set x 5; :diff; :diff; :set x 5; :diff; \
             :set x 0xfffffffe; :diff; p: (u32, i64); :diff; :set p.1 -2; :diff; \
             a: [u32; 3]; :diff; :set a[2] 7; :diff; :set m[0] 1; :diff; \
             fn main() { x += 1; a[1] += 4; p.0 += 2 }; :run; :diff; :back; :diff; \
             :drop main; :drop x; :diff; :undo; :diff; :zero; :diff; :reset; :diff; :diff zero"
        ),
        "no previous state to diff\nno changes\ndefined x\nno changes\n\
         x = 5 (0x00000005)\nx: 0 -> 5 (0x00000005)\nx: 0 -> 5 (0x00000005)\n\
         x = 5 (0x00000005)\nno changes\n\
         x = 4294967294 (0xfffffffe)\nx: 5 -> 4294967294 (0xfffffffe)\n\
         defined p\nno changes\n\
         p.1 = -2\np.1.lo: 0 -> 4294967294 (0xfffffffe)\np.1.hi: 0 -> 4294967295 (0xffffffff)\n\
         defined a\nno changes\n\
         a[2] = 7 (0x00000007)\nm[2]: 0 -> 7 (0x00000007)\n\
         a[0] = 1 (0x00000001)\nm[0]: 0 -> 1 (0x00000001)\n\
         defined main\n\
         x: 4294967294 -> 4294967295 (0xffffffff)\np.0: 0 -> 2 (0x00000002)\n\
         a[1]: 0 -> 4 (0x00000004)\n\
         x: 4294967294 -> 4294967295 (0xffffffff)\np.0: 0 -> 2 (0x00000002)\n\
         m[1]: 0 -> 4 (0x00000004)\n\
         x: 4294967295 -> 4294967294 (0xfffffffe)\np.0: 2 -> 0 (0x00000000)\n\
         a[1]: 4 -> 0 (0x00000000)\n\
         x: 4294967295 -> 4294967294 (0xfffffffe)\np.0: 2 -> 0 (0x00000000)\n\
         m[1]: 4 -> 0 (0x00000000)\n\
         dropped main\ndropped x\nx: 4294967294 -> 0 (0x00000000)\nundone\nno changes\n\
         zeroed store\nx: 4294967294 -> 0 (0x00000000)\np.1.lo: 4294967294 -> 0 (0x00000000)\n\
         p.1.hi: 4294967295 -> 0 (0x00000000)\nm[0]: 1 -> 0 (0x00000000)\n\
         m[2]: 7 -> 0 (0x00000000)\n\
         reset\nno changes\nno changes\n"
    );
}

#[test]
fn repl_v7_diff_zero_lists_every_nonzero_word_and_rejects_arguments() {
    assert_eq!(
        repl(
            &[],
            "x: u32; y: u32; p: (u32, i64); a: [u32; 3]; g: [[u32; 2]; 2]; :diff zero; \
             :set y 0x10; :set p.1 -1; :set a[2] 7; :set g[1][0] 9; :diff zero; :diff; \
             :diff foo; :diff zero extra; :diff 0; :diff ZERO; :zero; :diff zero; :diff"
        ),
        "defined x\ndefined y\ndefined p\ndefined a\ndefined g\nno changes\n\
         y = 16 (0x00000010)\np.1 = -1\na[2] = 7 (0x00000007)\ng[1][0] = 9 (0x00000009)\n\
         y: 0 -> 16 (0x00000010)\np.1.lo: 0 -> 4294967295 (0xffffffff)\n\
         p.1.hi: 0 -> 4294967295 (0xffffffff)\nm[2]: 0 -> 7 (0x00000007)\n\
         m[5]: 0 -> 9 (0x00000009)\n\
         m[5]: 0 -> 9 (0x00000009)\n\
         error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `foo`\n\
         error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `zero extra`\n\
         error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `0`\n\
         error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `ZERO`\n\
         zeroed store\nno changes\n\
         y: 16 -> 0 (0x00000000)\np.1.lo: 4294967295 -> 0 (0x00000000)\n\
         p.1.hi: 4294967295 -> 0 (0x00000000)\nm[2]: 7 -> 0 (0x00000000)\n\
         m[5]: 9 -> 0 (0x00000000)\n"
    );
}

#[test]
fn repl_v7_diff_json_and_redo_preservation() {
    json(
        &repl(
            &["--json"],
            ":diff; x: u32; a: [u32; 2]; :set x 5; :set a[1] 7; :diff; :diff zero; :undo; \
             :diff; :diff zero; :diff nope; :redo; :diff; :store",
        ),
        "d=[j for j in r if j.get('kind')=='diff']\n\
         assert len(d)==7 and all(j['ok'] is True for j in d[:5]+d[6:])\n\
         assert d[0]['text']=='no previous state to diff\\n' and d[0]['changes']==[]\n\
         assert d[1]['changes']==[{'target':'m[1]','before':0,'after':7}]\n\
         assert d[1]['text']=='m[1]: 0 -> 7 (0x00000007)\\n'\n\
         assert d[2]['changes']==[{'target':'x','before':0,'after':5},{'target':'m[1]','before':0,'after':7}]\n\
         assert d[2]['text']=='x: 0 -> 5 (0x00000005)\\nm[1]: 0 -> 7 (0x00000007)\\n'\n\
         assert d[3]['changes']==[{'target':'x','before':0,'after':5}]\n\
         assert d[4]['changes']==[{'target':'x','before':0,'after':5}]\n\
         assert d[5]['ok'] is False and 'changes' not in d[5]\n\
         assert d[5]['error']==':diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `nope`'\n\
         assert all(j['store']=={'vars':{'x':5},'arrays':{'a':[0,0]}} for j in d[3:6])\n\
         assert r[-3]['kind']=='redo' and r[-3]['ok'] is True and r[-3]['text']=='redone\\n'\n\
         assert d[6]['changes']==d[1]['changes'] and r[-1]['store']['arrays']['a']==[0,7]",
    );
    let out = repl(
        &[],
        "x: u32; :set x 5; :diff; :undo; :diff zero; :diff; :redo; :store; :redo",
    );
    assert!(
        out.ends_with(
            "x: 0 -> 5 (0x00000005)\nundone\nno changes\nno changes\nredone\n\
             x = 5 (0x00000005)\nerror: nothing to redo\n"
        ),
        "{out}"
    );
}

#[test]
fn repl_v7_limits_budget_zero_and_reset() {
    assert_eq!(
        repl(
            &[
                "--engine", "emu", "--opt", "--fuel", "9", "--budget", "1000", "--steps", "77"
            ],
            ":limits budget 0; :limits budget 0x0; :limits fuel 0; :limits steps 0; \
             :limits budget -1; :limits budget 4294967296; :limits budget 4294967295; \
             :limits fuel 2; :limits steps 5; :engine mir; :opt off; :limits; :limits reset; \
             :limits; :limits reset now; :limits reset 1 2; :limits fuel; :limits gas 1; \
             :limits RESET; :undo"
        ),
        "budget = 0\nbudget = 0\n\
         error: :limits fuel must be in 1..=4294967295, not `0`\n\
         error: :limits steps must be in 1..=18446744073709551615, not `0`\n\
         error: :limits budget must be in 0..=4294967295, not `-1`\n\
         error: :limits budget must be in 0..=4294967295, not `4294967296`\n\
         budget = 4294967295\nfuel = 2\nsteps = 5\nengine: mir\nopt is off\n\
         fuel = 2\nbudget = 4294967295\nsteps = 5\nengine = mir\nopt = off\n\
         fuel = 9\nbudget = 1000\nsteps = 77\nengine = emu\nopt = on\n\
         fuel = 9\nbudget = 1000\nsteps = 77\nengine = emu\nopt = on\n\
         error: :limits reset takes no argument\n\
         error: :limits takes no arguments, or KEY VALUE (fuel, budget, or steps)\n\
         error: :limits takes no arguments, or KEY VALUE (fuel, budget, or steps)\n\
         error: unknown limit `gas`: expected fuel, budget, or steps\n\
         error: :limits takes no arguments, or KEY VALUE (fuel, budget, or steps)\n\
         error: nothing to undo\n"
    );
    json(
        &repl(
            &["--json", "--budget", "64", "--steps", "9"],
            "x: u32; :set x 5; :undo; :limits budget 0; :limits fuel 7; :engine emu; :opt on; \
             :limits reset; :limits; :limits reset x; :limits budget -1; :redo",
        ),
        "keys=lambda j:(j['fuel'],j['budget'],j['steps'],j['engine'],j['opt'])\n\
         l=[j for j in r if j.get('kind')=='limits']\n\
         assert keys(r[0])==(4,64,9,'mir',False)\n\
         assert l[0]['ok'] is True and l[0]['text']=='budget = 0\\n' and keys(l[0])==(4,0,9,'mir',False)\n\
         assert keys(l[1])==(7,0,9,'mir',False)\n\
         assert l[2]['ok'] is True and keys(l[2])==keys(r[0])\n\
         assert l[2]['text']=='fuel = 4\\nbudget = 64\\nsteps = 9\\nengine = mir\\nopt = off\\n'\n\
         assert l[3]['text']==l[2]['text'] and keys(l[3])==keys(r[0])\n\
         assert l[4]['ok'] is False and l[4]['error']==':limits reset takes no argument'\n\
         assert l[5]['ok'] is False and l[5]['error']==':limits budget must be in 0..=4294967295, not `-1`'\n\
         assert all(j['store']['vars']=={'x':0} for j in l)\n\
         assert r[-1]['kind']=='redo' and r[-1]['ok'] is True and r[-1]['store']['vars']=={'x':5}",
    );
}

#[test]
fn repl_v7_limits_reset_and_budget_zero_drive_a_live_loop() {
    let mir = repl(
        &["--budget", "1000"],
        &format!(
            "{LOOP}; :run; :limits budget 0; :run; :roundtrip; :store; :limits reset; :run; \
             :back; :back; :limits budget 0; :run; :store"
        ),
    );
    assert_eq!(
        after(&mir, "defined main\n"),
        "x: 0 -> 50 (0x00000032)\nbudget = 0\n\
         error: stop SFuel: the store is unchanged\n\
         error: roundtrip: the forward run failed: stop SFuel\n\
         x = 50 (0x00000032)\n\
         fuel = 4\nbudget = 1000\nsteps = 1000000\nengine = mir\nopt = off\n\
         x: 50 -> 100 (0x00000064)\nx: 100 -> 50 (0x00000032)\nx: 50 -> 0 (0x00000000)\n\
         budget = 0\nerror: stop SFuel: the store is unchanged\nx = 0 (0x00000000)\n"
    );
    let emu = repl(
        &["--engine", "emu", "--steps", "0x10000"],
        &format!(
            "{LOOP}; :run; :limits steps 4; :run; :engine mir; :limits reset; :run; :diff; \
             :undo; :limits reset; :redo; :store"
        ),
    );
    assert_eq!(
        after(&emu, "defined main\n"),
        "x: 0 -> 50 (0x00000032)\nsteps = 4\n\
         error: limit 4 steps: the store is unchanged\nengine: mir\n\
         fuel = 4\nbudget = 0\nsteps = 65536\nengine = emu\nopt = off\n\
         x: 50 -> 100 (0x00000064)\nx: 50 -> 100 (0x00000064)\nundone\n\
         fuel = 4\nbudget = 0\nsteps = 65536\nengine = emu\nopt = off\n\
         redone\nx = 100 (0x00000064)\n"
    );
}

#[test]
fn repl_v7_held_quit_scans_once_and_keeps_its_meaning() {
    let start = Instant::now();
    let flat = repl(&[], &":q\n".repeat(25_000));
    let mixed = repl(
        &[],
        &format!("x: u32\n{}:store\n", ":quit\n:q\n".repeat(12_500)),
    );
    let closed = repl(&[], &format!("{}:store\n", "(1)\n:q\n".repeat(15_000)));
    let took = start.elapsed();
    assert_eq!(flat, "bye\n");
    assert_eq!(mixed, "defined x\nbye\n");
    assert_eq!(closed, "1\nbye\n");
    assert!(took < Duration::from_secs(20), "{took:?}");
    for (text, want) in [
        ("x: u32 // (\n:q\n:store", "defined x\nbye\n"),
        ("x: u32\n// [ {\n  :quit\n:store", "defined x\nbye\n"),
        (
            "x: u32\nfn main() {\n  x += 1\n}\n:q\n:store",
            "defined x\ndefined main\nbye\n",
        ),
        (
            "x: u32\nfn g(\n) {\n}\n:quit\n:store",
            "defined x\ndefined g\nbye\n",
        ),
        (
            "x: u32\n:run x += (1 +\n 2)\n:q\n:store",
            "defined x\nx: 0 -> 3 (0x00000003)\nbye\n",
        ),
    ] {
        assert_eq!(repl(&[], text), want, "{text:?}");
    }
    for text in [
        "x: u32\nfn f(x: u32\n:quit\n:store",
        "x: u32\na: [u32; 2\n:q\n:store",
        "x: u32\nfn g() {\n  x += (1\n  :q  \n:store",
        "x: u32\nfn g() { // )\n:q\n:store",
        "x: u32\nfn g(a: (u32, u32)\n:quit\n:store",
    ] {
        let out = repl(&[], text);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{text:?}: {out}");
        assert_eq!(lines[0], "defined x", "{text:?}: {out}");
        assert!(lines[1].starts_with("error: "), "{text:?}: {out}");
        assert_eq!(lines[2], "bye", "{text:?}: {out}");
    }
}

#[test]
fn repl_v7_help_lists_the_new_commands() {
    let help = repl(&[], ":help");
    for line in [
        "  :p/FMT TARGET        print one integer target at its declared width as hex (/x),\n",
        "  | :print/FMT TARGET  unsigned (/u), signed (/d) or binary (/b)",
        "  | :state/FMT TARGET  path, p__x or m[addr]; the store is not changed\n",
        "  :diff [FROM [TO]]    print the store words that differ from FROM to TO, each prev",
        "  :limits [fuel|budget|steps N]\n",
        "budget can be 0) for :run, :back, :roundtrip, :trace and\n",
        "  :limits reset        restore fuel, budget, steps, engine and opt to the values\n",
        "  :state [PATH]        print the store decoded by the declared types, or one typed\n",
        "  :redo                redo the last :undo",
        "  :quit | :q           leave\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
