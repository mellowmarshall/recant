use recant_mir::spatial::{ChannelId, ChannelOp, SpatialError, SpatialProgram, cost::CostReport};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Quote for JSON before encoding bytes for the C translation phases.
fn json_string(name: &str) -> String {
    let mut s = String::from("\"");
    for c in name.chars() {
        match c {
            '"' | '\\' => {
                s.push('\\');
                s.push(c);
            }
            '\0'..='\u{1f}' => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            _ => s.push(c),
        }
    }
    s.push('"');
    s
}

/// Separate array elements keep both logical lines and literals within C99
/// limits. Fixed-width octal escapes protect UTF-8, trigraphs and backslashes.
fn strings(out: &mut String, symbol: &str, text: &str) {
    let _ = writeln!(out, "static const char *const {symbol}[] = {{");
    for chunk in text.as_bytes().chunks(512) {
        out.push_str("    \"");
        for &b in chunk {
            match b {
                b'"' | b'\\' | b'?' | 0..=31 | 127..=255 => {
                    let _ = write!(out, "\\{b:03o}");
                }
                _ => out.push(b as char),
            }
        }
        out.push_str("\",\n");
    }
    out.push_str("    NULL\n};\n");
}

fn instruction(out: &mut String, op: ChannelOp, indices: &BTreeMap<ChannelId, usize>) {
    use ChannelOp::*;
    let (kind, reg, operand, imm) = match op {
        Send { channel, reg } => ("SEND", reg, indices[&channel], 0),
        Recv { channel, reg } => ("RECV", reg, indices[&channel], 0),
        Unsend { channel, reg } => ("UNSEND", reg, indices[&channel], 0),
        Unrecv { channel, reg } => ("UNRECV", reg, indices[&channel], 0),
        Commit { channel } => ("COMMIT", 0, indices[&channel], 0),
        AddImm { reg, imm } => ("ADD", reg, 0, imm),
        XorReg { dst, src } => ("XOR", dst, src, 0),
        SwapReg { a, b } => ("SWAP", a, b, 0),
        RotlImm { reg, bits } => ("ROTL", reg, 0, bits),
    };
    let _ = writeln!(
        out,
        "    {{ {kind}, {reg}u, {operand}u, UINT32_C({imm}) }},"
    );
}

pub(crate) fn write(
    out: &mut String,
    p: &SpatialProgram,
    costs: &CostReport,
    runtime: super::Runtime,
) -> Result<(), SpatialError> {
    let mut channels: Vec<_> = p.topology.channels.iter().collect();
    channels.sort_by_key(|ch| ch.id);
    let indices = channels
        .iter()
        .enumerate()
        .map(|(i, ch)| (ch.id, i))
        .collect();
    let regions: BTreeMap<_, _> = p.topology.regions.iter().map(|r| (r.id, r)).collect();
    let ops = p.regions.iter().flat_map(|r| &r.ops);
    let steps = ops.clone().count();
    let mut receipts = BTreeMap::new();
    for op in ops {
        if let ChannelOp::Commit { channel } = op {
            *receipts.entry(*channel).or_insert(0usize) += 1;
        }
    }
    let commits: usize = receipts.values().sum();
    let library = matches!(runtime, super::Runtime::Library);
    if !library {
        let _ = writeln!(out, "static const size_t step_count = {steps}u;");
    }
    let _ = writeln!(out, "static const size_t commit_limit = {commits}u;");
    if matches!(runtime, super::Runtime::Scheduled) {
        let _ = writeln!(out, "static Receipt receipts[{}];", commits.max(1));
        let _ = writeln!(out, "static uint32_t schedule[{}];", steps.max(1));
    }

    for (i, body) in p.regions.iter().enumerate() {
        strings(
            out,
            &format!("rc_r{i}_name"),
            &json_string(&regions[&body.region].name),
        );
        let _ = writeln!(out, "static const Op rc_r{i}[] = {{");
        for &op in &body.ops {
            instruction(out, op, &indices);
        }
        if commits == 0 {
            for &op in body.ops.iter().rev() {
                instruction(out, op.invert()?, &indices);
            }
        }
        if body.ops.is_empty() {
            out.push_str("    {0}\n");
        }
        out.push_str("};\n");
    }
    let qualifier = if library { "static const" } else { "static" };
    let _ = writeln!(out, "{qualifier} Region regions[] = {{");
    for (i, body) in p.regions.iter().enumerate() {
        let r = regions[&body.region];
        let _ = writeln!(
            out,
            "    {{ .id = {}u, .name = rc_r{i}_name, .arch = \"{}\", .period = UINT64_C({}),\n      .words = {}u, .count = {}u, .code = rc_r{i} }},",
            r.id.0,
            r.arch.name(),
            r.clock_period_ps,
            r.local_words,
            body.ops.len()
        );
    }
    out.push_str(
        "    {0}\n};\nstatic const size_t region_count = sizeof regions / sizeof *regions - 1;\n",
    );

    for (i, ch) in channels.iter().enumerate() {
        strings(out, &format!("rc_ch{i}_name"), &json_string(&ch.name));
    }
    let _ = writeln!(out, "{qualifier} Channel channels[] = {{");
    for (i, (ch, cost)) in channels.iter().zip(&costs.links).enumerate() {
        let limit = match (&runtime, receipts.get(&ch.id)) {
            (super::Runtime::Threaded | super::Runtime::Library, Some(n)) => {
                format!(", .receipt_limit = {n}u")
            }
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "    {{ .id = {}u, .src = {}u, .dst = {}u, .name = rc_ch{i}_name,\n      .cap = {}u, .word_bits = {}u, .limit = {}u{limit} }},",
            ch.id.0, ch.src.0, ch.dst.0, ch.capacity, ch.word_bits, cost.words
        );
    }
    out.push_str("    {0}\n};\nstatic const size_t channel_count = sizeof channels / sizeof *channels - 1;\n");
    if !library {
        strings(out, "cost_json", &costs.to_json());
        strings(out, "cost_text", &costs.to_markdown());
    }
    Ok(())
}
