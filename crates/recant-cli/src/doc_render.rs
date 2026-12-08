//! Markdown rendering and shared output path helpers for `recant doc`.

use crate::doc::{CostDoc, DocSet, ModuleDoc, ProcDoc};
use crate::doc_html;
use crate::doc_links::{Linker, md_anchor, md_anchors, variant_names};
use crate::doc_search::anchors;
use std::fmt::Write;

pub(crate) fn mod_file(rel_rc: &str, ext: &str) -> String {
    format!(
        "modules/{}.{ext}",
        rel_rc.strip_suffix(".rc").unwrap_or(rel_rc)
    )
}

pub(crate) fn rel_href(from_file: &str, to_file: &str) -> String {
    let from_parts: Vec<&str> = from_file.split('/').collect();
    let from_dir = &from_parts[..from_parts.len().saturating_sub(1)];
    let to_parts: Vec<&str> = to_file.split('/').collect();
    let to_dir = &to_parts[..to_parts.len().saturating_sub(1)];
    let common = from_dir
        .iter()
        .zip(to_dir)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = vec![".."; from_dir.len() - common];
    out.extend_from_slice(&to_parts[common..]);
    out.join("/")
}

fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

pub(crate) fn summary_line(doc: Option<&str>) -> &str {
    doc.and_then(|d| d.lines().find(|l| !l.trim().is_empty()))
        .unwrap_or("")
}

pub(crate) fn render_stdout_md(set: &DocSet) -> String {
    if set.modules.len() == 1 {
        return render_module_md(&set.modules[0], set);
    }
    render_index_md(set)
}

pub(crate) fn render_stdout_html(set: &DocSet) -> String {
    if set.modules.len() == 1 {
        return doc_html::render_module_html(&set.modules[0], set);
    }
    doc_html::render_index_html(set)
}

pub(crate) fn render_index_html(set: &DocSet) -> String {
    doc_html::render_index_html(set)
}

pub(crate) fn render_module_html(m: &ModuleDoc, set: &DocSet) -> String {
    doc_html::render_module_html(m, set)
}

pub(crate) fn render_index_md(set: &DocSet) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Recant Documentation\n");
    let _ = writeln!(o, "Energy parameters: `{}`\n", set.label);
    let _ = writeln!(o, "| Module | Edition | Procedures | Summary |");
    let _ = writeln!(o, "|---|---|---|---|");
    for m in &set.modules {
        let link = mod_file(&m.path, "md");
        let ed = m.edition.as_deref().unwrap_or("-");
        let sum = md_cell(summary_line(m.doc.as_deref()));
        let _ = writeln!(
            o,
            "| [{}]({link}) | {ed} | {} | {sum} |",
            md_cell(&m.path),
            m.procs.len()
        );
    }
    o
}

pub(crate) fn render_module_md(m: &ModuleDoc, set: &DocSet) -> String {
    let lk = Linker::new(set, m);
    let cur = mod_file(&m.path, "md");
    let mut o = String::new();
    let _ = writeln!(o, "[Index]({})\n", rel_href(&cur, "index.md"));
    let _ = writeln!(o, "# {}\n", m.title);
    let _ = writeln!(o, "- Source: `{}`", m.path);
    if let Some(ed) = &m.edition {
        let _ = writeln!(o, "- Edition: `{ed}`");
    }
    o.push('\n');
    if let Some(doc) = &m.doc {
        let _ = writeln!(o, "{}\n", lk.md(doc));
    }
    if !m.imports.is_empty() {
        let _ = writeln!(o, "## Imports\n");
        for imp in &m.imports {
            match &imp.target {
                Some(t) => {
                    let href = rel_href(&cur, &mod_file(t, "md"));
                    let _ = writeln!(o, "- [{}]({href})", imp.label());
                }
                None => {
                    let _ = writeln!(o, "- `{}`", imp.label());
                }
            }
        }
        o.push('\n');
    }
    if !m.aliases.is_empty() {
        let _ = writeln!(o, "## Type aliases\n");
        let names: Vec<&str> = m.aliases.iter().map(|a| a.name.as_str()).collect();
        md_anchors(&mut o, "type", &names);
        for a in &m.aliases {
            let _ = writeln!(o, "- `type {} = {}`", a.name, a.expr);
        }
        o.push('\n');
    }
    if !m.consts.is_empty() {
        let _ = writeln!(o, "## Constants\n");
        let names: Vec<&str> = m.consts.iter().map(|c| c.name.as_str()).collect();
        md_anchors(&mut o, "const", &names);
        let _ = writeln!(o, "| Name | Value | Docs |");
        let _ = writeln!(o, "|---|---|---|");
        for c in &m.consts {
            let _ = writeln!(
                o,
                "| `{}` | {} | {} |",
                c.name,
                md_cell(&crate::doc_const_render::value_md(c)),
                md_cell(&lk.md(c.doc.as_deref().unwrap_or("")))
            );
        }
        o.push('\n');
    }
    if !m.structs.is_empty() {
        let _ = writeln!(o, "## Structs\n");
        let ids = anchors("struct", m.structs.iter().map(|s| s.name.as_str()));
        for (s, id) in m.structs.iter().zip(ids) {
            md_anchor(&mut o, &id);
            let _ = writeln!(o, "### `{}`\n", s.signature);
            if let Some(d) = &s.doc {
                let _ = writeln!(o, "{}\n", lk.md(d));
            }
            let _ = writeln!(o, "| Field | Type | Secrecy |");
            let _ = writeln!(o, "|---|---|---|");
            for f in &s.fields {
                let sec = if f.secret { "`secret`" } else { "public" };
                let _ = writeln!(o, "| `{}` | `{}` | {sec} |", f.name, f.ty);
            }
            o.push('\n');
        }
    }
    if !m.enums.is_empty() {
        let _ = writeln!(o, "## Enums\n");
        let ids = anchors("enum", m.enums.iter().map(|e| e.name.as_str()));
        for (e, id) in m.enums.iter().zip(ids) {
            md_anchor(&mut o, &id);
            let _ = writeln!(o, "### `{}`\n", e.signature);
            if let Some(d) = &e.doc {
                let _ = writeln!(o, "{}\n", lk.md(d));
            }
            md_anchors(&mut o, "variant", &variant_names(e));
            for variant in &e.variants {
                let _ = writeln!(o, "- `{variant}`");
            }
            o.push('\n');
        }
    }
    if !m.arrays.is_empty() {
        let _ = writeln!(o, "## Arrays\n");
        let names: Vec<&str> = m.arrays.iter().map(|a| a.name.as_str()).collect();
        md_anchors(&mut o, "array", &names);
        let _ = writeln!(o, "| Name | Type | Secrecy | Docs |");
        let _ = writeln!(o, "|---|---|---|---|");
        for a in &m.arrays {
            let sec = if a.secret { "`secret`" } else { "public" };
            let _ = writeln!(
                o,
                "| `{}` | `{}` | {sec} | {} |",
                a.name,
                a.ty,
                md_cell(&lk.md(a.doc.as_deref().unwrap_or("")))
            );
        }
        o.push('\n');
    }
    if !m.globals.is_empty() {
        let _ = writeln!(o, "## Globals\n");
        let names: Vec<&str> = m.globals.iter().map(|g| g.name.as_str()).collect();
        md_anchors(&mut o, "global", &names);
        let _ = writeln!(o, "| Name | Type | Secrecy | Docs |");
        let _ = writeln!(o, "|---|---|---|---|");
        for g in &m.globals {
            let sec = if g.secret { "`secret`" } else { "public" };
            let _ = writeln!(
                o,
                "| `{}` | `{}` | {sec} | {} |",
                g.name,
                g.ty,
                md_cell(&lk.md(g.doc.as_deref().unwrap_or("")))
            );
        }
        o.push('\n');
    }
    crate::doc_const_render::write_md(&mut o, m, &lk);
    if !m.procs.is_empty() {
        let _ = writeln!(o, "## Procedures\n");
        let ids = anchors("fn", m.procs.iter().map(|p| p.name.as_str()));
        for (p, id) in m.procs.iter().zip(ids) {
            md_anchor(&mut o, &id);
            write_proc_md(&mut o, p, &lk);
        }
    }
    o
}

fn write_proc_md(o: &mut String, p: &ProcDoc, lk: &Linker<'_>) {
    let _ = writeln!(o, "### `{}`\n", p.name);
    let _ = writeln!(o, "```recant\n{}\n```\n", p.signature);
    if let Some(d) = &p.doc {
        let _ = writeln!(o, "{}\n", lk.md(d));
    }
    if !p.params.is_empty() {
        let _ = writeln!(o, "**Parameters:**\n");
        for pa in &p.params {
            let sec = if pa.secret { " (`secret`)" } else { "" };
            let _ = writeln!(o, "- `{}`: `{}`{sec}", pa.name, pa.ty);
        }
        o.push('\n');
    }
    if !p.deny.is_empty() || !p.budgets.is_empty() {
        let _ = writeln!(o, "**Attributes:**\n");
        for d in &p.deny {
            let _ = writeln!(o, "- `#[deny({d})]`");
        }
        if !p.budgets.is_empty() {
            let parts: Vec<String> = p
                .budgets
                .iter()
                .map(|b| format!("{} <= {}", b.class, b.limit))
                .collect();
            let _ = writeln!(o, "- `#[budget({})]`", parts.join(", "));
        }
        o.push('\n');
    }
    if !p.requires.is_empty() || !p.ensures.is_empty() || !p.loops.is_empty() {
        let _ = writeln!(o, "**Contracts:**\n");
        for r in &p.requires {
            let _ = writeln!(o, "- `requires {r}`");
        }
        for e in &p.ensures {
            let _ = writeln!(o, "- `ensures {e}`");
        }
        for l in &p.loops {
            for inv in &l.invariants {
                let _ = writeln!(o, "- line {} `invariant {inv}`", l.line);
            }
            if let Some(dec) = &l.decreases {
                let _ = writeln!(o, "- line {} `decreases {dec}`", l.line);
            }
        }
        o.push('\n');
    }
    if let Some(c) = &p.cost {
        let _ = writeln!(o, "**Energy Bounds (`recant-mir::cost`):**\n");
        match c {
            CostDoc::Bounded {
                tier,
                events,
                aj_lo,
                aj_hi,
                label,
            } => {
                let _ = writeln!(
                    o,
                    "Static tier (forward-count reference): {}\n",
                    tier.unwrap_or("undefined")
                );
                let _ = writeln!(
                    o,
                    "| data | erased_bits | fanouts | parks | memory | control |"
                );
                let _ = writeln!(o, "|---|---|---|---|---|---|");
                let _ = writeln!(
                    o,
                    "| {} | {} | {} | {} | {} | {} |\n",
                    events[0], events[1], events[2], events[3], events[4], events[5]
                );
                let _ = writeln!(
                    o,
                    "- Energy upper bound: `{aj_lo:.3e} .. {aj_hi:.3e}` aJ ({label})\n"
                );
            }
            CostDoc::Unbounded { reason } => {
                let _ = writeln!(o, "- Unbounded: {reason}\n");
            }
        }
    }
}
