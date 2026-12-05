use super::*;
use recant_ast::runs;
use recant_syntax::contracts;

#[test]
fn replay_and_render_a_feistel_memory_clause() {
    let text = "keys[2] !=\n    old(keys[2])";
    let src = include_str!("../../../../spec/lang/examples/scoped/with_feistel.rc")
        .replace("keys[2] == old(keys[2])", text);
    replay_memory_clause(&src, text);
}

#[test]
fn replay_and_render_a_raw_memory_clause() {
    let text = "r != old(r) + m[0] + m[2]";
    let src = include_str!("../../../../spec/lang/examples/memory/memory_xor.rc").replace(
        "procedure main\n",
        &format!("procedure main\n  requires s == 0 && t == 0\n  ensures {text}\n"),
    );
    replay_memory_clause(&src, text);
}

fn replay_memory_clause(src: &str, text: &str) {
    let parsed = contracts::parse(src).expect("parse the example");
    let k = parsed
        .contracts
        .iter()
        .find(|k| k.proc.text == "main")
        .expect("main");
    let sub = parsed.subject(k).expect("make the subject");
    let run = runs::runs(src).expect("read the runs").remove(0);
    let (words, mem) = run.start.split_at(sub.program.vars.len());
    let start = Store {
        words: words.to_vec(),
        memory: Some(mem.to_vec()),
    };
    let lines = Lines::new(src);
    let ce = explain(
        &sub,
        &lines,
        k.proc.span,
        Witness::Replay(start, (run.fuel, run.budget)),
    )
    .expect("replay the example run");
    let runs::Outcome::Ok(expected) = run.want else {
        panic!("the sample run ends with a store");
    };
    assert_eq!(
        ce.end
            .as_ref()
            .unwrap()
            .iter()
            .map(|(_, w)| *w)
            .collect::<Vec<_>>(),
        expected[..words.len()]
    );
    assert_eq!(ce.end_memory.as_deref(), Some(&expected[words.len()..]));
    let at = src.find(text).expect("find the violated clause");
    let pos = lines.pos(at);
    assert_eq!(
        ce.violated,
        vec![Violation::new(
            "ensures",
            &lines,
            Span::new(at, at + text.len())
        )]
    );
    assert!(ce.json().contains(&format!(
        "\"violated\":[{{\"kind\":\"ensures\",\"line\":{},\"col\":{},\"text\":{}}}]",
        pos.line,
        pos.col,
        string(text)
    )));
}
