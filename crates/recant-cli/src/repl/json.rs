use super::exec::Store;
use super::render::label;
use super::{Limits, Reply};
use recant_syntax::render::string;

fn store(s: &Store) -> String {
    let vars: Vec<String> = s
        .vars
        .iter()
        .map(|(n, v)| format!("{}:{v}", string(&label(n))))
        .collect();
    let arrays: Vec<String> = s
        .arrays
        .iter()
        .map(|(n, ws)| {
            let ws: Vec<String> = ws.iter().map(u32::to_string).collect();
            format!("{}:[{}]", string(n), ws.join(","))
        })
        .collect();
    format!(
        "{{\"vars\":{{{}}},\"arrays\":{{{}}}}}",
        vars.join(","),
        arrays.join(",")
    )
}

pub(super) fn start(limits: Limits, loaded: Option<&str>, s: &Store) -> String {
    format!(
        "{{\"event\":\"start\",\"edition\":\"2027\",\"opt\":{},\"fuel\":{},\"budget\":{},\"engine\":\"{}\",\"steps\":{},\"loaded\":{},\"store\":{}}}\n",
        limits.opt,
        limits.fuel,
        limits.budget,
        super::engine::name(limits.engine),
        limits.steps,
        loaded.map_or("null".into(), string),
        store(s)
    )
}

pub(super) fn response(input: &str, kind: &str, r: &Result<Reply, String>, s: &Store) -> String {
    let fields = match r {
        Ok(reply) => format!(
            "\"ok\":true,\"text\":{}{}{}",
            string(&reply.text),
            reply
                .value
                .as_ref()
                .map_or(String::new(), |v| format!(",\"value\":{}", string(v))),
            reply.fields
        ),
        Err(e) => format!("\"ok\":false,\"error\":{}", string(e)),
    };
    format!(
        "{{{fields},\"kind\":{},\"input\":{},\"store\":{}}}\n",
        string(kind),
        string(input),
        store(s)
    )
}
