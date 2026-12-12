use super::input::{self, TestSource};
use crate::args_test::{TestCmd, TestFormat};
use crate::doc_cache::DocCache;
use crate::exit::Exit;
use crate::source_entry::library_stub;
use crate::stages;
use crate::test_runner_json::messages;
use recant_syntax::render::string;

struct Entry {
    path: String,
    library: bool,
    vectors: usize,
    error: Option<String>,
}

fn entry(source: &TestSource, cache: &mut DocCache) -> Result<Entry, Exit> {
    if let Some(Err(err)) = &source.manifest {
        return Ok(Entry {
            path: source.label.clone(),
            library: false,
            vectors: 0,
            error: Some(format!("{}: {err}", source.label)),
        });
    }
    Ok(match input::load_source(source, cache)? {
        Ok(src) => Entry {
            path: source.label.clone(),
            library: library_stub(&src).is_some(),
            vectors: src.lines().filter(|l| l.starts_with("// run:")).count(),
            error: None,
        },
        Err(msg) => Entry {
            path: source.label.clone(),
            library: false,
            vectors: 0,
            error: Some(msg),
        },
    })
}

fn json(e: &Entry) -> String {
    let kind = if e.library { "library" } else { "program" };
    let error = e.error.as_deref().map_or_else(|| "null".into(), string);
    format!(
        "{{\"path\":{},\"kind\":\"{kind}\",\"vectors\":{},\"error\":{error}}}",
        string(&e.path),
        e.vectors
    )
}

fn human(e: &Entry) -> String {
    if let Some(error) = &e.error {
        return format!("FAIL {error}\n");
    }
    let plural = if e.vectors == 1 { "" } else { "s" };
    let library = if e.library { "  (library)" } else { "" };
    format!("{}  {} vector{plural}{library}\n", e.path, e.vectors)
}

pub(super) fn command(
    c: &TestCmd,
    sources: &[TestSource],
    cache: &mut DocCache,
    errors: &[String],
) -> Result<Exit, Exit> {
    let mut entries = Vec::with_capacity(sources.len());
    for source in sources {
        entries.push(entry(source, cache)?);
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let files_total = entries.len();
    let vectors_total: usize = entries.iter().map(|e| e.vectors).sum();
    let ok = errors.is_empty() && entries.iter().all(|e| e.error.is_none());
    let report = if c.format == TestFormat::Json {
        let rows = entries.iter().map(json).collect::<Vec<_>>().join(",");
        format!(
            "{{\"schema\":\"recant.test.list.v1\",\"passed\":{ok},\"files_total\":{files_total},\"vectors_total\":{vectors_total},\"files\":[{rows}],\"errors\":[{}]}}\n",
            messages(errors)
        )
    } else {
        let mut out: String = entries.iter().map(human).collect();
        for e in errors {
            out += &format!("FAIL {e}\n");
        }
        out + &format!("{files_total} files, {vectors_total} vectors\n")
    };
    stages::say(&report)?;
    Ok(if ok { Exit::Ok } else { Exit::Diagnostics })
}
