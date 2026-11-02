//! The stated results of the examples, checked with the real core
//! semantics: each `// run: START -> RESULT [with fuel N] [with budget N]`
//! line of an example in spec/lang/examples is run in Bend 2 on core.bend's
//! own `exec`, with the example lowered to core terms. The forward run must
//! give RESULT (a store, or `stop REASON`), and when it finishes, the
//! inverse (`inv`) run after it must give back START. Fuel defaults to 4
//! and the budget to 0, as core.bend's `there_back`.
//!
//! Ignored by default: it needs Bend 2. Like scripts/laws/check.sh it runs
//! `bend` from PATH; where there is none, it runs bun with the Bend
//! checkout at [`BEND_CHECKOUT`] (check.sh takes that path as `--bend PATH`;
//! a test takes no options, and an environment variable would need a fleet
//! declaration, so the path is fixed here). Run it with
//! `cargo test -p recant-syntax --test bend -- --ignored`.

use recant_syntax::{lower::lower, parse};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The Bend 2 checkout used when `bend` is not on PATH.
const BEND_CHECKOUT: &str = "/data/Dev/recant-spikes/bend/bend2/main.ts";

#[derive(Debug, PartialEq)]
enum Outcome {
    Ok(Vec<u32>),
    Stop(String),
}

struct Run {
    file: String,
    procs: String,
    prog: String,
    start: Vec<u32>,
    want: Outcome,
    fuel: u32,
    budget: u32,
}

fn word(s: &str) -> u32 {
    let s = s.trim();
    let v = match s.strip_prefix("0x").or(s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16),
        None => s.parse(),
    };
    v.unwrap_or_else(|e| panic!("{s:?} is not a word: {e}"))
}

fn store(s: &str) -> Vec<u32> {
    let inner = s.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .filter(|w| !w.trim().is_empty())
        .map(word)
        .collect()
}

/// The run lines of every example, with the example's core terms.
fn runs(dir: &Path) -> Vec<Run> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("examples")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let file = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let src = std::fs::read_to_string(&path).expect("readable");
        let p = parse(&src).unwrap_or_else(|d| panic!("{file}: {d}"));
        let t = lower(&p).unwrap_or_else(|ds| panic!("{file}: {ds:?}"));
        for line in src.lines().filter_map(|l| l.strip_prefix("// run:")) {
            let (start, rest) = line.split_once("->").expect("run: START -> RESULT");
            let mut parts = rest.split(" with ");
            let result = parts.next().unwrap_or_default().trim();
            let (mut fuel, mut budget) = (4, 0);
            for opt in parts {
                match opt.trim().split_once(' ') {
                    Some(("fuel", n)) => fuel = n.trim().parse().expect("fuel"),
                    Some(("budget", n)) => budget = n.trim().parse().expect("budget"),
                    _ => panic!("{file}: unknown run option {opt:?}"),
                }
            }
            let want = match result.strip_prefix("stop ") {
                Some(why) => Outcome::Stop(why.trim().to_string()),
                None => Outcome::Ok(store(result)),
            };
            out.push(Run {
                file: file.clone(),
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                start: store(start),
                want,
                fuel,
                budget,
            });
        }
    }
    out
}

/// The outcomes in Bend's printed result, in order.
fn outcomes(text: &str) -> Vec<Outcome> {
    let (mut out, mut bits, mut words) = (Vec::new(), Vec::new(), Vec::new());
    for tok in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        match tok {
            "ROk" => words.clear(),
            "True" | "False" => bits.push(tok == "True"),
            "WNil" => {
                let w = bits
                    .iter()
                    .rev()
                    .fold(0u32, |acc, &b| (acc << 1) | u32::from(b));
                words.push(w);
                bits.clear();
            }
            "StNil" => out.push(Outcome::Ok(std::mem::take(&mut words))),
            "SFuel" | "SAssert" | "SCheck" => out.push(Outcome::Stop(tok.to_string())),
            _ => {}
        }
    }
    out
}

fn bend(dir: &Path, file: &str) -> String {
    let run = |cmd: &mut Command| cmd.current_dir(dir).output();
    let out = match run(Command::new("bend").arg(file)) {
        Ok(o) => o,
        Err(_) => run(Command::new("bun").arg(BEND_CHECKOUT).arg(file))
            .expect("Bend 2: `bend` on PATH, or bun and the Bend checkout"),
    };
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn stated_results_hold_on_core_bend() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let runs = runs(&root.join("spec/lang/examples"));
    assert!(
        runs.len() >= 9,
        "every example states a result: {}",
        runs.len()
    );
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    // core.bend's own main is its last definition; the test brings its own
    let core = &core[..core.rfind("\ndef main(").expect("core.bend has a main")];
    let mut bend_src = format!("{core}\n");
    let mut mains = Vec::new();
    for (i, r) in runs.iter().enumerate() {
        let st = format!(
            "ROk{{{}StNil{{}}{}}}",
            r.start
                .iter()
                .map(|v| format!("StCon{{lit({v}), "))
                .collect::<String>(),
            "}".repeat(r.start.len())
        );
        let (f, b) = (r.fuel, r.budget);
        bend_src += &format!(
            "\ndef ps{i}() -> Procs:\n  {}\n\ndef c{i}() -> Stmt:\n  {}\n\n\
             def t{i}() -> Outcome & Outcome:\n  (exec(ps{i}(), {f}n, c{i}(), {b}n, True{{}}, {st}), \
             exec(ps{i}(), {f}n, inv(c{i}()), {b}n, True{{}}, exec(ps{i}(), {f}n, c{i}(), {b}n, True{{}}, {st})))\n",
            r.procs, r.prog
        );
        mains.push(format!("t{i}()"));
    }
    let pair = |f: fn(&str, &str) -> String, xs: &[String]| {
        xs.iter()
            .rev()
            .cloned()
            .reduce(|acc, x| f(&x, &acc))
            .unwrap_or_default()
    };
    let tys = vec![String::from("Outcome & Outcome"); mains.len()];
    let ty = pair(|x, acc| format!("({x}) & ({acc})"), &tys);
    let val = pair(|x, acc| format!("({x}, {acc})"), &mains);
    bend_src += &format!("\ndef main() -> {ty}:\n  {val}\n");
    // one directory per run, so two runs at a time do not share run.bend
    let dir = std::env::temp_dir().join(format!("recant-syntax-bend-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    std::fs::write(dir.join("run.bend"), &bend_src).expect("write run.bend");
    let text = bend(&dir, "run.bend");
    let _ = std::fs::remove_dir_all(&dir);
    let got = outcomes(&text);
    assert_eq!(
        got.len(),
        2 * runs.len(),
        "Bend output:\n{}",
        &text[..text.len().min(2000)]
    );
    for (i, r) in runs.iter().enumerate() {
        let (fwd, back) = (&got[2 * i], &got[2 * i + 1]);
        assert_eq!(fwd, &r.want, "{}: forward run from {:?}", r.file, r.start);
        let want_back = match fwd {
            Outcome::Ok(_) => Outcome::Ok(r.start.clone()),
            Outcome::Stop(why) => Outcome::Stop(why.clone()),
        };
        assert_eq!(
            back, &want_back,
            "{}: the inverse after the forward run",
            r.file
        );
        println!("{}: {:?} -> {:?}, inverse back: ok", r.file, r.start, fwd);
    }
}
