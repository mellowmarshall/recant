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
    pub kind: &'static str,
    pub shrunk: bool,
    pub corpus_file: Option<String>,
}

#[derive(Default)]
pub(super) struct Tally {
    pub checked: u32,
    pub skipped: u64,
    pub replayed: usize,
    pub saved: Option<String>,
    pub cap: u64,
}

fn json_path(p: &Option<String>) -> String {
    p.as_deref().map_or_else(|| "null".into(), string)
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
        "{{\"property\":{},\"shrunk_input\":{:?},\"shrunk\":{},\"corpus_file\":{},\"run_line\":{},\"detail\":{}{named}}}",
        string(f.fault.property),
        f.input,
        f.shrunk,
        json_path(&f.corpus_file),
        string(&f.run_line),
        string(&format!("{}; replay: {}", f.fault.detail, f.replay_command))
    )
}

pub(super) fn text(a: &Args, t: &Tally, failure: Option<Failure>) -> String {
    let (checked, skipped) = (t.checked, t.skipped);
    let passed = failure.is_none() && checked == a.iterations;
    let engine = a.engine.name();
    if a.json {
        let failure = failure.map_or_else(|| "null".into(), |f| json_failure(a, &f));
        return format!(
            "{{\"passed\":{passed},\"seed\":{},\"iterations\":{},\"checked\":{checked},\"skipped_requires\":{skipped},\"engine\":\"{engine}\",\"max_steps\":{},\"opt\":{},\"zero_burn\":{},\"replay\":{},\"max_attempts\":{},\"corpus_replayed\":{},\"corpus_saved\":{},\"failure\":{failure}}}\n",
            a.seed,
            a.iterations,
            a.max_steps,
            a.opt,
            a.zero_burn,
            a.replay
                .as_ref()
                .map_or_else(|| "null".into(), |ws| format!("{ws:?}")),
            t.cap,
            t.replayed,
            json_path(&t.saved)
        );
    }
    let status = if passed { "PASS" } else { "FAIL" };
    let corpus = match a.corpus {
        Some(_) => format!(" corpus_replayed={}", t.replayed),
        None => String::new(),
    };
    let mut text = format!(
        "{status} seed={} iterations={} checked={checked} skipped_requires={skipped}{corpus} engine={engine} max_steps={} opt={} replay={:?}\n",
        a.seed, a.iterations, a.max_steps, a.opt, a.replay
    );
    if let Some(f) = failure {
        text += &format!(
            "{}: {}\n{} start store: {:?}\n",
            f.fault.property, f.fault.detail, f.kind, f.input
        );
        if let Some(p) = &f.corpus_file {
            text += &format!("corpus file: {p}\n");
        }
        if let Some(p) = &t.saved {
            text += &format!("corpus saved: {p}\n");
        }
        if let Some(n) = f.named.as_ref().filter(|_| a.named) {
            text += &format!("named_input: {}\n", n.line());
        }
        text += &format!("{}\nreplay: {}\n", f.run_line, f.replay_command);
    }
    text
}
