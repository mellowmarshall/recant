use super::Args;
use super::engine::Fault;
use crate::named_store_render::Named;
use recant_ast::runs::Outcome;
use recant_syntax::render::string;

pub(super) struct Failure {
    pub fault: Fault,
    pub input: Vec<u32>,
    pub run_line: String,
    pub replay_command: String,
    pub named: Option<Named>,
}

pub(super) fn store(input: &[u32], n: usize) -> String {
    let vars = Outcome::Ok(input[..n].to_vec()).to_string();
    if input.len() == n {
        vars
    } else {
        format!("{vars} m {}", Outcome::Ok(input[n..].to_vec()))
    }
}

fn json_failure(a: &Args, f: &Failure) -> String {
    let named = match (a.named, &f.named) {
        (false, _) => String::new(),
        (true, Some(n)) => format!(",\"named_input\":{}", n.json()),
        (true, None) => ",\"named_input\":null".into(),
    };
    format!(
        "{{\"property\":{},\"shrunk_input\":{:?},\"run_line\":{},\"detail\":{}{named}}}",
        string(f.fault.property),
        f.input,
        string(&f.run_line),
        string(&format!("{}; replay: {}", f.fault.detail, f.replay_command))
    )
}

pub(super) fn text(a: &Args, checked: u32, skipped: u64, failure: Option<Failure>) -> String {
    let passed = failure.is_none() && checked == a.iterations;
    let engine = a.engine.name();
    if a.json {
        let failure = failure.map_or_else(|| "null".into(), |f| json_failure(a, &f));
        return format!(
            "{{\"passed\":{passed},\"seed\":{},\"iterations\":{},\"checked\":{checked},\"skipped_requires\":{skipped},\"engine\":\"{engine}\",\"max_steps\":{},\"opt\":{},\"replay\":{},\"failure\":{failure}}}\n",
            a.seed,
            a.iterations,
            a.max_steps,
            a.opt,
            a.replay
                .as_ref()
                .map_or_else(|| "null".into(), |ws| format!("{ws:?}"))
        );
    }
    let status = if passed { "PASS" } else { "FAIL" };
    let mut text = format!(
        "{status} seed={} iterations={} checked={checked} skipped_requires={skipped} engine={engine} max_steps={} opt={} replay={:?}\n",
        a.seed, a.iterations, a.max_steps, a.opt, a.replay
    );
    if let Some(f) = failure {
        let kind = if a.replay.is_some() {
            "replay"
        } else {
            "shrunk"
        };
        text += &format!(
            "{}: {}\n{kind} start store: {:?}\n",
            f.fault.property, f.fault.detail, f.input
        );
        if let Some(n) = f.named.as_ref().filter(|_| a.named) {
            text += &format!("named_input: {}\n", n.line());
        }
        text += &format!("{}\nreplay: {}\n", f.run_line, f.replay_command);
    }
    text
}
