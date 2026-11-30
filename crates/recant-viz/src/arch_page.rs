//! Self-contained, deterministic interactive HTML pages for `recant-viz --arch`.
//!
//! Renders the workspace crate DAG plus expandable per-crate internal module
//! sub-DAGs with zero external URLs or dependencies. Every metric is labeled
//! explicitly (no unlabeled progress bars).

use std::collections::BTreeMap;

use crate::arch_assets::{INTERACT_JS, PAGE_CSS};
use crate::arch_layout::DagLayout;
use crate::arch_scan::{Band, CrateArch, WorkspaceArch};
use crate::arch_view::{
    ARCH_SVG_CSS, crate_layout, format_loc, render_embedded_svg, workspace_layout,
};
use crate::markup::Doc;
use crate::palette::style;

/// Render the full workspace architecture HTML page (workspace crate DAG +
/// expandable per-crate internal module sub-DAGs).
pub fn html(arch: &WorkspaceArch) -> Result<String, String> {
    let ws_laid = workspace_layout(arch)?;
    let levels: BTreeMap<&str, usize> = ws_laid
        .boxes
        .iter()
        .map(|b| (b.node.id.as_str(), b.level))
        .collect();
    let users = reverse_deps(arch);

    let mut doc = start_doc(&format!("{} architecture DAG", arch.workspace_name));
    doc.text_el(
        "h1",
        &[],
        &format!("{} code architecture DAG", arch.workspace_name),
    );
    doc.text_el(
        "p",
        &[("class", &"lead")],
        "Scanned directly from Cargo.toml manifests and Rust src/ module references by recant-viz --arch.",
    );

    doc.open("div", &[("class", &"kpis")]);
    kpi(&mut doc, &arch.crates.len().to_string(), "Workspace crates");
    kpi(&mut doc, &arch.total_files.to_string(), "Rust source files");
    kpi(&mut doc, &format_loc(arch.total_loc), "Source code lines");
    kpi(
        &mut doc,
        &format!("{} / {}", ws_laid.reduced_edges, ws_laid.forward_edges),
        "Reduced / direct crate edges",
    );
    doc.close();

    doc.open("div", &[("class", &"toolbar")]);
    doc.open("div", &[("class", &"grp"), ("id", &"band-bar")]);
    doc.text_el(
        "button",
        &[("class", &"btn on"), ("data-band", &"all")],
        "All layers",
    );
    for band in Band::ALL {
        doc.open("button", &[("class", &"btn"), ("data-band", &band.key())]);
        let st = format!("background:var(--s{})", band.slot());
        doc.open("span", &[("class", &"dot"), ("style", &st)]);
        doc.close();
        doc.text(band.label());
        doc.close();
    }
    doc.close();
    doc.open("div", &[("class", &"grp")]);
    doc.leaf(
        "input",
        &[
            ("id", &"arch-search"),
            ("class", &"search"),
            ("type", &"search"),
            ("placeholder", &"Filter crates or modules…"),
        ],
    );
    doc.text_el(
        "button",
        &[("id", &"toggle-red"), ("class", &"btn on")],
        "Transitive reduction",
    );
    doc.text_el(
        "button",
        &[("id", &"toggle-expand"), ("class", &"btn")],
        "Expand all crates",
    );
    doc.close();
    doc.close();

    doc.open("div", &[("class", &"panel")]);
    draw_legend(&mut doc, false);
    doc.raw(&render_embedded_svg(
        &ws_laid,
        "arch-workspace",
        &arch.workspace_name,
        false,
    ));
    doc.close();

    doc.open("div", &[("class", &"inspector"), ("id", &"inspector")]);
    doc.close();

    doc.text_el(
        "h2",
        &[],
        "Per-crate internal module sub-DAGs (expand any crate to inspect)",
    );
    for c in &arch.crates {
        if c.modules.is_empty() {
            continue;
        }
        let sub_laid = crate_layout(c)?;
        let lvl = levels.get(c.name.as_str()).copied().unwrap_or(0);
        append_crate_section(&mut doc, arch, c, &sub_laid, lvl, false);
    }

    let meta_json = build_meta_json(arch, &levels, &users);
    doc.open(
        "script",
        &[("id", &"arch-meta"), ("type", &"application/json")],
    );
    doc.raw(&meta_json);
    doc.close();

    finish_doc(doc)
}

/// Render a focused single-crate HTML page (`recant-viz --arch --crate NAME`).
pub fn crate_html(arch: &WorkspaceArch, crate_name: &str) -> Result<String, String> {
    let c = arch
        .crates
        .iter()
        .find(|k| k.name == crate_name)
        .ok_or_else(|| format!("unknown workspace crate: {crate_name}"))?;
    let ws_laid = workspace_layout(arch)?;
    let lvl = ws_laid
        .boxes
        .iter()
        .find(|b| b.node.id == c.name)
        .map(|b| b.level)
        .unwrap_or(0);
    let sub_laid = crate_layout(c)?;

    let mut doc = start_doc(&format!("{} module sub-DAG", c.name));
    doc.text_el("h1", &[], &format!("{} internal module sub-DAG", c.name));
    doc.text_el("p", &[("class", &"lead")], &c.description);

    doc.open("div", &[("class", &"kpis")]);
    kpi(&mut doc, &format!("L{lvl}"), "Workspace level");
    kpi(&mut doc, &c.files.to_string(), "Rust source files");
    kpi(
        &mut doc,
        &format!(
            "{} ({:.1}%)",
            format_loc(c.loc),
            share_pct(c.loc, arch.total_loc)
        ),
        "Code lines (share of workspace)",
    );
    kpi(
        &mut doc,
        &format!(
            "{} / {} (+{} back)",
            sub_laid.reduced_edges, sub_laid.forward_edges, sub_laid.back_edges
        ),
        "Reduced / forward (+feedback) edges",
    );
    doc.close();

    doc.open("div", &[("class", &"toolbar")]);
    doc.open("div", &[("class", &"grp")]);
    doc.text_el(
        "button",
        &[("id", &"toggle-red"), ("class", &"btn on")],
        "Transitive reduction",
    );
    doc.close();
    doc.close();

    append_crate_section(&mut doc, arch, c, &sub_laid, lvl, true);
    finish_doc(doc)
}

fn append_crate_section(
    doc: &mut Doc,
    arch: &WorkspaceArch,
    c: &CrateArch,
    laid: &DagLayout,
    lvl: usize,
    open_by_default: bool,
) {
    let sec_id = format!("crate-{}", c.name);
    let mut search_parts = vec![c.name.clone(), c.description.clone()];
    for m in &c.modules {
        search_parts.push(m.name.clone());
        search_parts.extend(m.members.iter().cloned());
    }
    let search_hay = search_parts.join(" ");
    if open_by_default {
        doc.open(
            "details",
            &[
                ("class", &"crate-sec"),
                ("id", &sec_id),
                ("data-search", &search_hay),
                ("open", &"open"),
            ],
        );
    } else {
        doc.open(
            "details",
            &[
                ("class", &"crate-sec"),
                ("id", &sec_id),
                ("data-search", &search_hay),
            ],
        );
    }
    doc.open("summary", &[]);
    let st = format!("background:var(--s{})", c.band.slot());
    doc.open("span", &[("class", &"dot"), ("style", &st)]);
    doc.close();
    doc.text(&c.name);
    doc.text_el("span", &[("class", &"pill")], &format!("L{lvl}"));
    if c.clustered {
        doc.text_el(
            "span",
            &[("class", &"pill")],
            &format!(
                "{} mods -> {} clusters",
                c.raw_module_count,
                c.modules.len()
            ),
        );
    } else {
        doc.text_el(
            "span",
            &[("class", &"pill")],
            &format!("{} modules", c.modules.len()),
        );
    }
    if laid.back_edges > 0 {
        doc.text_el(
            "span",
            &[("class", &"pill")],
            &format!("{} feedback edges", laid.back_edges),
        );
    }
    let meta = format!(
        "{} files · {} LOC ({:.1}% of workspace)",
        c.files,
        format_loc(c.loc),
        share_pct(c.loc, arch.total_loc)
    );
    doc.text_el("span", &[("class", &"crate-meta")], &meta);
    doc.close();

    doc.open("div", &[("class", &"panel"), ("style", &"margin-top:8px")]);
    draw_legend(doc, laid.back_edges > 0);
    doc.raw(&render_embedded_svg(
        laid,
        "arch-crate",
        &c.name,
        c.clustered,
    ));
    doc.close();

    doc.open("table", &[("class", &"mod-table")]);
    doc.open("thead", &[]);
    doc.open("tr", &[]);
    for h in ["Module / Cluster", "Files", "LOC", "Depends on", "Members"] {
        doc.text_el("th", &[], h);
    }
    doc.close();
    doc.close();
    doc.open("tbody", &[]);
    for m in &c.modules {
        doc.open("tr", &[]);
        doc.text_el("td", &[("class", &"mono")], &m.name);
        doc.text_el("td", &[("class", &"mono")], &m.files.to_string());
        doc.text_el("td", &[("class", &"mono")], &m.loc.to_string());
        let deps = if m.deps.is_empty() {
            "—".to_string()
        } else {
            m.deps.join(", ")
        };
        doc.text_el("td", &[("class", &"mono")], &deps);
        let members = if m.members.len() > 8 {
            format!(
                "{}, … (+{} more)",
                m.members[..8].join(", "),
                m.members.len() - 8
            )
        } else {
            m.members.join(", ")
        };
        doc.text_el("td", &[("class", &"mono")], &members);
        doc.close();
    }
    doc.close();
    doc.close();
    doc.close();
}

fn start_doc(title: &str) -> Doc {
    let mut doc = Doc::new();
    doc.raw("<!DOCTYPE html>\n");
    doc.open("html", &[("lang", &"en")]);
    doc.open("head", &[]);
    doc.leaf("meta", &[("charset", &"utf-8")]);
    doc.leaf(
        "meta",
        &[
            ("name", &"viewport"),
            ("content", &"width=device-width, initial-scale=1"),
        ],
    );
    doc.text_el("title", &[], title);
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(ARCH_SVG_CSS);
    doc.raw(PAGE_CSS);
    doc.close();
    doc.close();
    doc.nl();
    doc.open("body", &[("class", &"viz")]);
    doc.open("main", &[]);
    doc
}

fn finish_doc(mut doc: Doc) -> Result<String, String> {
    doc.close();
    doc.open("script", &[]);
    doc.raw(INTERACT_JS);
    doc.close();
    Ok(doc.finish() + "\n")
}

fn kpi(doc: &mut Doc, val: &str, label: &str) {
    doc.open("div", &[("class", &"kpi")]);
    doc.text_el("div", &[("class", &"kpi-v")], val);
    doc.text_el("div", &[("class", &"kpi-l")], label);
    doc.close();
}

fn draw_legend(doc: &mut Doc, has_back: bool) {
    doc.open("div", &[("class", &"hint")]);
    doc.text_el(
        "span",
        &[],
        "Hover to preview or click any box to lock its dependency cone.",
    );
    doc.open("span", &[("class", &"leg")]);
    legend_item(doc, "background:var(--s0)", "Upstream dep", false);
    legend_item(doc, "background:var(--s1)", "Downstream user", false);
    legend_item(doc, "background:var(--axis)", "Forward edge", false);
    if has_back {
        legend_item(doc, "", "Feedback cycle", true);
    }
    doc.close();
    doc.close();
}

fn legend_item(doc: &mut Doc, style_attr: &str, label: &str, dashed: bool) {
    doc.open("span", &[]);
    if dashed {
        doc.open("span", &[("class", &"sw dash")]);
        doc.close();
    } else {
        doc.open("span", &[("class", &"sw"), ("style", &style_attr)]);
        doc.close();
    }
    doc.text(label);
    doc.close();
}

fn reverse_deps(arch: &WorkspaceArch) -> BTreeMap<&str, Vec<&str>> {
    let mut map: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for c in &arch.crates {
        for dep in &c.deps {
            map.entry(dep.as_str()).or_default().push(c.name.as_str());
        }
    }
    for v in map.values_mut() {
        v.sort();
    }
    map
}

fn share_pct(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        (part as f64 / total as f64) * 100.0
    }
}

fn build_meta_json(
    arch: &WorkspaceArch,
    levels: &BTreeMap<&str, usize>,
    users: &BTreeMap<&str, Vec<&str>>,
) -> String {
    let mut out = String::from("{");
    for (i, c) in arch.crates.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let lvl = levels.get(c.name.as_str()).copied().unwrap_or(0);
        let share = format!("{:.1}", share_pct(c.loc, arch.total_loc));
        let u = users.get(c.name.as_str()).map(Vec::as_slice).unwrap_or(&[]);
        let mod_names: Vec<String> = c
            .modules
            .iter()
            .map(|m| {
                if m.members.len() > 1 {
                    format!("{}({})", m.name, m.members.len())
                } else {
                    m.name.clone()
                }
            })
            .collect();
        out.push_str(&format!(
            "{}: {{\"level\":{},\"slot\":{},\"files\":{},\"loc\":{},\"share\":{},\"desc\":{},\"deps\":{},\"users\":{},\"rawMods\":{},\"shownMods\":{},\"clustered\":{},\"hasSub\":{},\"modNames\":{}}}",
            json_str(&c.name),
            lvl,
            c.band.slot(),
            c.files,
            c.loc,
            json_str(&share),
            json_str(&c.description),
            json_arr(&c.deps),
            json_arr_refs(u),
            c.raw_module_count,
            c.modules.len(),
            c.clustered,
            !c.modules.is_empty(),
            json_arr(&mod_names),
        ));
    }
    out.push('}');
    out
}

fn json_arr(items: &[String]) -> String {
    let mut s = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&json_str(item));
    }
    s.push(']');
    s
}

fn json_arr_refs(items: &[&str]) -> String {
    let mut s = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&json_str(item));
    }
    s.push(']');
    s
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
