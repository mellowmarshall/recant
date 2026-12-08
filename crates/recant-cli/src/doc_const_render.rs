//! Markdown and HTML rendering of `const fn`s, `const assert`s and evaluated
//! constant values for `recant doc`.

use crate::doc::{ConstDoc, ModuleDoc};
use crate::doc_html::html_escape;
use crate::doc_links::{Linker, md_anchor};
use crate::doc_search::{anchors, assert_names};
use std::fmt::Write;

pub(crate) fn shown_value(c: &ConstDoc) -> Option<&str> {
    c.value.as_deref().filter(|value| *value != c.expr)
}

pub(crate) fn value_md(c: &ConstDoc) -> String {
    match shown_value(c) {
        Some(value) => format!("`{}` → `{}`", c.expr, value),
        None => format!("`{}`", c.expr),
    }
}

pub(crate) fn value_html(c: &ConstDoc) -> String {
    let expr = format!("<code>{}</code>", html_escape(&c.expr));
    match shown_value(c) {
        Some(value) => format!(
            "{expr} &rarr; <code class=\"value\">{}</code>",
            html_escape(value)
        ),
        None => expr,
    }
}

pub(crate) fn write_md(o: &mut String, m: &ModuleDoc, lk: &Linker<'_>) {
    if !m.const_fns.is_empty() {
        let _ = writeln!(o, "## Const Functions\n");
        let ids = anchors("constfn", m.const_fns.iter().map(|f| f.name.as_str()));
        for (f, id) in m.const_fns.iter().zip(ids) {
            md_anchor(o, &id);
            let _ = writeln!(o, "### `{}`\n", f.name);
            let _ = writeln!(o, "```recant\n{}\n```\n", f.signature);
            if let Some(d) = &f.doc {
                let _ = writeln!(o, "{}\n", lk.md(d));
            }
            let _ = writeln!(o, "- Line: {}\n", f.line);
        }
    }
    if !m.const_asserts.is_empty() {
        let _ = writeln!(o, "## Compile-Time Assertions\n");
        for a in &m.const_asserts {
            let _ = write!(o, "- line {}: `const assert {}`", a.line, a.expr);
            if let Some(msg) = &a.message {
                let _ = write!(o, " — {msg}");
            }
            if let Some(d) = &a.doc {
                let _ = write!(o, " ({})", lk.md(d).replace('\n', " "));
            }
            o.push('\n');
        }
        o.push('\n');
    }
}

pub(crate) fn write_html(b: &mut String, m: &ModuleDoc, lk: &Linker<'_>) {
    if !m.const_fns.is_empty() {
        let _ = writeln!(b, "<h2>Const Functions</h2>");
        let ids = anchors("constfn", m.const_fns.iter().map(|f| f.name.as_str()));
        for (f, id) in m.const_fns.iter().zip(ids) {
            let _ = writeln!(
                b,
                "<section class=\"card\" id=\"{}\"><h3><code>{}</code></h3>",
                html_escape(&id),
                html_escape(&f.name)
            );
            let _ = writeln!(b, "<pre><code>{}</code></pre>", html_escape(&f.signature));
            if let Some(d) = &f.doc {
                let _ = writeln!(b, "<div class=\"doc\">{}</div>", lk.html(d));
            }
            let _ = writeln!(b, "<p class=\"meta\">line {}</p></section>", f.line);
        }
    }
    if !m.const_asserts.is_empty() {
        let _ = writeln!(b, "<h2>Compile-Time Assertions</h2><ul>");
        let ids = anchors("assert", assert_names(m));
        for (a, id) in m.const_asserts.iter().zip(ids) {
            let _ = write!(
                b,
                "<li id=\"{}\">line {} <code>const assert {}</code>",
                html_escape(&id),
                a.line,
                html_escape(&a.expr)
            );
            if let Some(msg) = &a.message {
                let _ = write!(b, " &mdash; {}", html_escape(msg));
            }
            if let Some(d) = &a.doc {
                let _ = write!(b, "<div class=\"doc\">{}</div>", lk.html(d));
            }
            let _ = writeln!(b, "</li>");
        }
        let _ = writeln!(b, "</ul>");
    }
}
