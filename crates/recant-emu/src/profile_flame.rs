//! Collapsed-stack, RFC 8259 JSON and Markdown stack reports.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::machine::Dir;
use crate::profile::OpcodeClass;
use crate::profile_arch::{ArchKind, dominant};
use crate::profile_format::{escape_json_str, push_finite_f64};
use crate::profile_stack::{StackCounts, StackPath, StackProfile, StackSymmetry};

fn folded_path(path: &StackPath) -> String {
    let mut out = String::new();
    for (i, frame) in path.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        if frame.is_empty() {
            out.push('_');
        }
        for c in frame.chars() {
            out.push(if c == ';' || c.is_control() { '_' } else { c });
        }
    }
    out
}

pub(crate) fn markdown_text(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            c if c.is_control() => out.push(' '),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '|' | '`' | '\\' | '[' | ']' | '*' | '!' | '_' | '~' => {
                let _ = write!(out, "&#{};", u32::from(ch));
            }
            c => out.push(c),
        }
    }
    out
}

fn path_json(out: &mut String, path: &StackPath, row: &StackCounts) {
    out.push_str(r#"{"stack_path":["#);
    for (i, name) in path.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        escape_json_str(name, out);
    }
    let _ = write!(
        out,
        r#"],"calls":{},"truncated":{},"self_steps":{},"inclusive_steps":{},"self_opcodes":{:?},"inclusive_opcodes":{:?},"costs":{{"#,
        row.calls,
        row.truncated,
        row.self_steps,
        row.inclusive_steps,
        row.self_opcodes,
        row.inclusive_opcodes
    );
    for (i, arch) in ArchKind::ALL.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#""{}":{{"self_cost":{},"inclusive_cost":{}}}"#,
            arch.name(),
            arch.cost(&row.self_opcodes),
            arch.cost(&row.inclusive_opcodes)
        );
    }
    out.push_str("}}");
}

pub(crate) fn folded<'a>(rows: impl IntoIterator<Item = (&'a StackPath, u128)>) -> String {
    let mut lines = BTreeMap::<String, u128>::new();
    for (path, value) in rows {
        if value > 0 {
            *lines.entry(folded_path(path)).or_default() += value;
        }
    }
    let mut out = String::new();
    for (path, count) in lines {
        let _ = writeln!(out, "{path} {count}");
    }
    out
}

impl StackProfile {
    fn folded(&self, weight: impl Fn(&StackCounts) -> u128) -> String {
        folded(self.paths.iter().map(|(path, row)| (path, weight(row))))
    }

    /// Lexically sorted nonzero self steps. Sanitized collisions are summed.
    pub fn to_folded_steps(&self) -> String {
        self.folded(|row| u128::from(row.self_steps))
    }

    /// Exact integer self weights for the selected architecture.
    pub fn to_folded_arch_cost(&self, arch: ArchKind) -> String {
        self.folded(|row| arch.cost(&row.self_opcodes))
    }

    /// Deterministic RFC 8259 JSON. The opcode class list names the columns
    /// of every count, weight and cost array in this report.
    pub fn to_json(&self) -> String {
        let dir = match self.dir {
            Dir::Forward => "forward",
            Dir::Backward => "backward",
        };
        let mut out = format!(
            r#"{{"dir":"{dir}","total_steps":{},"attempted_steps":{},"stop_trap":"#,
            self.total_steps, self.attempted_steps
        );
        match self.stop_trap {
            Some(t) => escape_json_str(&t.to_string(), &mut out),
            None => out.push_str("null"),
        }
        let _ = write!(
            out,
            r#","max_stack_depth":{},"final_stack_depth":{},"truncated_paths":{},"opcode_classes":["#,
            self.max_stack_depth, self.final_stack_depth, self.truncated_paths
        );
        for (i, class) in OpcodeClass::ALL.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            escape_json_str(class.name(), &mut out);
        }
        out.push_str(r#"],"model":"[I] UNCALIBRATED","architectures":{"#);
        for (i, arch) in ArchKind::ALL.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let costs = arch.contributions(&self.root().inclusive_opcodes);
            let (class, share) = dominant(&costs);
            let _ = write!(
                out,
                r#""{}":{{"weights":{:?},"total_cost":{},"opcode_costs":{:?},"dominant_class":"#,
                arch.name(),
                arch.weights(),
                costs.iter().sum::<u128>(),
                costs
            );
            match class {
                Some(c) => escape_json_str(c.name(), &mut out),
                None => out.push_str("null"),
            }
            out.push_str(r#","dominant_share_pct":"#);
            push_finite_f64(share, &mut out);
            out.push('}');
        }
        out.push_str(r#"},"paths":["#);
        for (i, (path, row)) in self.paths.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            path_json(&mut out, path, row);
        }
        out.push_str("]}");
        out
    }

    /// Markdown overview and ranked self-cost hotspots for all four models.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Stack profile ({:?})\n\n{} completed steps in {} attempts. Peak depth {}, final depth {}, truncated calls {}.\n\n[I] UNCALIBRATED relative costs\n",
            self.dir,
            self.total_steps,
            self.attempted_steps,
            self.max_stack_depth,
            self.final_stack_depth,
            self.truncated_paths
        );
        for arch in ArchKind::ALL {
            let summary = self.arch_cost(arch);
            let dominant = summary.dominant_class.map_or("none", OpcodeClass::name);
            let _ = writeln!(
                out,
                "\n## {}\n\nTotal cost {}. Dominant class {dominant} ({:.2}%).\n",
                arch.name(),
                summary.total_cost,
                summary.dominant_share_pct
            );
            out.push_str("| Stack | Self steps | Inclusive steps | Self cost | Inclusive cost |\n|---|---:|---:|---:|---:|\n");
            for item in summary.hotspots {
                let row = &self.paths[item.path];
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} |",
                    markdown_text(&item.path.join(";")),
                    row.self_steps,
                    row.inclusive_steps,
                    item.self_cost,
                    item.inclusive_cost
                );
            }
        }
        out
    }
}

impl StackSymmetry {
    /// RFC 8259 JSON with the comparison verdict and both complete profiles.
    pub fn to_json(&self) -> String {
        format!(
            r#"{{"symmetric":{},"state_restored":{},"steps_symmetric":{},"paths_symmetric":{},"forward":{},"backward":{}}}"#,
            self.symmetric,
            self.state_restored,
            self.steps_symmetric,
            self.paths_symmetric,
            self.forward.to_json(),
            self.backward.to_json()
        )
    }

    /// Markdown verdict followed by both direction reports.
    pub fn to_markdown(&self) -> String {
        let verdict = if self.symmetric { "PASS" } else { "FAIL" };
        format!(
            "# Stack symmetry ({verdict})\n\nState restored = {}, equal steps = {}, equal paths = {}.\n\n{}\n{}",
            self.state_restored,
            self.steps_symmetric,
            self.paths_symmetric,
            self.forward.to_markdown(),
            self.backward.to_markdown()
        )
    }
}
