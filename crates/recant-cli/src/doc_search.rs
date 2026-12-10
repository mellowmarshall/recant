//! Stable item anchors and the offline search index of `recant doc` HTML.

use crate::doc::{DocSet, ModuleDoc};
use crate::doc_links::variant_names;
use crate::doc_render::{mod_file, summary_line};
use recant_syntax::render::string;
use std::borrow::Cow;
use std::collections::HashMap;

const SCRIPT: &str = r#"(function () {
  var items = JSON.parse(document.getElementById("search-index").textContent);
  var input = document.getElementById("search");
  var out = document.getElementById("search-results");
  function search(query) {
    var terms = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (!terms.length) return [];
    var whole = terms.join(" ");
    var hits = items.filter(function (item) {
      var hay = (item.kind + " " + item.name + " " + item.module + " " + item.summary).toLowerCase();
      return terms.every(function (t) { return hay.indexOf(t) >= 0; });
    });
    var rank = function (item) { return item.name.toLowerCase().indexOf(whole) >= 0 ? 0 : 1; };
    return hits.sort(function (a, b) { return rank(a) - rank(b); });
  }
  function render() {
    while (out.firstChild) out.removeChild(out.firstChild);
    search(input.value).slice(0, 100).forEach(function (hit) {
      var li = document.createElement("li");
      var kind = document.createElement("span");
      kind.className = "badge attr";
      kind.textContent = hit.kind;
      var link = document.createElement("a");
      link.setAttribute("href", hit.href);
      link.textContent = hit.name;
      var meta = document.createElement("span");
      meta.className = "meta";
      meta.textContent = " " + hit.module + (hit.summary ? " \u2014 " + hit.summary : "");
      li.appendChild(kind);
      li.appendChild(link);
      li.appendChild(meta);
      out.appendChild(li);
    });
  }
  input.addEventListener("input", render);
  render();
})();"#;

pub(crate) fn anchors<S: AsRef<str>>(
    kind: &str,
    names: impl IntoIterator<Item = S>,
) -> Vec<String> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    names
        .into_iter()
        .map(|name| {
            let base: String = format!("{kind}.{}", name.as_ref().replace("::", "."))
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let count = seen.entry(base.clone()).or_insert(0);
            *count += 1;
            if *count == 1 {
                base
            } else {
                format!("{base}-{count}")
            }
        })
        .collect()
}

pub(crate) fn assert_names(m: &ModuleDoc) -> Vec<String> {
    (1..=m.const_asserts.len()).map(|i| i.to_string()).collect()
}

struct Entry<'a> {
    kind: &'static str,
    name: Cow<'a, str>,
    anchor: Option<String>,
    summary: &'a str,
}

fn named<'a>(name: &'a str, doc: &'a Option<String>) -> (&'a str, Option<&'a str>) {
    (name, doc.as_deref())
}

#[doc = "Adds the `items` of one `kind`, with anchors of one `prefix`, to `out`."]
fn add<'a>(
    out: &mut Vec<Entry<'a>>,
    kind: &'static str,
    prefix: &str,
    items: Vec<(&'a str, Option<&'a str>)>,
) {
    let ids = anchors(prefix, items.iter().map(|(n, _)| *n));
    for ((name, doc), anchor) in items.into_iter().zip(ids) {
        out.push(Entry {
            kind,
            name: Cow::Borrowed(name),
            anchor: Some(anchor),
            summary: summary_line(doc),
        });
    }
}

fn entries<'a>(m: &'a ModuleDoc) -> Vec<Entry<'a>> {
    let mut out = vec![Entry {
        kind: "module",
        name: Cow::Borrowed(&m.path),
        anchor: None,
        summary: summary_line(m.doc.as_deref()),
    }];
    add(
        &mut out,
        "const",
        "const",
        m.consts.iter().map(|c| named(&c.name, &c.doc)).collect(),
    );
    add(
        &mut out,
        "type",
        "type",
        m.aliases.iter().map(|a| named(&a.name, &a.doc)).collect(),
    );
    add(
        &mut out,
        "struct",
        "struct",
        m.structs.iter().map(|s| named(&s.name, &s.doc)).collect(),
    );
    add(
        &mut out,
        "enum",
        "enum",
        m.enums.iter().map(|e| named(&e.name, &e.doc)).collect(),
    );
    let names: Vec<String> = m.enums.iter().flat_map(variant_names).collect();
    let ids = anchors("variant", &names);
    let sigs = m.enums.iter().flat_map(|e| e.variants.iter());
    for ((name, sig), anchor) in names.into_iter().zip(sigs).zip(ids) {
        out.push(Entry {
            kind: "variant",
            name: Cow::Owned(name),
            anchor: Some(anchor),
            summary: sig,
        });
    }
    add(
        &mut out,
        "array",
        "array",
        m.arrays.iter().map(|a| named(&a.name, &a.doc)).collect(),
    );
    add(
        &mut out,
        "global",
        "global",
        m.globals.iter().map(|g| named(&g.name, &g.doc)).collect(),
    );
    add(
        &mut out,
        "const fn",
        "constfn",
        m.const_fns.iter().map(|f| named(&f.name, &f.doc)).collect(),
    );
    add(
        &mut out,
        "fn",
        "fn",
        m.procs.iter().map(|p| named(&p.name, &p.doc)).collect(),
    );
    let ids = anchors("assert", assert_names(m));
    for (a, anchor) in m.const_asserts.iter().zip(ids) {
        out.push(Entry {
            kind: "const assert",
            name: Cow::Borrowed(&a.expr),
            anchor: Some(anchor),
            summary: a
                .message
                .as_deref()
                .unwrap_or_else(|| summary_line(a.doc.as_deref())),
        });
    }
    out
}

fn script_json(set: &DocSet) -> String {
    let mut rows = Vec::new();
    for m in &set.modules {
        let page = mod_file(&m.path, "html");
        for e in entries(m) {
            let href = e
                .anchor
                .map_or_else(|| page.clone(), |id| format!("{page}#{id}"));
            rows.push(format!(
                "{{\"kind\":{},\"name\":{},\"module\":{},\"href\":{},\"summary\":{}}}",
                string(e.kind),
                string(&e.name),
                string(&m.path),
                string(&href),
                string(e.summary)
            ));
        }
    }
    format!("[{}]", rows.join(","))
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub(crate) fn section(set: &DocSet) -> String {
    format!(
        "<h2>Search</h2>\n<input type=\"search\" id=\"search\" placeholder=\"Search modules and items\" \
         aria-label=\"Search documentation\" autocomplete=\"off\">\n<ul id=\"search-results\"></ul>\n\
         <script type=\"application/json\" id=\"search-index\">{}</script>\n<script>\n{SCRIPT}\n</script>\n",
        script_json(set)
    )
}
