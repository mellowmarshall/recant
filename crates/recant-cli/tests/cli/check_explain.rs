use crate::check_gate::fresh_tools;
use crate::support::{Ran, Temp, example, examples_dir, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_mir::interp::{State, run_seen};
use recant_mir::{ir::Dir, lower::lower, wf};
use recant_smt::solver;
use recant_syntax::contracts::{self, Side, Subject, Words};
use recant_syntax::laws::{BY_CHECK, BY_EDITION, BY_PARK, BY_SPEC, checked_by, strings};
use recant_syntax::render::string;
use recant_syntax::runs::{Outcome, outcome};
use recant_syntax::span::Lines;
use std::path::Path;

#[test]
fn explain_requires_prove() {
    let file = examples_dir().join("scoped/with_feistel.rc");
    let out = recant(&["check", file.to_str().unwrap(), "--explain"]);
    assert_eq!(out.code, Exit::Usage);
    assert!(out.err.contains("--explain"), "{out:?}");
    assert!(out.err.contains("--prove"), "{out:?}");
    assert!(out.err.contains("recant --help"), "{out:?}");
    let out = recant(&["check", "--help"]);
    assert_eq!(out.code, Exit::Ok);
    assert!(out.out.contains("[--prove [--explain]]"), "{out:?}");
}

fn explain(file: &Temp, tools: &Path, json: bool) -> Ran {
    let mut args = vec![
        "check",
        file.path().to_str().unwrap(),
        "--prove",
        "--explain",
    ];
    if json {
        args.push("--json");
    }
    let out = recant_tools(&args, tools);
    assert_eq!(out.code, Exit::Diagnostics, "{out:?}");
    out
}

fn proof<'a>(out: &'a str, proc: &str) -> &'a str {
    let (_, rest) = out
        .split_once(&format!("\"procedure\":\"{proc}\","))
        .expect(out);
    let (proof, _) = rest.split_once("},{\"procedure\":").unwrap_or((rest, ""));
    assert!(proof.starts_with("\"outcome\":\"refuted\","), "{out}");
    proof.split_once("\"counterexample\":{").expect(out).1
}

fn field<'a>(json: &'a str, name: &str, begin: char, end: char) -> &'a str {
    json.split_once(&format!("\"{name}\":{begin}"))
        .and_then(|(_, text)| text.split_once(end))
        .expect(json)
        .0
}

fn store(json: &str, name: &str, sub: &Subject) -> Vec<u32> {
    let object = field(json, name, '{', '}');
    sub.program
        .vars
        .iter()
        .map(|n| {
            let (_, word) = object
                .split_once(&format!("{}:", string(&n.text)))
                .expect(object);
            word.split(',').next().unwrap().parse().expect(word)
        })
        .collect()
}

fn word_list(json: &str, name: &str) -> Vec<u32> {
    if json.contains(&format!("\"{name}\":null")) {
        return Vec::new();
    }
    field(json, name, '[', ']')
        .split(',')
        .filter(|w| !w.is_empty())
        .map(|w| w.parse().expect(w))
        .collect()
}

fn source_clause(json: &str, src: &str, kind: &str, text: &str) {
    let pos = Lines::new(src).pos(src.find(text).expect(text));
    let fields = format!(
        "{{\"kind\":{},\"line\":{},\"col\":{},\"text\":{}",
        string(kind),
        pos.line,
        pos.col,
        string(text)
    );
    assert!(json.contains(&fields), "{fields}\n{json}");
}

fn replay_limits(json: &str) -> (u32, u32) {
    let [fuel, budget] = word_list(json, "fuel")[..] else {
        panic!("the replay needs fuel and budget: {json}");
    };
    (fuel, budget)
}

fn run(file: &Temp, start: &[u32], (fuel, budget): (u32, u32)) -> Ran {
    let start = start
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    recant(&[
        "run",
        file.path().to_str().unwrap(),
        "--store",
        &start,
        "--fuel",
        &fuel.to_string(),
        "--budget",
        &budget.to_string(),
    ])
}

fn replay_ensures(src: &str, file: &Temp, tools: &Path, text: &str) {
    let parsed = contracts::parse(src).expect("parse the example");
    let k = parsed
        .contracts
        .iter()
        .find(|k| k.proc.text == "main")
        .expect("main");
    let sub = parsed.subject(k).expect("make the subject");
    let out = explain(file, tools, true);
    assert!(out.out.contains("\"counterexample\":null"), "{out:?}");
    let ce = proof(&out.out, "main");
    assert!(ce.starts_with("\"kind\":\"run\","), "{ce}");
    source_clause(ce, src, "ensures", text);
    assert_eq!(ce.matches("\"kind\":\"ensures\"").count(), 1, "{ce}");
    let start = store(ce, "start", &sub);
    let end = store(ce, "end", &sub);
    let mem = word_list(ce, "memory");
    let end_mem = word_list(ce, "end_memory");
    let flat = [start.clone(), mem.clone()].concat();
    let expected = [end.clone(), end_mem.clone()].concat();
    let (fuel, budget) = replay_limits(ce);
    let r = run(file, &flat, (fuel, budget));
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(outcome(r.out.trim()), Ok(Outcome::Ok(expected.clone())));
    let module = lower(&sub.program).unwrap();
    let checked = wf::check(&module).unwrap();
    let state = State::flat(start.len(), &flat).unwrap();
    let mut steps = 0;
    let replayed = run_seen(&checked, Dir::Forward, fuel, budget, state, |_| steps += 1).unwrap();
    assert_eq!(replayed.words(), expected);
    assert!(ce.contains(&format!("\"steps\":{steps},")), "{ce}");
    let words = |words, mem| Words {
        names: &sub.program.vars,
        words,
        mem,
        arrays: &sub.arrays,
    };
    let entry = words(&start, &mem);
    let exit = words(&end, &end_mem);
    for c in &sub.clauses {
        let failed = c.side == Side::Ensures && Lines::new(src).text(c.span) == text;
        assert_eq!(c.holds(&entry, &exit), Some(!failed));
    }
    let human = explain(file, tools, false);
    let pos = Lines::new(src).pos(src.find(text).unwrap());
    assert!(
        human
            .out
            .contains(&format!("counterexample (run), {steps} R-MIR steps")),
        "{human:?}"
    );
    assert!(
        human.out.contains(&format!("ensures at {pos}: {text}")),
        "{human:?}"
    );
    for (n, w) in sub.program.vars.iter().zip(start) {
        assert!(
            human.out.contains(&format!("{}={w} ({w:#x})", n.text)),
            "{human:?}"
        );
    }
    let legacy = recant_tools(
        &["check", file.path().to_str().unwrap(), "--prove", "--json"],
        tools,
    );
    assert_eq!(legacy.code, Exit::Diagnostics, "{legacy:?}");
    assert!(
        legacy.out.contains("\"detail\":\"counterexample: "),
        "{legacy:?}"
    );
    assert!(!legacy.out.contains("\"counterexample\":"), "{legacy:?}");
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): explain refuted Feistel contract and replay on CLI"]
fn feistel_counterexample_replays_on_the_cli() {
    let tools = Temp::new("tools");
    let src = example("scoped/with_feistel.rc")
        .replace("keys[2] == old(keys[2])", "keys[2] != old(keys[2])");
    let file = Temp::with("feistel_refuted.rc", &src);
    replay_ensures(&src, &file, &fresh_tools(&tools), "keys[2] != old(keys[2])");
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): explain refuted loop-free contract and replay on CLI"]
fn loop_free_counterexample_replays_on_the_cli() {
    let tools = Temp::new("tools");
    let src = example("scoped/clamp_if.rc").replace(
        "s.val + s.excess == old(s.val)",
        "s.val + s.excess != old(s.val)",
    );
    let file = Temp::with("clamp_refuted.rc", &src);
    replay_ensures(
        &src,
        &file,
        &fresh_tools(&tools),
        "s.val + s.excess != old(s.val)",
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): explain assertion-stop refutation and replay on CLI"]
fn assertion_counterexample_replays_on_the_cli() {
    let tools = Temp::new("tools");
    let src = example("assert_call.rc").replace(
        "procedure main\n",
        "procedure main\n  ensures x0 == old(x0)\n",
    );
    let parsed = contracts::parse(&src).expect("parse assert_call");
    let sub = parsed
        .subject(&parsed.contracts[0])
        .expect("make the subject");
    let file = Temp::with("assert_call_with_contract.rc", &src);
    let tools = fresh_tools(&tools);
    let out = explain(&file, &tools, true);
    let ce = proof(&out.out, "main");
    assert!(ce.starts_with("\"kind\":\"run\","), "{ce}");
    assert!(ce.contains("\"end\":null"), "{ce}");
    assert!(ce.contains("\"stop_kind\":\"SAssert\""), "{ce}");
    let guard = "x1 == 1";
    let pos = Lines::new(&src).pos(src.rfind(guard).unwrap());
    assert!(
        ce.contains(&format!(
            "\"kind\":\"stop\",\"line\":{},\"col\":{},\"text\":{}",
            pos.line,
            pos.col,
            string(guard)
        )),
        "{ce}"
    );
    let start = store(ce, "start", &sub);
    let r = run(&file, &start, replay_limits(ce));
    assert_eq!(r.code, Exit::Stop, "{r:?}");
    assert_eq!(outcome(r.out.trim()), Ok(Outcome::Stop("SAssert".into())));
    let human = explain(&file, &tools, false);
    assert!(
        human
            .out
            .contains(&format!("stop: SAssert at {pos}: an assertion failed")),
        "{human:?}"
    );
    let f = file.path().to_str().unwrap();
    let v = solver::version();
    let laws = checked_by(&[BY_CHECK, BY_PARK, BY_EDITION, BY_SPEC]);
    let cex = format!("counterexample: x0={:#x}, x1={:#x}", start[0], start[1]);
    let legacy = recant_tools(&["check", f, "--prove"], &tools);
    assert_eq!(legacy.code, Exit::Diagnostics);
    assert_eq!(
        legacy.out,
        format!(
            "{f}: prove: z3 {v}: contracts: 1\n  main  refuted (1 clauses; the fuel it needs; no data memory; 0.000 s): {cex}\n{f}: FAILED (laws checked: {})\n",
            laws.join(", ")
        )
    );
    let legacy = recant_tools(&["check", f, "--prove", "--json"], &tools);
    assert_eq!(legacy.code, Exit::Diagnostics);
    assert_eq!(
        legacy.out,
        format!(
            "{{\"ok\":false,\"file\":{},\"laws_checked\":{},\"diagnostics\":[],\"proofs\":{{\"solver\":\"z3 {v}\",\"error\":null,\"contract_count\":1,\"results\":[{{\"procedure\":\"main\",\"outcome\":\"refuted\",\"detail\":{},\"fuel\":null,\"memory\":null,\"clauses\":1}}]}},\"budgets\":null}}\n",
            string(f),
            strings(&laws),
            string(&cex)
        )
    );
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): explain inductive loop obligation refutations"]
fn induction_names_failed_obligations_and_reports_model_states() {
    let temp = Temp::new("tools");
    let tools = fresh_tools(&temp);
    let original = example("scoped/loop_inductive.rc");
    for (before, after, kind, clause, text) in [
        (
            "decreases n - i",
            "invariant 0 < i\n      decreases n - i",
            "loop_entry",
            "invariant",
            "0 < i",
        ),
        (
            "decreases n - i",
            "invariant i == 0\n      decreases n - i",
            "inductive_step",
            "invariant",
            "i == 0",
        ),
        (
            "decreases n - i",
            "decreases i + n",
            "inductive_step",
            "decreases",
            "i + n",
        ),
        (
            "from i == 0",
            "from i <= 1",
            "inductive_step",
            "stop",
            "i <= 1",
        ),
        (
            "      invariant acc - old(acc) == i * (i + 1) >> 1\n",
            "",
            "inductive_exit",
            "ensures",
            "acc - old(acc) == n * (n + 1) >> 1",
        ),
        (
            "requires n < 65536\n  ensures n == old(n)\n  ensures acc - old(acc) == n *",
            "requires n < 2\n  ensures n == old(n)\n  ensures acc - old(acc) != n *",
            "run",
            "ensures",
            "acc - old(acc) != n * (n + 1) >> 1",
        ),
    ] {
        let src = original.replacen(before, after, 1);
        let file = Temp::with("loop_refuted.rc", &src);
        let out = explain(&file, &tools, true);
        let ce = proof(&out.out, "sum_to");
        assert!(ce.starts_with(&format!("\"kind\":\"{kind}\",")), "{ce}");
        assert_eq!(ce.contains("\"steps\":null"), kind != "run", "{ce}");
        let prefix = if clause == "stop" { "from" } else { clause };
        let source = format!("{prefix} {text}");
        let pos = Lines::new(&src).pos(src.find(&source).unwrap() + prefix.len() + 1);
        assert!(
            ce.contains(&format!(
                "\"kind\":\"{clause}\",\"line\":{},\"col\":{},\"text\":{}",
                pos.line,
                pos.col,
                string(text)
            )),
            "{ce}"
        );
        if clause == "decreases" {
            let number = |key: &str| {
                ce.split_once(key)
                    .unwrap()
                    .1
                    .split([',', '}'])
                    .next()
                    .unwrap()
                    .parse::<u32>()
                    .unwrap()
            };
            assert_eq!(number("\"after\":"), number("\"before\":") + 1, "{ce}");
        }
        if clause == "stop" {
            assert!(ce.contains("\"stop_kind\":\"SAssert\""), "{ce}");
        } else if kind == "inductive_step" {
            assert!(ce.contains("\"end\":{"), "{ce}");
            assert!(ce.contains("\"entry\":{"), "{ce}");
        }
    }
    let src = original
        .replacen(
            "decreases n - i",
            "invariant 0 < i\n      decreases n - i",
            1,
        )
        .replacen("decreases n - j", "decreases j + n", 1);
    let file = Temp::with("loop_with_memory_refuted.rc", &src);
    let out = explain(&file, &tools, true);
    let ce = proof(&out.out, "xor_prefix");
    assert!(ce.starts_with("\"kind\":\"inductive_step\","), "{ce}");
    source_clause(ce, &src, "decreases", "j + n");
    let memory = word_list(ce, "memory");
    assert_eq!(memory.len(), 16);
    assert_eq!(word_list(ce, "entry_memory"), memory);
    assert_eq!(word_list(ce, "end_memory"), memory);
}
