#![doc = "`recant debug` navigation and audit tests: `io`/`in`/`out`, `call`/`return`, `branch`, `memory`/`swap`/`update`/`burn`/`park`, `horizon`, `flags`, `clear`, bulk `disable`/`enable`, precedence, empty-input repeat, and read-only invariants."]

use crate::debug_core::{NESTED, THERMO, debug_human, debug_json, debug_piped};

const IO_PROG: &str = "edition \"2027\"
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
const IO_V17: &str = "edition \"2027\"
x: u32
y: u32
fn helper() {
  x += 2;
  burn x;
  in_exch x;
  out_commit x;
}
fn quiet() {
  x <=> y;
}
fn main() {
  in_exch y;
  out_commit y;
  call helper();
  call quiet();
}
";
const UN_IN: &str = "x y\nprocedure main\n x += 1;\n in_exch y\n";
const UN_OUT: &str = "x\nprocedure main\n x += 1;\n out_commit x\n";
const UNBURN: &str = "x\nprocedure main\n x += 1;\n burn x\n";
const FLOW: &str = "x n\nprocedure pick\n if x == 0 then x += 5 else x += 1 fi x == 5\nprocedure main\n call pick;\n from n == 0 do x += 1 loop n += 1 until n == 2;\n uncall pick\n";
const WORK_V14: &str = "x y a\nprocedure touch\n x <=> m[a];\n x <=> y\nprocedure main\n x += 1;\n call touch;\n x ^= m[1];\n y <=> x;\n uncall touch;\n y += 2\n";
const WORK_V15: &str = "x y\nprocedure bump\n x += 5;\n y ^= 3\nprocedure quiet\n x <=> y\nprocedure main\n call bump;\n x -= 1;\n call quiet;\n uncall bump\n";
const WORK_V16: &str = "edition \"2027\"
x: u32
y: u32
fn helper() {
  x += 2;
  burn x;
}
fn quiet() {
  x <=> y;
}
fn main() {
  in_exch y;
  call helper();
  out_commit y;
  call quiet();
}
";
const WORK_V18: &str = "edition \"2027\"
x: u32
y: u32
fn leaf() {
  x += 3;
}
fn helper() {
  call leaf();
  y += 2;
}
fn quiet() {
  x <=> y;
}
fn main() {
  call helper();
  uncall helper();
  x += 1;
}
";
const PLAIN: &str = "x\nprocedure main\n x += 1\n";

#[test]
fn debug_io_in_out_navigation_audits_and_flags() {
    let r = debug_json(
        IO_PROG,
        &["--input", "7,9"],
        "io; io; io; rio; rio; rio; ios; step 5; flags; flags x; flags p; flags m[0]",
    );
    assert!(r[1..12].iter().all(|j| j.at("ok").as_bool()));
    let steps: Vec<i128> = r[1..7].iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(steps, [1, 4, 8, 7, 3, 0]);
    let hits: Vec<&str> = r[1..7].iter().map(|j| j.at("hit").as_str()).collect();
    assert_eq!(hits, ["in", "out", "in", "in", "out", "in"]);
    assert_eq!(r[7].at("audit").at("count").as_i128(), 3);
    assert_eq!(r[10].at("audit").at("vars")[0].at("flag").as_str(), "peak");
    assert_eq!(r[11].at("audit").at("vars").as_arr().len(), 2);
    assert!(!r[12].at("ok").as_bool());

    let io2 = debug_json(
        IO_V17,
        &["--store", "5,0", "--input", "9,14"],
        "in; in; rin; out; out; rout; ins; ins helper; ins quiet; outs; outs main; outs quiet",
    );
    assert!(io2[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(io2[1].at("step").as_i128(), 1);
    assert_eq!(io2[2].at("step").as_i128(), 6);
    assert_eq!(io2[3].at("step").as_i128(), 5);
    assert_eq!(io2[4].at("step").as_i128(), 7);
    assert_eq!(io2[6].at("step").as_i128(), 6);
    assert_eq!(io2[7].at("audit").at("count").as_i128(), 2);
    assert_eq!(io2[8].at("audit").at("target").as_str(), "helper");
    assert_eq!(io2[9].at("output").as_str(), "no ins in quiet\n");
    assert_eq!(io2[10].at("audit").at("count").as_i128(), 2);
    assert_eq!(io2[11].at("audit").at("target").as_str(), "main");
    assert_eq!(io2[12].at("output").as_str(), "no outs in quiet\n");

    let un_in = debug_json(UN_IN, &["--backward", "--store", "1,2"], "in; ins; outs");
    assert_eq!(un_in[1].at("stop").as_str(), "SHorizon");
    assert_eq!(un_in[1].at("last").at("op").as_str(), "flag UnInExch");
    assert_eq!(un_in[2].at("audit").at("count").as_i128(), 1);
    assert_eq!(un_in[3].at("audit").at("count").as_i128(), 0);

    let un_out = debug_json(UN_OUT, &["--backward", "--store", "3"], "out; outs; ins");
    assert_eq!(un_out[1].at("stop").as_str(), "SHorizon");
    assert_eq!(un_out[1].at("last").at("op").as_str(), "flag UnOutCommit");
    assert_eq!(un_out[2].at("audit").at("count").as_i128(), 1);
    assert_eq!(un_out[3].at("audit").at("count").as_i128(), 0);

    let empty = debug_json("procedure main\n skip\n", &[], "flags");
    assert_eq!(empty[1].at("output").as_str(), "no variables\n");
}

#[test]
fn debug_call_return_navigation_and_audits() {
    let r = debug_json(
        NESTED,
        &[],
        "call; call; call; call; rcall; rcall; calls; calls leaf; calls main",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    let steps: Vec<i128> = r[1..7].iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(steps, [1, 2, 6, 7, 6, 5]);
    assert_eq!(r[7].at("audit").at("count").as_i128(), 4);
    assert_eq!(r[8].at("audit").at("count").as_i128(), 2);
    assert_eq!(r[9].at("output").as_str(), "no calls to main\n");

    let bwd = debug_json(NESTED, &["--backward"], "calls; calls leaf");
    assert_eq!(bwd[1].at("audit").at("count").as_i128(), 4);
    assert_eq!(bwd[2].at("audit").at("count").as_i128(), 2);

    let fuel = debug_json(NESTED, &["--fuel", "2"], "calls");
    assert!(fuel[1].at("audit").at("events")[1].at("callee").is_null());

    let ret = debug_json(
        WORK_V18,
        &["--store", "5,0"],
        "return; return; return; return; return; rreturn; rreturn; returns; returns helper; \
         returns quiet",
    );
    assert!(ret[1..].iter().all(|j| j.at("ok").as_bool()));
    let rsteps: Vec<i128> = ret[1..8].iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(rsteps, [4, 6, 11, 12, 14, 13, 11]);
    assert_eq!(ret[8].at("audit").at("count").as_i128(), 5);
    assert_eq!(ret[9].at("audit").at("count").as_i128(), 2);
    assert_eq!(ret[10].at("output").as_str(), "no returns in quiet\n");

    let opt = debug_json(WORK_V18, &["--opt", "--store", "5,0"], "returns main");
    assert_eq!(opt[1].at("audit").at("count").as_i128(), 1);
    assert!(opt[1].at("audit").at("events")[0].at("location").is_null());

    let early = debug_json(UNBURN, &["--backward", "--store", "5"], "returns; return");
    assert_eq!(early[1].at("output").as_str(), "no returns\n");
    assert_eq!(early[2].at("stop").as_str(), "SHorizon");
}

#[test]
fn debug_branch_navigation_and_branches_audit() {
    let r = debug_json(
        FLOW,
        &["--budget", "8"],
        "branch; branch; branch; rbranch; rbranch; branches; branches pick; branches main",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    let steps: Vec<i128> = r[1..6].iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(steps, [2, 4, 6, 5, 3]);
    assert_eq!(r[6].at("audit").at("count").as_i128(), 10);
    assert_eq!(r[7].at("audit").at("count").as_i128(), 4);
    assert_eq!(r[8].at("audit").at("count").as_i128(), 6);

    let bwd = debug_json(
        FLOW,
        &["--budget", "8", "--backward", "--store", "8,2"],
        "branches; branches pick",
    );
    assert_eq!(bwd[1].at("audit").at("count").as_i128(), 10);
    assert_eq!(bwd[2].at("audit").at("count").as_i128(), 4);

    let opt = debug_json(FLOW, &["--budget", "8", "--opt"], "branches; branches main");
    assert!(opt[1].at("audit").at("count").as_i128() > 0);
    assert!(opt[1].at("audit").at("events")[0].at("location").is_null());

    let none = debug_json(PLAIN, &[], "branches; branch; rbranch");
    assert_eq!(none[1].at("output").as_str(), "no branches\n");
    assert_eq!(none[2].at("phase").as_str(), "completed");
    assert_eq!(none[3].at("step").as_i128(), 0);
}

#[test]
fn debug_memory_swap_update_burn_park_navigation_and_audits() {
    let ms = debug_json(
        WORK_V14,
        &["--store", "10,20,0 m 30,40"],
        "memory; memory; memory; rmemory; restart; swap; swap; rswap; mems; swaps",
    );
    assert!(ms[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(ms[1].at("step").as_i128(), 3);
    assert_eq!(ms[2].at("step").as_i128(), 6);
    assert_eq!(ms[3].at("step").as_i128(), 10);
    assert_eq!(ms[4].at("step").as_i128(), 9);
    assert_eq!(ms[6].at("step").as_i128(), 4);
    assert_eq!(ms[7].at("step").as_i128(), 7);
    assert_eq!(ms[8].at("step").as_i128(), 6);
    assert_eq!(ms[9].at("audit").at("count").as_i128(), 3);
    assert_eq!(ms[10].at("audit").at("count").as_i128(), 3);

    let upd = debug_json(
        WORK_V15,
        &["--store", "10,20"],
        "update; update; update; rupdate; updates; updates bump; updates main; updates quiet",
    );
    assert!(upd[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(upd[1].at("step").as_i128(), 2);
    assert_eq!(upd[2].at("step").as_i128(), 3);
    assert_eq!(upd[3].at("step").as_i128(), 5);
    assert_eq!(upd[4].at("step").as_i128(), 4);
    assert_eq!(upd[5].at("audit").at("count").as_i128(), 5);
    assert_eq!(upd[6].at("audit").at("count").as_i128(), 4);
    assert_eq!(upd[7].at("audit").at("count").as_i128(), 1);
    assert_eq!(upd[8].at("output").as_str(), "no updates in quiet\n");

    let bp = debug_json(
        THERMO,
        &[],
        "burns; burn; burn; rburn; restart; parks; park; park; park; rpark",
    );
    assert!(bp[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(bp[1].at("audit").at("count").as_i128(), 2);
    assert_eq!(bp[2].at("step").as_i128(), 3);
    assert_eq!(bp[3].at("step").as_i128(), 9);
    assert_eq!(bp[4].at("step").as_i128(), 8);
    assert_eq!(bp[6].at("audit").at("count").as_i128(), 4);
    assert_eq!(bp[7].at("hit").as_str(), "park");
    assert_eq!(bp[9].at("hit").as_str(), "wake");
    assert_eq!(bp[10].at("hit").as_str(), "wake");
}

#[test]
fn debug_horizon_navigation_and_horizons_audit() {
    let r = debug_json(
        WORK_V16,
        &["--store", "5,0", "--input", "9"],
        "horizon; horizon; horizon; rhorizon; rhorizon; horizons; horizons helper; \
         horizons main; horizons quiet",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    let steps: Vec<i128> = r[1..6].iter().map(|j| j.at("step").as_i128()).collect();
    assert_eq!(steps, [1, 4, 6, 5, 3]);
    assert_eq!(r[6].at("audit").at("count").as_i128(), 3);
    assert_eq!(r[7].at("audit").at("count").as_i128(), 1);
    assert_eq!(r[8].at("audit").at("count").as_i128(), 2);
    assert_eq!(r[9].at("output").as_str(), "no horizons in quiet\n");

    for (src, flags, op) in [
        (UNBURN, &["--backward", "--store", "5"][..], "flag Unburn"),
        (UN_IN, &["--backward", "--store", "1,2"], "flag UnInExch"),
        (UN_OUT, &["--backward", "--store", "3"], "flag UnOutCommit"),
    ] {
        let b = debug_json(src, flags, "horizon; horizons; horizons main");
        assert_eq!(b[1].at("hit").as_str(), "horizon");
        assert_eq!(b[1].at("last").at("op").as_str(), op);
        assert_eq!(b[1].at("stop").as_str(), "SHorizon");
        assert_eq!(b[2].at("audit").at("count").as_i128(), 1);
        assert_eq!(b[3].at("audit").at("count").as_i128(), 1);
    }

    let none = debug_json(PLAIN, &[], "horizons; horizon; rhorizon");
    assert_eq!(none[1].at("output").as_str(), "no horizons\n");
    assert_eq!(none[2].at("phase").as_str(), "completed");
}

#[test]
fn debug_clear_bulk_toggle_precedence_and_empty_repeat() {
    let r = debug_json(
        FLOW,
        &["--budget", "8"],
        "break pick; break 6; watch n; display x; mark a; DISABLE ALL; c; rc; \
         ENABLE ALL; c; clear all; break main; display x; breaks; displays; c",
    );
    assert!(r[1..].iter().all(|j| j.at("ok").as_bool()));
    assert_eq!(
        r[6].at("output").as_str(),
        "disabled 2 breakpoints, 1 watchpoint, 1 display\n"
    );
    assert_eq!(r[7].at("phase").as_str(), "completed");
    assert!(r[7].at("hit").is_null() && !r[7].at("output").as_str().contains("displays:"));
    assert_eq!(r[10].at("hit").as_str(), "breakpoint 1");
    assert_eq!(
        r[11].at("output").as_str(),
        "cleared 2 breakpoints, 1 watchpoint, 1 display, 1 mark\n"
    );
    let bp = r[14].at("output").as_str();
    assert_eq!(bp, "breakpoints:\n  3: procedure main\n");
    assert!(r[15].at("output").as_str().contains("  2: x\n"));
    assert_eq!(r[16].at("phase").as_str(), "completed");

    let prec = debug_json(
        IO_V17,
        &["--store", "5,0", "--input", "9,14"],
        "break 7; watch x; in; in; in; in; rin",
    );
    assert_eq!(prec[6].at("hit").as_str(), "breakpoint 1, watch x, in");
    assert_eq!(prec[7].at("hit").as_str(), "breakpoint 1, watch x, in");

    let rep = debug_piped(
        FLOW,
        &["--budget", "8"],
        "branch\n\nbranches\n\ncall\n\nquit\n",
    );
    assert_eq!(rep.matches("hit branch\n").count(), 3, "{rep}");
    assert_eq!(rep.matches("branches (10):\n").count(), 1, "{rep}");
    assert_eq!(rep.matches("hit uncall\n").count(), 1, "{rep}");
}

#[test]
fn debug_nav_audit_errors_and_read_only_invariants() {
    let r = debug_json(
        WORK_V16,
        &["--store", "5,0", "--input", "9"],
        "display x; step; goto 3; ios; ins; outs; calls; branches; mems; swaps; updates; \
         horizons; returns; flags; io 1; in 1; out 1; branch 1; call 1; memory 1; swap 1; \
         update 1; horizon 1; return 1; ins main helper; outs ghost; calls GHOST; \
         branches a b; updates ghost; horizons ghost; returns GHOST; clear; clear nope; \
         disable all extra; goto prev",
    );
    assert_eq!(r[3].at("step").as_i128(), 3);
    for j in &r[4..15] {
        assert!(j.at("ok").as_bool(), "{j:?}");
        assert_eq!(j.at("step").as_i128(), 3);
        assert!(!j.at("output").as_str().contains("displays:"));
    }
    for j in &r[15..35] {
        assert!(!j.at("ok").as_bool(), "{j:?}");
        assert_eq!(j.at("step").as_i128(), 3);
        assert!(j.get("audit").is_none());
    }
    assert_eq!(r[35].at("step").as_i128(), 1);

    let human = debug_human(
        NESTED,
        &[],
        "break 3; mark a; clear; clear nope; disable all extra; breaks; marks",
    );
    assert!(human.contains("breakpoints:\n  1: line 3\n"));
    assert!(human.contains("marks:\n  a: step 0\n"));
}
