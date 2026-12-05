use super::*;
use recant_ast::runs;
use recant_syntax::contracts;

#[test]
fn decode_entry_words_in_feistel_store_order() {
    let src = include_str!("../../../../spec/lang/examples/scoped/with_feistel.rc");
    let parsed = contracts::parse(src).expect("parse Feistel");
    let main = parsed
        .contracts
        .iter()
        .find(|k| k.proc.text == "main")
        .expect("main");
    let sub = parsed.subject(main).expect("make the subject");
    let run = runs::runs(src).expect("read the runs").remove(0);
    let count = sub.program.vars.len();
    let (words, memory) = run.start.split_at(count);
    let names = entry_names(count, Some(memory.len() as u32));
    let z3 = "sat
sat
((x0 #x01234567)
 (x1 #x89abcdef)
 (x2 #x00000000)
 (x3 #x00000000)
 (x4 #x00000000)
 (x5 #x00000000)
 (x6 #x00000000)
 (x7 #x00000000)
 (x8 #x00000000)
 (mw0 #x0f1e2d3c)
 (mw1 #x4b5a6978)
 (mw2 #x8796a5b4)
 (mw3 #xc3d2e1f0))
";
    let answer = responses(z3).expect("read Z3's Feistel model");
    let Response::Values(values) = &answer[2] else {
        panic!("missing model values")
    };
    let model = Model::new(values.iter().rev().map(|(n, v)| (n.as_str(), *v)));
    assert_eq!(
        names.read(&model).unwrap(),
        Store {
            words: words.to_vec(),
            memory: Some(memory.to_vec())
        }
    );
}
