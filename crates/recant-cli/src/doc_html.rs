//! Self-contained static HTML rendering for `recant doc`.

use crate::doc::{CostDoc, DocSet, ModuleDoc, ProcDoc};
use crate::doc_links::{Linker, variant_names};
use crate::doc_render::{mod_file, rel_href, summary_line};
use crate::doc_search::anchors;
use recant_mir::cost::CLASSES;
use std::fmt::Write;

const CSS: &str = "body{font-family:system-ui,-apple-system,sans-serif;max-width:960px;margin:2rem auto;padding:0 1.25rem;color:#1b1f23;line-height:1.55}
a{color:#0969da;text-decoration:none}a:hover{text-decoration:underline}
nav{margin-bottom:1rem;font-size:.9rem}
h1,h2,h3{margin-top:1.5rem;border-bottom:1px solid #e1e4e8;padding-bottom:.25rem}
h3{border-bottom:none}
code,pre{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.9em}
pre{background:#f6f8fa;padding:.75rem 1rem;border-radius:6px;overflow-x:auto;border:1px solid #e1e4e8}
table{border-collapse:collapse;width:100%;margin:.75rem 0}
th,td{border:1px solid #d0d7de;padding:.4rem .6rem;text-align:left;vertical-align:top}
th{background:#f6f8fa}
.badge{display:inline-block;padding:.1rem .45rem;border-radius:4px;font-size:.8em;font-weight:600;margin-right:.3rem}
.secret{background:#ffebe9;color:#cf222e;border:1px solid #ff8182}
.attr{background:#ddf4ff;color:#0969da;border:1px solid #54aeff}
.unbounded{background:#fff8c5;color:#9a6700;border:1px solid #d4a72c}
.meta{color:#57606a;font-size:.9rem}
.card{border:1px solid #d0d7de;border-radius:6px;padding:.75rem 1rem;margin:1rem 0}
.doc{white-space:pre-wrap;margin:.5rem 0}";

pub(crate) fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

fn html_page(title: &str, nav: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
         <title>{}</title>\n<style>{CSS}</style>\n</head>\n<body>\n{nav}{body}</body>\n</html>\n",
        html_escape(title)
    )
}

pub(crate) fn render_index_html(set: &DocSet) -> String {
    let mut b = String::new();
    let _ = writeln!(b, "<h1>Recant Documentation</h1>");
    let _ = writeln!(
        b,
        "<p class=\"meta\">Energy parameters: <code>{}</code></p>",
        html_escape(&set.label)
    );
    let _ = writeln!(
        b,
        "<table><thead><tr><th>Module</th><th>Edition</th><th>Procedures</th><th>Summary</th></tr></thead><tbody>"
    );
    for m in &set.modules {
        let href = mod_file(&m.path, "html");
        let ed = m.edition.as_deref().unwrap_or("-");
        let sum = summary_line(m.doc.as_deref());
        let _ = writeln!(
            b,
            "<tr><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(&href),
            html_escape(&m.path),
            html_escape(ed),
            m.procs.len(),
            html_escape(sum)
        );
    }
    let _ = writeln!(b, "</tbody></table>");
    b.push_str(&crate::doc_search::section(set));
    html_page("Recant Documentation", "", &b)
}

pub(crate) fn render_module_html(m: &ModuleDoc, set: &DocSet) -> String {
    let lk = Linker::new(set, m);
    let cur = mod_file(&m.path, "html");
    let nav = format!(
        "<nav><a href=\"{}\">&larr; Index</a></nav>\n",
        html_escape(&rel_href(&cur, "index.html"))
    );
    let mut b = String::new();
    let _ = writeln!(b, "<h1>{}</h1>", html_escape(&m.title));
    let _ = write!(
        b,
        "<p class=\"meta\">Source: <code>{}</code>",
        html_escape(&m.path)
    );
    if let Some(ed) = &m.edition {
        let _ = write!(
            b,
            " <span class=\"badge attr\">edition {}</span>",
            html_escape(ed)
        );
    }
    let _ = writeln!(b, "</p>");
    if let Some(doc) = &m.doc {
        let _ = writeln!(b, "<div class=\"doc\">{}</div>", lk.html(doc));
    }
    if !m.imports.is_empty() {
        let _ = writeln!(b, "<h2>Imports</h2><ul>");
        for imp in &m.imports {
            match &imp.target {
                Some(t) => {
                    let href = rel_href(&cur, &mod_file(t, "html"));
                    let _ = writeln!(
                        b,
                        "<li><a href=\"{}\"><code>{}</code></a></li>",
                        html_escape(&href),
                        html_escape(&imp.label())
                    );
                }
                None => {
                    let _ = writeln!(b, "<li><code>{}</code></li>", html_escape(&imp.label()));
                }
            }
        }
        let _ = writeln!(b, "</ul>");
    }
    if !m.aliases.is_empty() {
        let _ = writeln!(b, "<h2>Type aliases</h2>");
        let ids = anchors("type", m.aliases.iter().map(|a| a.name.as_str()));
        for (a, id) in m.aliases.iter().zip(ids) {
            let _ = writeln!(
                b,
                "<pre id=\"{}\">type {} = {}</pre>",
                html_escape(&id),
                html_escape(&a.name),
                html_escape(&a.expr)
            );
        }
    }
    write_decls_html(&mut b, m, &lk);
    crate::doc_const_render::write_html(&mut b, m, &lk);
    if !m.procs.is_empty() {
        let _ = writeln!(b, "<h2>Procedures</h2>");
        let ids = anchors("fn", m.procs.iter().map(|p| p.name.as_str()));
        for (p, id) in m.procs.iter().zip(ids) {
            write_proc_html(&mut b, p, &id, &lk);
        }
    }
    html_page(&format!("{} — Recant Docs", m.title), &nav, &b)
}

fn write_decls_html(b: &mut String, m: &ModuleDoc, lk: &Linker<'_>) {
    let sec_badge = |s: bool| {
        if s {
            "<span class=\"badge secret\">secret</span>"
        } else {
            "public"
        }
    };
    if !m.consts.is_empty() {
        let _ = writeln!(
            b,
            "<h2>Constants</h2><table><thead><tr><th>Name</th><th>Value</th><th>Docs</th></tr></thead><tbody>"
        );
        let ids = anchors("const", m.consts.iter().map(|c| c.name.as_str()));
        for (c, id) in m.consts.iter().zip(ids) {
            let _ = writeln!(
                b,
                "<tr id=\"{}\"><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                html_escape(&id),
                html_escape(&c.name),
                crate::doc_const_render::value_html(c),
                lk.html(c.doc.as_deref().unwrap_or(""))
            );
        }
        let _ = writeln!(b, "</tbody></table>");
    }
    if !m.structs.is_empty() {
        let _ = writeln!(b, "<h2>Structs</h2>");
        let ids = anchors("struct", m.structs.iter().map(|s| s.name.as_str()));
        for (s, id) in m.structs.iter().zip(ids) {
            let _ = writeln!(
                b,
                "<h3 id=\"{}\"><code>{}</code></h3>",
                html_escape(&id),
                html_escape(&s.signature)
            );
            if let Some(d) = &s.doc {
                let _ = writeln!(b, "<div class=\"doc\">{}</div>", lk.html(d));
            }
            let _ = writeln!(
                b,
                "<table><thead><tr><th>Field</th><th>Type</th><th>Secrecy</th></tr></thead><tbody>"
            );
            for f in &s.fields {
                let _ = writeln!(
                    b,
                    "<tr><td><code>{}</code></td><td><code>{}</code></td><td>{}</td></tr>",
                    html_escape(&f.name),
                    html_escape(&f.ty),
                    sec_badge(f.secret)
                );
            }
            let _ = writeln!(b, "</tbody></table>");
        }
    }
    if !m.enums.is_empty() {
        let _ = writeln!(b, "<h2>Enums</h2>");
        let ids = anchors("enum", m.enums.iter().map(|e| e.name.as_str()));
        for (e, id) in m.enums.iter().zip(ids) {
            let _ = writeln!(
                b,
                "<h3 id=\"{}\"><code>{}</code></h3>",
                html_escape(&id),
                html_escape(&e.signature)
            );
            if let Some(d) = &e.doc {
                let _ = writeln!(b, "<div class=\"doc\">{}</div>", lk.html(d));
            }
            let _ = writeln!(b, "<ul>");
            let ids = anchors("variant", variant_names(e));
            for (variant, id) in e.variants.iter().zip(ids) {
                let _ = writeln!(
                    b,
                    "<li id=\"{}\"><code>{}</code></li>",
                    html_escape(&id),
                    html_escape(variant)
                );
            }
            let _ = writeln!(b, "</ul>");
        }
    }
    if !m.arrays.is_empty() {
        let _ = writeln!(
            b,
            "<h2>Arrays</h2><table><thead><tr><th>Name</th><th>Type</th><th>Secrecy</th><th>Docs</th></tr></thead><tbody>"
        );
        let ids = anchors("array", m.arrays.iter().map(|a| a.name.as_str()));
        for (a, id) in m.arrays.iter().zip(ids) {
            let ty = a.ty.clone();
            let _ = writeln!(
                b,
                "<tr id=\"{}\"><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                html_escape(&id),
                html_escape(&a.name),
                html_escape(&ty),
                sec_badge(a.secret),
                lk.html(a.doc.as_deref().unwrap_or(""))
            );
        }
        let _ = writeln!(b, "</tbody></table>");
    }
    if !m.globals.is_empty() {
        let _ = writeln!(
            b,
            "<h2>Globals</h2><table><thead><tr><th>Name</th><th>Type</th><th>Secrecy</th><th>Docs</th></tr></thead><tbody>"
        );
        let ids = anchors("global", m.globals.iter().map(|g| g.name.as_str()));
        for (g, id) in m.globals.iter().zip(ids) {
            let _ = writeln!(
                b,
                "<tr id=\"{}\"><td><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                html_escape(&id),
                html_escape(&g.name),
                html_escape(&g.ty),
                sec_badge(g.secret),
                lk.html(g.doc.as_deref().unwrap_or(""))
            );
        }
        let _ = writeln!(b, "</tbody></table>");
    }
}

fn write_proc_html(b: &mut String, p: &ProcDoc, id: &str, lk: &Linker<'_>) {
    let _ = writeln!(
        b,
        "<section class=\"card\" id=\"{}\"><h3><code>{}</code></h3>",
        html_escape(id),
        html_escape(&p.name)
    );
    let _ = writeln!(b, "<pre><code>{}</code></pre>", html_escape(&p.signature));
    if let Some(d) = &p.doc {
        let _ = writeln!(b, "<div class=\"doc\">{}</div>", lk.html(d));
    }
    if !p.deny.is_empty() || !p.budgets.is_empty() {
        let _ = write!(b, "<p>");
        for d in &p.deny {
            let _ = write!(
                b,
                "<span class=\"badge attr\">#[deny({})]</span>",
                html_escape(d)
            );
        }
        if !p.budgets.is_empty() {
            let parts: Vec<String> = p
                .budgets
                .iter()
                .map(|x| format!("{} <= {}", x.class, x.limit))
                .collect();
            let _ = write!(
                b,
                "<span class=\"badge attr\">#[budget({})]</span>",
                html_escape(&parts.join(", "))
            );
        }
        let _ = writeln!(b, "</p>");
    }
    if !p.params.is_empty() {
        let _ = writeln!(b, "<ul>");
        for pa in &p.params {
            let badge = if pa.secret {
                " <span class=\"badge secret\">secret</span>"
            } else {
                ""
            };
            let _ = writeln!(
                b,
                "<li><code>{}</code>: <code>{}</code>{badge}</li>",
                html_escape(&pa.name),
                html_escape(&pa.ty)
            );
        }
        let _ = writeln!(b, "</ul>");
    }
    if !p.requires.is_empty() || !p.ensures.is_empty() || !p.loops.is_empty() {
        let _ = writeln!(b, "<h4>Contracts</h4><ul>");
        for r in &p.requires {
            let _ = writeln!(b, "<li><code>requires {}</code></li>", html_escape(r));
        }
        for e in &p.ensures {
            let _ = writeln!(b, "<li><code>ensures {}</code></li>", html_escape(e));
        }
        for l in &p.loops {
            for inv in &l.invariants {
                let _ = writeln!(
                    b,
                    "<li>line {} <code>invariant {}</code></li>",
                    l.line,
                    html_escape(inv)
                );
            }
            if let Some(dec) = &l.decreases {
                let _ = writeln!(
                    b,
                    "<li>line {} <code>decreases {}</code></li>",
                    l.line,
                    html_escape(dec)
                );
            }
        }
        let _ = writeln!(b, "</ul>");
    }
    if let Some(c) = &p.cost {
        let _ = writeln!(b, "<h4>Static Energy Bounds</h4>");
        match c {
            CostDoc::Bounded {
                tier,
                events,
                aj_lo,
                aj_hi,
                label,
            } => {
                let _ = writeln!(
                    b,
                    "<p>Static tier (forward-count reference): {}</p>",
                    tier.unwrap_or("undefined")
                );
                let _ = write!(b, "<table><thead><tr>");
                for cls in CLASSES {
                    let _ = write!(b, "<th>{cls}</th>");
                }
                let _ = write!(b, "</tr></thead><tbody><tr>");
                for n in events {
                    let _ = write!(b, "<td>{n}</td>");
                }
                let _ = writeln!(b, "</tr></tbody></table>");
                let _ = writeln!(
                    b,
                    "<p class=\"meta\">Energy upper bound: <code>{aj_lo:.3e} .. {aj_hi:.3e}</code> aJ ({})</p>",
                    html_escape(label)
                );
            }
            CostDoc::Unbounded { reason } => {
                let _ = writeln!(
                    b,
                    "<p><span class=\"badge unbounded\">unbounded</span> {}</p>",
                    html_escape(reason)
                );
            }
        }
    }
    let _ = writeln!(b, "</section>");
}
