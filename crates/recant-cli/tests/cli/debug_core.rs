#![doc = "Core `recant debug` CLI tests: rewind exactness across words/memory/both park flags, nested call/uncall stepping, breakpoints/watches, compound conditions/`until`/`runtil`/`eval`, `disable`/`enable`/displays, marks/`prev`/`init`/`now`/`diff`/`history`, formatted `print`/`state`/`mem`, error recovery, and JSON/usage/help."]

use crate::script_flag::{Json, ndjson, piped};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

pub(crate) const NESTED: &str = "x\nprocedure leaf\n x += 3\nprocedure outer\n call leaf\nprocedure main\n call outer;\n uncall outer;\n x += 9\n";
pub(crate) const THERMO: &str = "a b x z\nprocedure main\n a += 3;\n b += a;\n burn a;\n park x;\n parkz z;\n a += 5;\n wakez z;\n wake x;\n burn a;\n b += 1\n";
const MEM: &str =
    "x a z\nprocedure main\n x -= 5; x <=> m[a]; park x; parkz z; wakez z; wake x; a += 1\n";
const STORE: [&str; 2] = ["--store", "3,0,0 m 9,8,4294967295"];
const TYPED: &str = "edition \"2027\"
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
const COND_SRC: &str = "edition \"2027\"\nenum Mode { A, B, C }\nstruct Cfg { ok: bool, mode: Mode }\n\
mode: Mode\ncfg: Cfg\nflags: [bool; 2]\nx: u32\ny: u32\nflag: bool\ns: i32\nb: u8\nw64: u64\narr: [u32; 2]\n\
fn main() {\n  x += 1;\n  x += 1;\n  retag mode: Mode::A -> Mode::B;\n  flag ^= 1;\n  x += 1;\n  \
cfg.ok ^= 1;\n  s -= 5;\n  b += 255;\n  arr[0] += 5;\n  x += 1;\n  w64 += 4294967296;\n  \
flags[0] ^= 1;\n  flag ^= 1;\n  y += 1;\n  x += 1;\n}\n";
const WIDTHS: &str = "edition \"2027\"\nstruct Pt { x: u32, y: i16 }\np: Pt\na8: u8\nb8: i8\na16: u16\n\
b16: i16\na32: u32\nb32: i32\na64: u64\nb64: i64\nflag: bool\narr: [u32; 2]\nx: u32\nz: u32\n\
fn leaf() {\n  x += 1;\n}\nfn main() {\n  a8 += 200;\n  b8 -= 3;\n  a16 += 65535;\n  b16 -= 2;\n  \
a32 += 4000000000;\n  b32 -= 7;\n  a64 += 4294967298;\n  b64 -= 2;\n  p.x += 255;\n  p.y -= 1;\n  \
arr[1] += 9;\n  flag ^= 1;\n  call leaf();\n  park x;\n  parkz z;\n  wakez z;\n  wake x;\n}\n";

pub(crate) fn debug_json(source: &str, flags: &[&str], commands: &str) -> Vec<Json> {
    let file = Temp::with("debug.rc", source);
    let mut args = vec![
        "debug",
        file.path().to_str().unwrap(),
        "--json",
        "--commands",
        commands,
    ];
    args.extend_from_slice(flags);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    ndjson(&r.out)
}

pub(crate) fn debug_human(source: &str, flags: &[&str], commands: &str) -> String {
    let file = Temp::with("debug.rc", source);
    let path = file.path().to_str().unwrap();
    let mut args = vec!["debug", path, "--commands", commands];
    args.extend_from_slice(flags);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    r.out
}

pub(crate) fn debug_piped(source: &str, flags: &[&str], stdin: &str) -> String {
    let file = Temp::with("debug.rc", source);
    let mut args = vec!["debug", file.path().to_str().unwrap()];
    args.extend_from_slice(flags);
    let (code, out, err) = piped(&args, stdin.as_bytes());
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}{err}");
    out
}

#[test]
fn debug_rewinds_words_memory_and_both_park_flags() {
    let r = debug_json(
        "x a z\nprocedure main\n x += 2; x <=> m[a]; park x; parkz z; wakez z; wake x\n",
        &["--store", "3,0,0 m 9,8"],
        "step 4; print; mem; back 4; step 6; goto 0; continue; restart; status; stats",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(r[0].at("vars").at("x").as_i128(), 3);
    assert_eq!(r[0].at("memory").ints(), [9, 8]);
    assert_eq!(r[0].at("parks").ints(), [0, 0, 0]);
    assert_eq!(r[1].at("vars").at("x").as_i128(), 9);
    assert_eq!(r[1].at("memory").ints(), [5, 8]);
    assert_eq!(r[1].at("parks").ints(), [1, 0, 2]);
    assert!(r[2].at("output").as_str().contains("0x00000009"));
    assert!(r[2].at("output").as_str().contains("park=NullZero"));
    assert!(r[3].at("output").as_str().contains("m[0] = 5 (0x00000005)"));
    for i in [4, 6, 8, 9] {
        assert_eq!(r[i].at("step").as_i128(), 0, "row {i}");
        assert_eq!(r[i].at("vars"), r[0].at("vars"), "vars {i}");
        assert_eq!(r[i].at("memory"), r[0].at("memory"), "mem {i}");
        assert_eq!(r[i].at("parks"), r[0].at("parks"), "parks {i}");
    }
    assert_eq!(r[7].at("phase").as_str(), "completed");
    assert_eq!(r[7].at("step"), r[7].at("total_steps"));
    let st = r[10].at("audit");
    assert_eq!(st.at("command").as_str(), "stats");
    assert!(!st.at("truncated").as_bool());
    assert!(r[10].at("output").as_str().contains("parks      4\n"));
    for (k, v) in [
        ("cursor", 0),
        ("events", 7),
        ("executed", 7),
        ("burns", 0),
        ("parks", 4),
        ("io", 0),
        ("max_depth", 0),
        ("breaks", 0),
        ("watches", 0),
    ] {
        assert_eq!(st.at(k).as_i128(), v, "{k}");
    }

    let stop = debug_json(
        "x\nprocedure inner\n x += 7;\n if x then skip else skip fi 0\nprocedure outer\n call inner\nprocedure main\n call outer\n",
        &[],
        "continue; bt; back; rcontinue",
    );
    assert_eq!(stop[1].at("phase").as_str(), "stopped");
    assert_eq!(stop[1].at("stop").as_str(), "SAssert");
    assert_eq!(stop[1].at("line").as_i128(), 4);
    assert!(stop[3].at("stop").is_null() && stop[4].at("vars").at("x").as_i128() == 0);

    let trunc = debug_json(
        "x\nprocedure main\n x += 1;\n x += 2\n",
        &["--max-events", "1"],
        "continue; back; next; stats",
    );
    assert!(trunc[0].at("truncated").as_bool());
    assert_eq!(trunc[1].at("phase").as_str(), "truncated");
    assert_eq!(trunc[2].at("phase").as_str(), "entry");
    let ts = trunc[4].at("audit");
    assert!(ts.at("truncated").as_bool());
    assert_eq!(ts.at("cursor").as_i128(), 1);
    assert_eq!(ts.at("events").as_i128(), 1);
    assert_eq!(ts.at("executed").as_i128(), 3);

    let opt = debug_json(
        "x\nprocedure main\n x += 1;\n x += 2\n",
        &["--opt"],
        "list; break 3; continue; back; goto 0",
    );
    assert!(!opt[1].at("ok").as_bool() && !opt[2].at("ok").as_bool());
    assert_eq!(opt[3].at("vars").at("x").as_i128(), 3);
    assert_eq!(opt[5].at("vars").at("x").as_i128(), 0);

    let io = debug_json(
        "x\nprocedure main\n in_exch x; out_commit x\n",
        &["--input", "12"],
        "continue; restart; continue; stats",
    );
    assert_eq!(io[1].at("vars").at("x").as_i128(), 12);
    assert_eq!(io[2].at("vars").at("x").as_i128(), 0);
    assert_eq!(io[3].at("vars").at("x").as_i128(), 12);
    assert_eq!(io[4].at("audit").at("io").as_i128(), 2);
}

#[test]
fn debug_nested_calls_and_uncalls_stepping() {
    let r = debug_json(
        NESTED,
        &[],
        "next; bt; rnext; step 2; bt; finish; rfinish; bt; continue; back; rn; procs",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(r[1].at("step").as_i128(), 5);
    assert_eq!(r[1].at("vars").at("x").as_i128(), 3);
    assert_eq!(r[3].at("step").as_i128(), 0);
    let procs: Vec<&str> = r[5]
        .at("backtrace")
        .as_arr()
        .iter()
        .map(|f| f.at("proc").as_str())
        .collect();
    assert_eq!(procs, ["main", "outer", "leaf"]);
    assert_eq!(r[6].at("step").as_i128(), 4);
    assert_eq!(r[7].at("step").as_i128(), 0);
    assert_eq!(r[9].at("phase").as_str(), "completed");
    assert_eq!(
        r[12].at("audit").at("procedures").strs(),
        ["main", "leaf", "outer"]
    );

    let un = debug_json(NESTED, &[], "goto 7; bt; rfinish; finish; goto 10; rnext");
    let dirs: Vec<&str> = un[2]
        .at("backtrace")
        .as_arr()
        .iter()
        .map(|f| f.at("dir").as_str())
        .collect();
    assert_eq!(dirs, ["forward", "backward", "backward"]);
    assert_eq!(un[3].at("step").as_i128(), 6);
    assert_eq!(un[4].at("step").as_i128(), 10);
    assert_eq!(un[6].at("step").as_i128(), 5);
}

#[test]
fn debug_breakpoints_watches_and_rcontinue() {
    let r = debug_json(
        NESTED,
        &[],
        "break leaf; continue; continue; rcontinue; rcontinue; delete 1; break 9; continue; \
         rcontinue; delete 2; watch x; continue; rcontinue; unwatch x; watches",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    let steps: Vec<i128> = [2, 3, 4, 5]
        .iter()
        .map(|&i| r[i].at("step").as_i128())
        .collect();
    assert_eq!(steps, [2, 7, 6, 3]);
    assert_eq!(r[8].at("hit").as_str(), "breakpoint 2");
    assert_eq!(r[9].at("hit").as_str(), "breakpoint 2");
    assert_eq!(r[12].at("hit").as_str(), "watch x");
    assert_eq!(r[13].at("hit").as_str(), "watch x");
    assert_eq!(r[15].at("output").as_str(), "watches:\n");

    let w = debug_json(
        TYPED,
        &["--set", "x=0"],
        "break 15 if p.x == -5; break 23 if x >= 2; watch arr[2]; watch p; watch x if x >= 2; \
         c; c; c; rc; c; c; state; state p.x; state grid[1]; state nope",
    );
    assert!(w[1..15].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(w[6].at("hit").as_str(), "breakpoint 1, watch p");
    assert_eq!(w[7].at("hit").as_str(), "watch arr[2]");
    assert_eq!(w[7].at("memory").ints()[2], 7);
    assert_eq!(w[8].at("hit").as_str(), "watch p");
    assert_eq!(w[9].at("hit").as_str(), "watch p");
    assert_eq!(w[10].at("hit").as_str(), "watch p");
    assert_eq!(w[11].at("hit").as_str(), "breakpoint 2, watch x if x >= 2");
    assert_eq!(w[11].at("vars").at("x").as_i128(), 2);
    let st = w[12].at("output").as_str();
    assert!(st.contains("x = 2\n") && st.contains("flag = true\n"));
    assert!(st.contains("p = { x: -5, y: 0, big: 9 }\n"));
    assert!(st.contains("grid = [[0, 0, 0], [0, 0, 3]]\n"));
    assert_eq!(w[13].at("output").as_str(), "p.x = -5\n");
    assert_eq!(w[14].at("output").as_str(), "grid[1] = [0, 0, 3]\n");
    assert!(!w[15].at("ok").as_bool());
    assert_eq!(w[15].at("error").as_str(), "unknown variable `nope`");
}

#[test]
fn debug_compound_conditions_until_runtil_and_eval() {
    let r = debug_json(
        COND_SRC,
        &[],
        "until x == 2 && flag; eval 3 < x; eval !x == 0; eval !(x==1&&!flag); \
         until !(x < 4) && (cfg.ok || flags[1]) && arr[0] == 5; restart; \
         until 3 <= x; restart; until Mode::B == mode; c; runtil x == 4 && flag; \
         runtil !(mode == Mode::B || x > 1)",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(r[1].at("hit").as_str(), "until x == 2 && flag");
    assert_eq!(r[2].at("output").as_str(), "3 < x = false\n");
    assert_eq!(r[3].at("output").as_str(), "!(x == 0) = true\n");
    assert_eq!(r[4].at("output").as_str(), "!(x == 1 && !flag) = true\n");
    assert_eq!(r[2].at("step"), r[1].at("step"));
    assert_eq!(r[5].at("vars").at("x").as_i128(), 4);
    assert_eq!(r[7].at("vars").at("x").as_i128(), 3);
    assert_eq!(r[9].at("vars").at("mode__tag").as_i128(), 1);
    assert_eq!(r[11].at("hit").as_str(), "runtil x == 4 && flag");
    assert_eq!(r[12].at("step").as_i128(), 1);

    let rep = debug_piped(COND_SRC, &[], "until x >= 3 && !flag\n\nquit\n");
    assert_eq!(rep.matches("hit until x >= 3 && !flag\n").count(), 2);
}

#[test]
fn debug_disable_enable_and_auto_displays() {
    let r = debug_json(
        WIDTHS,
        &[],
        "break leaf; watch x if x >= 1; display x; Display/X a8; display/b b8; \
         DISABLE B 1; DISABLE W x; DISABLE D 2; breaks; watches; displays; c; rc; \
         ENABLE B 1; ENABLE W x; ENABLE D 2; step 2; c; c; undisplay 1; display p; displays; \
         stats",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    assert!(r[9].at("output").as_str().contains("[disabled]"));
    assert!(r[10].at("output").as_str().contains("[disabled]"));
    assert!(r[11].at("output").as_str().contains("2: /x a8 [disabled]"));
    assert_eq!(r[12].at("phase").as_str(), "completed");
    assert!(r[12].at("hit").is_null() && r[13].at("step").as_i128() == 0);
    assert!(r[17].at("output").as_str().contains("2: a8 = 0x000000c8"));
    assert!(r[17].at("output").as_str().contains("3: b8 = 0b11111101"));
    assert_eq!(r[18].at("hit").as_str(), "breakpoint 1");
    assert_eq!(r[19].at("hit").as_str(), "watch x if x >= 1");
    assert_eq!(r[19].at("vars").at("x").as_i128(), 1);
    assert!(r[22].at("output").as_str().contains("4: p\n"));
    let st = r[23].at("audit");
    for (k, v) in [("max_depth", 1), ("breaks", 1), ("watches", 1)] {
        assert_eq!(st.at(k).as_i128(), v, "{k}");
    }

    let opt = debug_human(WIDTHS, &["--opt"], "display x; display/b b8; step 2");
    assert!(opt.contains("source unavailable\n") && opt.contains("displays:\n"));
}

#[test]
fn debug_marks_prev_init_now_and_diff() {
    let r = debug_json(
        MEM,
        &STORE,
        "back; goto prev; step 2; mark ex; step 2; mark pk; mark init; mark now; \
         diff @ex @pk; diff init now; diff now init; goto @ex; goto prev; goto INIT; \
         goto NOW; unmark ex; marks; history x",
    );
    assert_eq!(r[2].at("error").as_str(), "no previous step");
    assert!(r[3..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(r[9].at("audit").at("from").as_i128(), 2);
    assert_eq!(r[9].at("audit").at("to").as_i128(), 4);
    assert!(r[9].at("output").as_str().contains("park live -> peak"));
    assert!(r[9].at("output").as_str().contains("park live -> NullZero"));
    assert_eq!(r[10].at("audit").at("memory").as_arr().len(), 1);
    assert_eq!(r[11].at("audit").at("from").as_i128(), 4);
    assert_eq!(r[12].at("step").as_i128(), 2);
    assert_eq!(r[13].at("step").as_i128(), 4);
    assert_eq!(r[14].at("step").as_i128(), 0);
    assert_eq!(r[15].at("step").as_i128(), 0);
    assert_eq!(r[17].at("audit").at("marks").as_arr().len(), 3);
    assert_eq!(r[18].at("audit").at("target").as_str(), "x");
}

#[test]
fn debug_formatted_print_state_and_mem() {
    let r = debug_json(
        WIDTHS,
        &["--named"],
        "until x == 1; park; park; p/x a8; p/d a8; p/b b8; state/x a16; state/d b16; \
         p/x a64; p/d b64; state/x x; state/d z; state/b z; p/x flag; state/z x",
    );
    assert!(r[1..14].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(r[1].at("named").at("a8").as_i128(), 200);
    assert_eq!(r[1].at("named").at("b8").as_i128(), -3);
    assert_eq!(r[4].at("output").as_str(), "a8 = 0x000000c8\n");
    assert_eq!(r[5].at("output").as_str(), "a8 = -56\n");
    assert_eq!(r[6].at("output").as_str(), "b8 = 0b11111101\n");
    assert_eq!(r[7].at("output").as_str(), "a16 = 0x0000ffff\n");
    assert_eq!(r[8].at("output").as_str(), "b16 = -2\n");
    assert_eq!(r[9].at("output").as_str(), "a64 = 0x0000000100000002\n");
    assert_eq!(r[10].at("output").as_str(), "b64 = -2\n");
    assert_eq!(r[11].at("output").as_str(), "x = 0x00000001 park=peak\n");
    assert_eq!(r[12].at("output").as_str(), "z = 0 park=NullZero\n");
    assert!(r[13].at("output").as_str().ends_with(" park=NullZero\n"));
    assert!(!r[14].at("ok").as_bool() && !r[15].at("ok").as_bool());

    let m = debug_json(
        MEM,
        &STORE,
        "step 2; mem/x; mem/d; mem/u 0 1; mem/b 2 1; mem/x 9; mem/z",
    );
    assert_eq!(
        m[2].at("output").as_str(),
        "m[0] = 0xfffffffe\nm[1] = 0x00000008\nm[2] = 0xffffffff\n"
    );
    assert_eq!(
        m[3].at("output").as_str(),
        "m[0] = -2\nm[1] = 8\nm[2] = -1\n"
    );
    assert_eq!(m[4].at("output").as_str(), "m[0] = 4294967294\n");
    assert!(m[5].at("output").as_str().starts_with("m[2] = 0b11111111"));
    assert!(!m[6].at("ok").as_bool() && !m[7].at("ok").as_bool());
}

#[test]
fn debug_malformed_commands_and_conditions_preserve_state() {
    let r = debug_json(
        NESTED,
        &[],
        "s; frobnicate; step 0; back -1; goto 999; break 0; break absent; delete 9; \
         unwatch x; mem 999; print absent; status",
    );
    assert_eq!(r[1].at("step").as_i128(), 1);
    for j in &r[2..12] {
        assert!(!j.at("ok").as_bool(), "{j:?}");
        assert_eq!(j.at("step"), r[1].at("step"));
        assert_eq!(j.at("vars"), r[1].at("vars"));
    }
    assert!(r[12].at("ok").as_bool());

    let deep = format!("until {}x==1{}", "(".repeat(65), ")".repeat(65));
    let c = debug_json(
        COND_SRC,
        &[],
        &format!(
            "step; until 1 == 1; until flag == 1; until flag < true; until mode < Mode::B; \
             until b == 300; until (x == 1; until x = 1; until x == 1 & flag; until x; {deep}; \
             disable foo 1; display/x flag; until x == 2"
        ),
    );
    assert_eq!(c[1].at("step").as_i128(), 1);
    for j in &c[2..14] {
        assert!(!j.at("ok").as_bool(), "{j:?}");
        assert_eq!(j.at("step").as_i128(), 1);
    }
    assert!(c[14].at("ok").as_bool() && c[14].at("vars").at("x").as_i128() == 2);
}

#[test]
fn debug_json_schema_usage_piped_stdin_and_help() {
    let piped_json = debug_piped(
        "x\nprocedure main\n x += 1; x += 2; x += 3\n",
        &["--json"],
        "StEp\n\nprint x\n\nBACK\n\nq\n",
    );
    let rows = ndjson(&piped_json);
    assert!(rows[1..].iter().all(|j| j.at("ok").as_bool()));
    let steps: Vec<i128> = rows.iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(steps, [0, 1, 2, 2, 3, 2, 1, 1]);

    let file = Temp::with("debug-usage.rc", "x\nprocedure main\n x += 1\n");
    let path = file.path().to_str().unwrap();
    for flags in [
        &["--max-events", "0"][..],
        &["--max-events", "-1"],
        &["--bad"],
        &["extra.rc"],
        &["--json", "--json"],
        &["--named", "--named"],
        &["--fuel", "no"],
        &["--input", "bad"],
        &["--store", "bad"],
    ] {
        let mut args = vec!["debug", path];
        args.extend_from_slice(flags);
        assert_eq!(recant(&args).code, Exit::Usage, "{flags:?}");
    }
    assert_eq!(recant(&["debug"]).code, Exit::Usage);

    let help = debug_human(THERMO, &[], "stats; help");
    assert!(help.contains("burns      2\nparks      4\n"));
    for needle in [
        "step/s [N], back/b [N], next/n [N], rnext/rn [N]",
        "until LHS OP RHS, runtil LHS OP RHS",
        "eval COND:",
        "print/b TARGET",
        "display TARGET, display/x|u|d|b TARGET",
        "mark NAME, marks, unmark NAME",
        "init is step 0 and now is the cursor step",
        "state/x|u|d|b TARGET",
        "mem/x|u|d|b [ADDR [LEN]]",
        "procs/procedures:",
        "io, rio:",
        "flags [TARGET]:",
        "clear breaks|b | watches|w | displays|d | marks|m | all:",
        "calls [PROC]:",
        "branch, rbranch:",
        "disable breaks|watches|displays|all",
        "memory, rmemory:",
        "swap, rswap:",
        "update, rupdate:",
        "horizon, rhorizon:",
        "in, rin:",
        "out, rout:",
        "return, rreturn:",
    ] {
        assert!(help.contains(needle), "help missing {needle:?}");
    }
}
