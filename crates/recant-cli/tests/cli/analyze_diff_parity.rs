//! `--set PATH=VALUE` on `recant analyze`, and `--opt`, `--set` and
//! `--store` on `recant diff` (#1421), through the real binary.

use crate::support::{Ran, Temp, examples_dir, no_tools, recant, recant_in, recant_tools};
use recant_cli::exit::Exit;
use recant_smt::solver;
use std::process::Command;

const KERNEL: &str = "edition \"2027\"
struct P { x: u32, y: i32 }
enum Mode { Idle, Add(u32) }
p: P
mode: Mode
t: (u32, i16)
a: [u32; 2]
flag: bool
acc: u32
fn main() { acc += p.x; acc += a[1]; t.0 += 1; match mode { Mode::Idle => {}, Mode::Add(v) => { acc += v } } }
";

const SETS: &[&str] = &[
    "p.x=5",
    "p.y=-2",
    "mode.tag=1",
    "mode.p0=7",
    "t.1=-3",
    "a[1]=9",
    "flag=true",
];

const FLAT: &str = "5,0xfffffffe,1,7,0,0xfffffffd,1,0,0 m 0,9";

const BASE_RUNS: &str = "edition \"2027\"
// run: { p.x = 1 } -> { p.x = 1, acc = 2 }
struct P { x: u32, y: i32 }
p: P
acc: u32
fn main() { acc += p.x; acc += p.x }
";

const TARGET_RUNS: &str = "edition \"2027\"
// run: { p.x = 1 } -> { p.x = 1, acc = 2 }
scratch: u32
acc: u32
struct P { y: i32, x: u32 }
p: P
fn main() { acc += p.x * 2 }
";

fn with_sets<'a>(head: &[&'a str], sets: &[&'a str], tail: &[&'a str]) -> Vec<&'a str> {
    let mut out = head.to_vec();
    for s in sets {
        out.extend(["--set", s]);
    }
    out.extend(tail);
    out
}

fn ok(r: &Ran) -> &str {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    &r.out
}

fn refused(r: &Ran, code: Exit, why: &str) {
    assert_eq!(r.code, code, "{r:?}");
    assert!(r.err.contains(why), "{why}: {r:?}");
}

fn json(r: &Ran, assertions: &str) {
    let script = format!("import sys, json\ns=json.loads(sys.argv[1])\n{assertions}");
    let out = Command::new("python3")
        .args(["-I", "-c", &script, ok(r)])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn steps(r: &Ran) -> u64 {
    let out = ok(r);
    let at = out.find("\"rmir\":{").unwrap();
    let tail = &out[at..];
    let from = tail.find("\"steps\":").unwrap() + 8;
    let digits: String = tail[from..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap()
}

#[test]
fn analyze_set_matches_store_in_table_json_and_gate() {
    let k = Temp::with("parity-analyze.rc", KERNEL);
    let f = k.path().to_str().unwrap();
    for extra in [&[][..], &["--json"][..]] {
        let set = recant(&with_sets(&["analyze", f], SETS, extra));
        let mut flat = vec!["analyze", f, "--store", FLAT];
        flat.extend(extra);
        assert_eq!(ok(&set), ok(&recant(&flat)));
        assert!(set.out.contains("main"), "{set:?}");
    }
    let r = recant(&with_sets(&["analyze", f], SETS, &["--json"]));
    json(
        &r,
        "assert s['file'].endswith('parity-analyze.rc')\nassert s['opt'] in (None, False)",
    );
    let gate = recant(&with_sets(
        &["analyze", f],
        SETS,
        &["--deny-thermodynamic-loss"],
    ));
    let flat = recant(&["analyze", f, "--store", FLAT, "--deny-thermodynamic-loss"]);
    assert_eq!(gate.code, Exit::Diagnostics, "{gate:?}");
    assert_eq!((gate.code, &gate.out), (flat.code, &flat.out));
    let last = recant(&["analyze", f, "--set", "p.x=1", "--set", "p.x=5", "--json"]);
    let once = recant(&["analyze", f, "--set", "p.x=5", "--json"]);
    assert_eq!(ok(&last), ok(&once));
}

#[test]
fn analyze_set_refusals_and_opt_still_needs_lift() {
    let k = Temp::with("parity-analyze-bad.rc", KERNEL);
    let f = k.path().to_str().unwrap();
    for (args, why) in [
        (
            vec!["analyze", f, "--set", "p.x=1", "--store", FLAT],
            "--set cannot be combined with --store",
        ),
        (
            vec!["analyze", f, "--set", "p.x=1", "--lift", "f"],
            "--set requires a Recant source file, not --lift",
        ),
        (vec!["analyze", f, "--set", "p.q=1"], "unknown field `q`"),
        (
            vec!["analyze", f, "--set", "t.1=40000"],
            "out of range for i16",
        ),
        (vec!["analyze", f, "--set", "flag=2"], "flag=2"),
        (vec!["analyze", f, "--set", "p.x"], "expected PATH=VALUE"),
        (
            vec!["analyze", f, "--opt"],
            recant_cli::args::ANALYZE_OPT_NEEDS_LIFT,
        ),
    ] {
        refused(&recant(&args), Exit::Usage, why);
    }
}

#[test]
fn diff_set_same_layout_in_all_formats_matches_store() {
    let base = Temp::with("parity-base.rc", KERNEL);
    let target = Temp::with(
        "parity-target.rc",
        &KERNEL.replace("acc += p.x;", "acc += p.x; acc += p.x;"),
    );
    let (b, t) = (
        base.path().to_str().unwrap(),
        target.path().to_str().unwrap(),
    );
    let table = recant(&with_sets(&["diff", b, t], SETS, &[]));
    assert!(
        ok(&table).contains("Start: --set p.x=5 --set p.y=-2"),
        "{table:?}"
    );
    assert!(
        table
            .out
            .contains("base store 5,4294967294,1,7,0,4294967293,1,0,0 m 0,9")
    );
    assert!(table.out.contains("TOTAL"), "{table:?}");
    let md = recant(&with_sets(&["diff", b, t], SETS, &["--markdown"]));
    assert!(ok(&md).contains("| Procedure | Metric |"), "{md:?}");
    assert!(md.out.contains("Start: --set"), "{md:?}");
    let set = recant(&with_sets(&["diff", b, t], SETS, &["--json"]));
    assert_eq!(set, recant(&with_sets(&["diff", b, t], SETS, &["--json"])));
    json(
        &set,
        "v=s['vectors']\nassert len(v)==1 and v[0]['store']==[5,4294967294,1,7,0,4294967293,1,0,0,0,9], v\nassert 'target_store' not in v[0]\nassert s['start']=='set' and s['opt'] is False and len(s['set'])==7\nassert s['energy_runs']==1\nassert s['totals']['rmir_steps']['delta']>0",
    );
    let flat = recant(&["diff", b, t, "--store", FLAT, "--json"]);
    json(&flat, "assert s['start']=='store' and s['set']==[]");
    let cut = |r: &Ran| ok(r)[ok(r).find("\"totals\"").unwrap()..].to_string();
    assert_eq!(cut(&set), cut(&flat));
}

#[test]
fn diff_set_resolves_each_side_across_widths_and_field_order() {
    let base = Temp::with("parity-wide-base.rc", BASE_RUNS);
    let target = Temp::with("parity-wide-target.rc", TARGET_RUNS);
    let (b, t) = (
        base.path().to_str().unwrap(),
        target.path().to_str().unwrap(),
    );
    refused(
        &recant(&["diff", b, t]),
        Exit::Usage,
        "mismatched store widths",
    );
    let r = recant(&["diff", b, t, "--set", "p.x=5", "--set", "p.y=-1", "--json"]);
    json(
        &r,
        "v=s['vectors'][0]\nassert v['store']==[5,4294967295,0], v\nassert v['target_store']==[0,0,4294967295,5], v\nassert s['energy_runs']==1\nt=s['totals']\nassert t['rmir_steps']['base']>0 and t['cost_data']['delta']==-1, t",
    );
    let table = recant(&["diff", b, t, "--set", "p.x=5", "--markdown"]);
    assert!(
        ok(&table).contains("base store 5,0,0; target store 0,0,0,5"),
        "{table:?}"
    );
    refused(
        &recant(&["diff", b, t, "--set", "scratch=1"]),
        Exit::Usage,
        &format!("--set on BASE {b}: `scratch`: unknown variable"),
    );
    refused(
        &recant(&["diff", t, b, "--set", "scratch=1"]),
        Exit::Usage,
        &format!("--set on TARGET {b}: `scratch`: unknown variable"),
    );
    refused(
        &recant(&["diff", b, t, "--set", "p.y=0x80000000"]),
        Exit::Usage,
        "out of range for i32",
    );
}

#[test]
fn diff_set_over_a_git_revision_with_a_wider_refactor() {
    let committed = examples_dir().join("scoped/with_feistel.rc");
    let src = std::fs::read_to_string(&committed).unwrap();
    let wider = Temp::with(
        "parity-feistel.rc",
        &src.replacen("\nstruct Block b\n", "\nu32 pad\nstruct Block b\n", 1),
    );
    let root = examples_dir().join("../../..");
    let rev = "HEAD:spec/lang/examples/scoped/with_feistel.rc";
    let w = wider.path().to_str().unwrap();
    refused(
        &recant_in(&root, &["diff", rev, w]),
        Exit::Usage,
        "mismatched store widths",
    );
    let sets = ["b.l=0x1234", "b.r=7", "keys[1]=3"];
    let r = recant_in(&root, &with_sets(&["diff", rev, w], &sets, &["--json"]));
    json(
        &r,
        "assert s['base'].startswith('HEAD:')\nv=s['vectors'][0]\nassert v['store'][:2]==[4660,7] and v['target_store'][:3]==[0,4660,7], v\nassert len(v['target_store'])==len(v['store'])+1\nfor k in ['rmir_steps','pisa_steps','cost_data']:\n assert s['totals'][k]['delta']==0, k",
    );
    refused(
        &recant_in(&root, &["diff", rev, w, "--set", "pad=1"]),
        Exit::Usage,
        &format!("--set on BASE {rev}: `pad`: unknown variable"),
    );
}

#[test]
fn diff_store_overrides_run_lines_and_refuses_conflicts() {
    let k = Temp::with("parity-store.rc", KERNEL);
    let f = k.path().to_str().unwrap();
    let r = recant(&["diff", f, f, "--store", FLAT, "--json"]);
    json(
        &r,
        "v=s['vectors']\nassert len(v)==1 and v[0]['store']==[5,4294967294,1,7,0,4294967293,1,0,0,0,9] and 'target_store' not in v[0]\nassert s['start']=='store'\nfor k,c in s['totals'].items():\n assert c['base']==c['target'], (k,c)",
    );
    let table = recant(&["diff", f, f, "--store", FLAT]);
    assert!(
        ok(&table).contains("Start: --store 5,4294967294,1,7,0,4294967293,1,0,0 m 0,9"),
        "{table:?}"
    );
    let wide = Temp::with("parity-store-wide.rc", BASE_RUNS);
    let narrow = Temp::with("parity-store-narrow.rc", TARGET_RUNS);
    let (w, n) = (
        wide.path().to_str().unwrap(),
        narrow.path().to_str().unwrap(),
    );
    for (args, why) in [
        (
            vec!["diff", f, f, "--store", FLAT, "--set", "p.x=1"],
            "--set cannot be combined with --store",
        ),
        (
            vec!["diff", f, f, "--store", "1,2", "--store", "1,2"],
            "given twice",
        ),
        (vec!["diff", f, f, "--store", "zz"], "--store"),
        (vec!["diff", f, f, "--store"], "--store needs a value"),
        (vec!["diff", f, f, "--set"], "--set needs a value"),
        (
            vec!["diff", w, n, "--store", "1,0,0"],
            &format!("--store on TARGET {n} has 3 words"),
        ),
        (
            vec!["diff", n, w, "--store", "1,0,0"],
            &format!("--store on BASE {n} has 3 words"),
        ),
    ] {
        refused(&recant(&args), Exit::Usage, why);
    }
}

#[test]
fn diff_fuel_budget_and_steps_complete_loop_kernels() {
    let file = examples_dir().join("scoped/crc32_byte.rc");
    let f = file.to_str().unwrap();
    let by_set = recant(&[
        "diff",
        f,
        f,
        "--set",
        "msg[0]=49",
        "--set",
        "msg[1]=50",
        "--set",
        "msg[2]=51",
        "--set",
        "msg[3]=52",
        "--fuel",
        "10",
        "--budget",
        "3",
        "--json",
    ]);
    json(
        &by_set,
        "assert s['energy_runs']==1\nassert s['totals']['rmir_stopped_runs']['base']==0\nassert s['totals']['pisa_stopped_runs']['base']==0\nassert s['totals']['rmir_steps']['base']==328\nv=s['vectors'][0]\nassert v['fuel']==10 and v['budget']==3",
    );
    let by_store = recant(&[
        "diff",
        f,
        f,
        "--store",
        "0,0,0,0,0,0 m 49,50,51,52",
        "--fuel",
        "10",
        "--budget",
        "3",
        "--json",
    ]);
    json(
        &by_store,
        "assert s['energy_runs']==1\nassert s['totals']['rmir_stopped_runs']['base']==0\nassert s['totals']['pisa_stopped_runs']['base']==0",
    );
    let capped = recant(&[
        "diff",
        f,
        f,
        "--set",
        "msg[0]=49",
        "--fuel",
        "10",
        "--budget",
        "3",
        "--steps",
        "50",
        "--json",
    ]);
    json(
        &capped,
        "assert s['energy_runs']==0\nassert s['totals']['pisa_stopped_runs']['base']==1\nassert s['vectors'][0]['steps']==50",
    );
    for (args, why) in [
        (vec!["diff", f, f, "--fuel"], "--fuel needs a value"),
        (vec!["diff", f, f, "--budget"], "--budget needs a value"),
        (vec!["diff", f, f, "--steps"], "--steps needs a value"),
        (vec!["diff", f, f, "--fuel", "nope"], "--fuel"),
        (vec!["diff", f, f, "--budget", "nope"], "--budget"),
        (vec!["diff", f, f, "--steps", "nope"], "--steps"),
        (
            vec!["diff", f, f, "--fuel", "1", "--fuel", "2"],
            "given twice",
        ),
    ] {
        refused(&recant(&args), Exit::Usage, why);
    }
}

#[test]
fn diff_opt_measures_both_optimized_sides() {
    let file = examples_dir().join("linear_layer.rc");
    let f = file.to_str().unwrap();
    let plain = recant(&["diff", f, f, "--json"]);
    let opt = recant(&["diff", f, f, "--opt", "--json"]);
    assert_eq!(opt, recant(&["diff", f, f, "--opt", "--json"]));
    json(&opt, "assert s['opt'] is True and s['start']=='runs'");
    let field = |r: &Ran, k: &str| -> u64 {
        let out = ok(r);
        let at = out.find("\"totals\":{").unwrap();
        let tail = &out[at..];
        let from = tail.find(&format!("\"{k}\":{{\"base\":")).unwrap() + k.len() + 11;
        tail[from..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap()
    };
    for k in ["rmir_steps", "pisa_steps", "pisa_words"] {
        assert!(field(&opt, k) < field(&plain, k), "{k}");
    }
    let mut profiled = 0;
    for store in ["1,2,3,4", "0x01234567,0x89abcdef,0xfedcba98,0x76543210"] {
        profiled += steps(&recant(&[
            "profile", f, "--opt", "--json", "--store", store,
        ]));
    }
    assert_eq!(field(&opt, "rmir_steps"), profiled);
    let table = recant(&["diff", f, f, "--opt", "--markdown"]);
    assert!(
        ok(&table).contains("Optimized: both sides with --opt"),
        "{table:?}"
    );
    let k = Temp::with("parity-opt.rc", KERNEL);
    let kf = k.path().to_str().unwrap();
    let both = recant(&with_sets(&["diff", kf, kf], SETS, &["--opt", "--json"]));
    json(&both, "assert s['opt'] is True and s['start']=='set'");
    let one = recant(&with_sets(&["profile", kf], SETS, &["--opt", "--json"]));
    assert_eq!(field(&both, "rmir_steps"), steps(&one));
    let table = recant(&with_sets(&["diff", kf, kf], SETS, &["--opt"]));
    assert!(ok(&table).contains("Optimized:") && table.out.contains("Start: --set"));
}

#[test]
fn diff_set_with_prove_reaches_the_prover() {
    let k = Temp::with("parity-prove.rc", KERNEL);
    let f = k.path().to_str().unwrap();
    let r = recant_tools(&["diff", f, f, "--set", "p.x=1", "--prove"], &no_tools());
    refused(&r, Exit::Diagnostics, "--prove: no Z3");
}

#[test]
#[ignore = "needs Z3: --prove beside per-side --set vectors"]
fn diff_set_with_live_prove_keeps_verdicts() {
    let file = examples_dir().join("scoped/chacha_qr_proc.rc");
    let f = file.to_str().unwrap();
    let r = recant_tools(
        &[
            "diff", f, f, "--set", "a0=1", "--set", "d1=0x10", "--prove", "--json",
        ],
        &solver::tools_dir(),
    );
    json(
        &r,
        "v=s['prove']['verdicts']['overall']\nassert v['base']=='Proved' and v['target']=='Proved', v\nassert s['start']=='set'",
    );
}

#[test]
fn completions_and_man_list_the_new_flags() {
    let man = recant(&["man", "recant"]);
    for flag in ["\\-\\-set", "\\-\\-store", "\\-\\-opt"] {
        assert!(ok(&man).contains(flag), "{flag}");
    }
    let between = |out: &str, from: &str, to: &str| {
        let at = out.find(from).unwrap();
        let end = at + out[at..].find(to).unwrap();
        out[at..end].to_string()
    };
    let bash = recant(&["completions", "bash"]);
    let zsh = recant(&["completions", "zsh"]);
    for (out, pad) in [(ok(&bash), "    "), (ok(&zsh), "        ")] {
        let analyze = between(out, &format!("\n{pad}analyze)"), &format!("\n{pad}diff)"));
        assert!(analyze.contains("--set"), "{analyze}");
        let diff = between(out, &format!("\n{pad}diff)"), &format!("\n{pad}cost)"));
        for flag in ["--opt", "--set", "--store", "--fuel", "--budget", "--steps"] {
            assert!(diff.contains(flag), "{flag}: {diff}");
        }
    }
    let fish = recant(&["completions", "fish"]);
    for (cmd, flag) in [
        ("analyze", "set"),
        ("diff", "opt"),
        ("diff", "set"),
        ("diff", "store"),
        ("diff", "fuel"),
        ("diff", "budget"),
        ("diff", "steps"),
    ] {
        let line = format!("__fish_seen_subcommand_from {cmd}' -l {flag}");
        assert!(ok(&fish).contains(&line), "{line}");
    }
    let help = recant(&["--help"]);
    assert!(ok(&help).contains(
        "recant diff BASE TARGET [--json | --markdown] [--params PARAMS] [--prove] [--opt]"
    ));
}
