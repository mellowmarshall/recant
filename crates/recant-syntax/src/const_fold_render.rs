use super::FoldReport;
use std::fmt::Write;

impl FoldReport {
    fn counts(&self) -> [(&'static str, usize); 8] {
        [
            ("exprs_folded", self.exprs_folded),
            ("wide_ops_folded", self.wide_ops_folded),
            ("identities_simplified", self.identities_simplified),
            ("noop_updates_eliminated", self.noop_updates_eliminated),
            (
                "constant_branches_collapsed",
                self.constant_branches_collapsed,
            ),
            ("traps_preserved", self.traps_preserved),
            ("stmts_before", self.stmts_before),
            ("stmts_after", self.stmts_after),
        ]
    }

    /// A deterministic RFC 8259 object of integer counts.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        for (i, (key, count)) in self.counts().into_iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, "{}:{count}", crate::render::string(key));
        }
        out.push('}');
        out
    }

    /// A Markdown table in the same order as the JSON fields.
    pub fn to_markdown(&self) -> String {
        let mut out = String::from("| Metric | Count |\n|---|---:|\n");
        for (key, count) in self.counts() {
            let _ = writeln!(out, "| {} | {count} |", cell(key));
        }
        out
    }
}

fn cell(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('`', "\\`")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
}

#[test]
fn markdown_escapes_table_delimiters_and_line_breaks() {
    assert_eq!(cell("a|b`c\\d\r\n"), "a\\|b\\`c\\\\d&#13;&#10;");
}
