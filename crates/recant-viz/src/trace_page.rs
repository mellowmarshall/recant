//! Self-contained, deterministic HTML page builder for `recant-viz --trace`.
//!
//! Renders an interactive forward/backward PISA-T time-travel debugger with
//! zero external URLs or dependencies, using `markup::Doc` and `palette::style()`.

use crate::markup::Doc;
use crate::palette::style;
use crate::trace_assets::{TRACE_CSS, TRACE_JS};
use crate::trace_run::TraceProgram;

/// Render the self-contained time-travel debugger HTML page for `trace`.
pub fn html(trace: &TraceProgram) -> Result<String, String> {
    if trace.frames.is_empty() {
        return Err(format!("{}: trace contains no frames", trace.label));
    }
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
    doc.text_el(
        "title",
        &[],
        &format!("{} — PISA-T time-travel trace", trace.label),
    );
    doc.open("style", &[]);
    doc.raw(&style());
    doc.raw(TRACE_CSS);
    doc.close();
    doc.close();
    doc.nl();
    doc.open("body", &[("class", &"viz")]);
    doc.open("main", &[]);

    doc.text_el(
        "h1",
        &[],
        &format!("{} — PISA-T time-travel debugger", trace.label),
    );
    let lead = format!(
        "Compiled through recant-syntax, recant-mir, and recant-backend; executed forward and backward on recant-emu. Start store: [{}]{}.",
        fmt_store(&trace.start_store),
        match &trace.end_store {
            Some(end) => format!(" → Forward end: [{}]", fmt_store(end)),
            None => String::new(),
        }
    );
    doc.text_el("p", &[("class", &"lead")], &lead);

    // KPI strip.
    doc.open("div", &[("class", &"kpis")]);
    let fwd_val = if trace.truncated_forward {
        format!("{} (cap {})", trace.forward_total, trace.max_steps)
    } else {
        trace.forward_total.to_string()
    };
    let bwd_val = if trace.backward_outcome.is_none() {
        "—".to_string()
    } else if trace.truncated_backward {
        format!("{} (cap {})", trace.backward_total, trace.max_steps)
    } else {
        trace.backward_total.to_string()
    };
    let out_val = match &trace.backward_outcome {
        Some(bwd) => format!("{} / {}", trace.forward_outcome.label(), bwd.label()),
        None => trace.forward_outcome.label(),
    };
    kpi(&mut doc, &fwd_val, "Forward steps (DIR=0)");
    kpi(&mut doc, &bwd_val, "Backward steps (DIR=1)");
    kpi(
        &mut doc,
        &trace.disasm.len().to_string(),
        "PISA-T instructions",
    );
    kpi(&mut doc, &out_val, "Outcome (forward / backward)");
    doc.close();

    // Playback & scrubber controls.
    doc.open("div", &[("class", &"controls")]);
    doc.open("div", &[("class", &"ctrl-row")]);
    doc.text_el("button", &[("id", &"btn-start"), ("class", &"btn")], "|<<");
    doc.text_el(
        "button",
        &[("id", &"btn-prev"), ("class", &"btn")],
        "< Back",
    );
    doc.text_el("button", &[("id", &"btn-play"), ("class", &"btn")], "Play");
    doc.text_el(
        "button",
        &[("id", &"btn-next"), ("class", &"btn")],
        "Step >",
    );
    doc.text_el("button", &[("id", &"btn-end"), ("class", &"btn")], ">>|");
    doc.text_el(
        "button",
        &[("id", &"btn-turn"), ("class", &"btn")],
        "Turnaround",
    );
    doc.text_el(
        "span",
        &[("class", &"store-line")],
        "Keys: ← / → step, Space play, Home/End jump. Click any instruction to jump to its next hit.",
    );
    doc.close();
    let max_idx = trace.frames.len().saturating_sub(1).to_string();
    doc.leaf(
        "input",
        &[
            ("id", &"scrub"),
            ("class", &"scrubber"),
            ("type", &"range"),
            ("min", &"0"),
            ("max", &max_idx),
            ("value", &"0"),
        ],
    );
    doc.close();

    // Live frame status bar.
    doc.open("div", &[("id", &"status-bar"), ("class", &"status-bar")]);
    doc.close();

    // Main workbench: Registers + Memory (left), Disassembly Tape (right).
    doc.open("div", &[("class", &"grid2")]);

    doc.open(
        "div",
        &[("style", &"display:flex;flex-direction:column;gap:10px")],
    );
    doc.open("div", &[("class", &"panel")]);
    doc.open("div", &[("class", &"panel-hd")]);
    doc.text_el(
        "span",
        &[],
        &format!("Active registers ({})", trace.active_regs.len()),
    );
    doc.open("span", &[("id", &"chg-count")]);
    doc.text("0 changed");
    doc.close();
    doc.close();
    doc.open("div", &[("id", &"reg-grid"), ("class", &"reg-grid")]);
    doc.close();
    doc.close();

    doc.open("div", &[("class", &"panel")]);
    doc.open("div", &[("class", &"panel-hd")]);
    doc.text_el("span", &[], "Data memory (non-zero words)");
    doc.close();
    doc.open("div", &[("id", &"mem-wrap")]);
    doc.close();
    doc.close();
    doc.close();

    doc.open("div", &[("class", &"panel")]);
    doc.open("div", &[("class", &"panel-hd")]);
    doc.text_el("span", &[], "PISA-T disassembly tape");
    doc.close();
    doc.open("div", &[("id", &"tape"), ("class", &"tape")]);
    doc.close();
    doc.close();

    doc.close();

    // Collapsible original .rc source.
    doc.open("details", &[("class", &"src-box")]);
    doc.text_el("summary", &[], &format!("Recant source ({})", trace.label));
    doc.text_el("pre", &[("class", &"src-pre")], &trace.source);
    doc.close();

    // Serialized trace JSON (escapes <, >, & so </script> cannot break out).
    let json = encode_trace_json(trace);
    doc.open(
        "script",
        &[("id", &"trace-data"), ("type", &"application/json")],
    );
    doc.raw(&json);
    doc.close();

    doc.close();
    doc.open("script", &[]);
    doc.raw(TRACE_JS);
    doc.close();
    Ok(doc.finish() + "\n")
}

fn kpi(doc: &mut Doc, val: &str, label: &str) {
    doc.open("div", &[("class", &"kpi")]);
    doc.text_el("div", &[("class", &"kpi-v")], val);
    doc.text_el("div", &[("class", &"kpi-l")], label);
    doc.close();
}

fn fmt_store(ws: &[u32]) -> String {
    ws.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

fn encode_trace_json(trace: &TraceProgram) -> String {
    let mut out = String::from("{");
    out.push_str("\"turnaround\":");
    out.push_str(&trace.turnaround_frame.to_string());
    out.push_str(",\"disasm\":[");
    for (i, line) in trace.disasm.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_str(line));
    }
    out.push_str("],\"homes\":[");
    for (i, h) in trace.homes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match h {
            Some(name) => out.push_str(&json_str(name)),
            None => out.push_str("null"),
        }
    }
    out.push_str("],\"frames\":[");
    for (i, f) in trace.frames.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"dirStep\":");
        out.push_str(&f.dir_step.to_string());
        out.push_str(",\"dir\":");
        out.push_str(&json_str(f.dir.key()));
        out.push_str(",\"pc\":");
        out.push_str(&f.pc.to_string());
        out.push_str(",\"execPc\":");
        match f.exec_pc {
            Some(epc) => out.push_str(&epc.to_string()),
            None => out.push_str("null"),
        }
        out.push_str(",\"br\":");
        out.push_str(&f.br.to_string());
        out.push_str(",\"note\":");
        out.push_str(&json_str(&f.note));
        out.push_str(",\"regs\":[");
        for (j, (r, w, ch)) in f.regs.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push('[');
            out.push_str(&r.to_string());
            out.push(',');
            out.push_str(&w.to_string());
            out.push(',');
            out.push_str(&json_str(ch.name()));
            out.push(']');
        }
        out.push_str("],\"mem\":[");
        for (j, (a, w)) in f.mem.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push('[');
            out.push_str(&a.to_string());
            out.push(',');
            out.push_str(&w.to_string());
            out.push(']');
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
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
