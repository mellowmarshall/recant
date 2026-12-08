#![doc = "The `mir --stats` instruction counts and the `mir --callgraph` procedure call graph."]

use crate::mir_export::{all, quoted};
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Proc};
use recant_syntax::render::string;

const KEYS: [&str; 11] = [
    "blocks",
    "instructions",
    "updates",
    "swaps",
    "mem",
    "calls",
    "uncalls",
    "burns",
    "parks",
    "io",
    "forks",
];

fn counts(p: &Proc) -> [usize; 11] {
    let mut c = [0usize; 11];
    c[0] = p.blocks.len();
    for b in &p.blocks {
        c[1] += b.body.len();
        if matches!(b.tail, Link::Fork(_)) {
            c[10] += 1;
        }
        for i in &b.body {
            let index = match i {
                Instr::Update { .. } => 2,
                Instr::Swap { .. } => 3,
                Instr::Mem { .. } => 4,
                Instr::Call {
                    dir: Dir::Forward, ..
                } => 5,
                Instr::Call {
                    dir: Dir::Backward, ..
                } => 6,
                Instr::Flag {
                    op: FlagOp::Burn | FlagOp::Unburn,
                    ..
                } => 7,
                Instr::Flag {
                    op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                    ..
                } => 8,
                Instr::Flag { .. } => 9,
            };
            c[index] += 1;
        }
    }
    c
}

fn object(c: &[usize; 11]) -> String {
    KEYS.iter()
        .zip(c)
        .map(|(k, n)| format!("{}:{n}", string(k)))
        .collect::<Vec<_>>()
        .join(",")
}

fn chosen(m: &Module, only: Option<usize>) -> Vec<&Proc> {
    let procs = all(m);
    match only {
        Some(k) => vec![procs[k]],
        None => procs,
    }
}

pub(crate) fn stats(
    m: &Module,
    only: Option<usize>,
    opt: bool,
    memory: Option<usize>,
    json: bool,
) -> String {
    let rows = chosen(m, only)
        .into_iter()
        .map(|p| (p.name.as_str(), counts(p)))
        .collect::<Vec<_>>();
    let mut total = [0usize; 11];
    for (_, c) in &rows {
        for (t, n) in total.iter_mut().zip(c) {
            *t += n;
        }
    }
    let memory = memory.map_or_else(|| "null".into(), |n| n.to_string());
    if json {
        let procs = rows
            .iter()
            .map(|(name, c)| format!("{{\"name\":{},{}}}", string(name), object(c)))
            .collect::<Vec<_>>()
            .join(",");
        return format!(
            "{{\"schema\":\"recant.mir.stats.v1\",\"opt\":{opt},\"vars\":{},\"memory\":{memory},\"total\":{{{}}},\"procs\":[{procs}]}}\n",
            m.vars.len(),
            object(&total)
        );
    }
    let mut table = vec![
        std::iter::once("proc".to_string())
            .chain(KEYS.iter().map(|k| k.to_string()))
            .collect::<Vec<_>>(),
    ];
    for (name, c) in &rows {
        table.push(
            std::iter::once(name.to_string())
                .chain(c.iter().map(usize::to_string))
                .collect(),
        );
    }
    if rows.len() > 1 {
        table.push(
            std::iter::once("total".to_string())
                .chain(total.iter().map(usize::to_string))
                .collect(),
        );
    }
    let widths = (0..=KEYS.len())
        .map(|col| table.iter().map(|r| r[col].len()).max().unwrap_or(0))
        .collect::<Vec<_>>();
    let mut out = format!("vars {}  memory {memory}  opt {opt}\n", m.vars.len());
    for row in &table {
        let cells = row
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(col, (cell, w))| {
                if col == 0 {
                    format!("{cell:<w$}")
                } else {
                    format!("{cell:>w$}")
                }
            })
            .collect::<Vec<_>>();
        out += cells.join("  ").trim_end();
        out.push('\n');
    }
    out
}

type Edge<'a> = (&'a str, &'a str, &'static str, usize);

fn edges(m: &Module, only: Option<usize>) -> Vec<Edge<'_>> {
    let procs = all(m);
    let selected = only.map(|k| procs[k].name.as_str());
    let mut edges: Vec<Edge<'_>> = Vec::new();
    for p in &procs {
        for i in p.blocks.iter().flat_map(|b| &b.body) {
            let Instr::Call { dir, proc, .. } = i else {
                continue;
            };
            let to = m.procs[*proc].name.as_str();
            let from = p.name.as_str();
            if selected.is_some_and(|s| s != from && s != to) {
                continue;
            }
            let word = if *dir == Dir::Forward {
                "call"
            } else {
                "uncall"
            };
            match edges
                .iter_mut()
                .find(|e| (e.0, e.1, e.2) == (from, to, word))
            {
                Some(e) => e.3 += 1,
                None => edges.push((from, to, word, 1)),
            }
        }
    }
    edges.sort();
    edges
}

pub(crate) fn callgraph(
    m: &Module,
    only: Option<usize>,
    opt: bool,
    dot: bool,
    json: bool,
) -> String {
    let edges = edges(m, only);
    let nodes = all(m)
        .into_iter()
        .enumerate()
        .filter(|(k, p)| {
            only.is_none_or(|o| o == *k || edges.iter().any(|e| e.0 == p.name || e.1 == p.name))
        })
        .map(|(_, p)| p.name.as_str())
        .collect::<Vec<_>>();
    if json {
        let names = nodes.iter().map(|n| string(n)).collect::<Vec<_>>();
        let edges = edges
            .iter()
            .map(|(from, to, dir, count)| {
                format!(
                    "{{\"from\":{},\"to\":{},\"dir\":\"{dir}\",\"count\":{count}}}",
                    string(from),
                    string(to)
                )
            })
            .collect::<Vec<_>>();
        return format!(
            "{{\"schema\":\"recant.mir.callgraph.v1\",\"opt\":{opt},\"nodes\":[{}],\"edges\":[{}]}}\n",
            names.join(","),
            edges.join(",")
        );
    }
    if dot {
        let mut out = "digraph recant_callgraph {\n  node [shape=box];\n".to_string();
        for n in &nodes {
            out += &format!("  {};\n", quoted(n));
        }
        for (from, to, dir, count) in &edges {
            let label = if *count == 1 {
                dir.to_string()
            } else {
                format!("{dir} x{count}")
            };
            let style = if *dir == "uncall" {
                "style=dashed,"
            } else {
                ""
            };
            out += &format!(
                "  {} -> {} [{style}label={}];\n",
                quoted(from),
                quoted(to),
                quoted(&label)
            );
        }
        out += "}\n";
        return out;
    }
    let mut out = format!("procs {}\n", nodes.join(" "));
    if edges.is_empty() {
        out += "(no calls)\n";
    }
    for (from, to, dir, count) in &edges {
        out += &format!("{from} -> {to} [{dir} x{count}]\n");
    }
    out
}
