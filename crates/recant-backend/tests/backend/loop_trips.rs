//! Trip weights of counted loops (#2048): a loop `from v == a` to `until
//! v == b` weighs `|a - b| + 1` in both directions; a loop with a
//! variable bound, or whose entry and exit test different variables (a
//! flag loop), or whose counter steps by other than 1, weighs 16 as
//! before, run forward or by `uncall` or `recant`. Each program's PISA-T
//! steps are pinned at their values before #2048 (`recant profile`),
//! forward and backward.

use recant_backend::compile;
use recant_backend::exec::Outcome;
use recant_backend::regs::weights;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::Module;
use recant_mir::{lower::lower, wf};
use std::path::Path;

fn module(src: &str) -> Module {
    let prog = recant_syntax::parse_file_checked(Path::new("loop_trips.rc"), src).expect("parses");
    lower(&prog).expect("lowers")
}

/// `name` of the 16 statements `{name}{k} += {by}`, `k` in `0..16`.
fn sixteen(name: &str, by: &str, sep: &str) -> String {
    let lines: Vec<String> = (0..16).map(|k| format!("{name}{k} += {by}")).collect();
    lines.join(sep)
}

/// A loop from `i == 1` until `i == {bound}` in `loopy`, run by `{how}
/// loopy`, then 16 cold variables touched three times each.
fn loopy(bound: &str, how: &str) -> String {
    let vars: Vec<String> = ["a", "b"]
        .iter()
        .flat_map(|x| (0..16).map(move |k| format!("{x}{k}")))
        .collect();
    format!(
        "n i {}\nprocedure loopy\n  from i == 1 do\n    i += 1;\n    {}\n  loop\n    skip\n  until i == {bound}\nprocedure main\n  {how} loopy;\n  {}\n",
        vars.join(" "),
        sixteen("a", "i", ";\n    "),
        ["1", "2", "3"]
            .map(|by| sixteen("b", by, ";\n  "))
            .join(";\n  ")
    )
}

/// A loop until a flag `done`, set at trip 1000, then a counted loop of
/// 10 trips.
fn flag() -> String {
    let vars: Vec<String> = ["a", "b"]
        .iter()
        .flat_map(|x| (0..16).map(move |k| format!("{x}{k}")))
        .collect();
    format!(
        "c done k {}\nprocedure main\n  from c == 0 do\n    c += 1;\n    if c == 1000 then done += 1 else skip fi c == 1000;\n    {}\n  loop\n    skip\n  until done == 1;\n  from k == 0 do\n    k += 1;\n    {}\n  loop\n    skip\n  until k == 10\n",
        vars.join(" "),
        sixteen("a", "c", ";\n    "),
        sixteen("b", "k", ";\n    ")
    )
}

/// The `for i in 1..bound` loop of `hot`, called with `how` (`cant` or
/// `recant`), then 24 cold globals touched three times each.
fn hot(how: &str) -> String {
    let globals: String = (0..40).map(|k| format!("g{k}: u32\n")).collect();
    let params: Vec<String> = (0..16).map(|k| format!("pg{k}: &mut u32")).collect();
    let args: Vec<String> = (0..16).map(|k| format!("&mut g{k}")).collect();
    let cold: String = (1..=3)
        .flat_map(|by| (16..40).map(move |k| format!("  g{k} += {by}\n")))
        .collect();
    format!(
        "edition \"2027\"\nn: u32\n{globals}fn hot(bound: &u32, {}) {{\n  for i in 1..bound {{\n    {}\n  }}\n}}\nfn main() {{\n  {how} hot(&n, {})\n{cold}}}\n",
        params.join(", "),
        sixteen("pg", "(i as u32)", "\n    "),
        args.join(", ")
    )
}

/// A loop `from i == 0` by 100 until `i == 10000` (101 trips), then a loop
/// from `k == 0` by 1 until `k == n` or, `flag`, until `f` is set at
/// trip 2000; in `main` or, `uncall`, in procedures run by `call` and
/// `uncall`; then 16 cold variables touched twice each.
fn stride(kind: &str) -> String {
    let vars: Vec<String> = ["a", "b"]
        .iter()
        .flat_map(|x| (0..16).map(move |k| format!("{x}{k}")))
        .collect();
    let by100 = format!(
        "  from i == 0 do\n    i += 100;\n    {}\n  loop\n    skip\n  until i == 10000",
        sixteen("a", "i", ";\n    ")
    );
    let (set, until) = match kind {
        "flag" => (
            "if k == 2000 then f += 1 else skip fi k == 2000;\n    ",
            "f == 1",
        ),
        _ => ("", "k == n"),
    };
    let by1 = format!(
        "  from k == 0 do\n    k += 1;\n    {set}{}\n  loop\n    skip\n  until {until}",
        sixteen("b", "k", ";\n    ")
    );
    let cold = ["1", "2"].map(|by| sixteen("b", by, ";\n  ")).join(";\n  ");
    let code = match kind {
        "uncall" => format!(
            "procedure s\n{by100}\nprocedure h\n{by1}\nprocedure main\n  call s;\n  call h;\n  uncall s;\n  uncall h;\n  {cold}\n"
        ),
        _ => format!("procedure main\n{by100};\n{by1};\n  {cold}\n"),
    };
    format!("n i j k f {}\n{code}", vars.join(" "))
}

/// The steps of `src` from the store with `set` (by name), forward and
/// backward from its end.
fn steps(src: &str, set: &[(&str, u32)]) -> (u64, u64) {
    let m = module(src);
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    let mut start = vec![0u32; m.vars.len()];
    for (name, v) in set {
        start[m.vars.iter().position(|x| x == name).expect("a variable")] = *v;
    }
    let run = |from: &[u32], dir| {
        let mut n = 0u64;
        match c.run_seen(c.load(from, dir), 10_000_000, |_| n += 1) {
            Outcome::Done(s) => (s, n),
            o => panic!("{dir:?}: {o:?}"),
        }
    };
    let (end, fwd) = run(&start, EmuDir::Forward);
    let (back, bwd) = run(&end, EmuDir::Backward);
    assert_eq!(back, start, "back to the start");
    (fwd, bwd)
}

#[test]
fn a_loop_and_its_inverse_weigh_the_same() {
    let w = |src: &str, var: &str| {
        let m = module(src);
        weights(&m)[m.vars.iter().position(|x| x == var).expect("a variable")]
    };
    for (bound, trips) in [("40", 40), ("n", 16)] {
        let (fwd, back) = (
            w(&loopy(bound, "call"), "a0"),
            w(&loopy(bound, "uncall"), "a0"),
        );
        assert_eq!((fwd, back), (trips, trips), "until i == {bound}");
    }
    assert_eq!(w(&flag(), "a0"), 16, "a flag loop");
    assert_eq!(w(&flag(), "b0"), 11, "from k == 0 until k == 10");
    assert_eq!(w(&hot("cant"), "g0"), w(&hot("recant"), "g0"));
    assert_eq!(w(&stride("main"), "a0"), 16, "a loop by 100");
}

#[test]
fn backward_calls_flag_and_strided_loops_keep_their_steps() {
    let n = [("n", 1000)];
    assert_eq!(steps(&hot("recant"), &n), (38_248, 38_248));
    assert_eq!(steps(&hot("cant"), &n), (29_255, 29_255));
    assert_eq!(steps(&flag(), &[]), (37_676, 37_676));
    assert_eq!(
        steps(&loopy("n", "uncall"), &[("n", 1000), ("i", 1000)]),
        (38_110, 38_110)
    );
    let n = [("n", 2000)];
    assert_eq!(steps(&stride("main"), &n), (56_829, 56_829));
    assert_eq!(steps(&stride("uncall"), &n), (132_563, 132_563));
    assert_eq!(steps(&stride("flag"), &n), (80_828, 80_828));
}
