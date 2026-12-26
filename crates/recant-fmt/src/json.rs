use crate::TextEdit;
use std::fmt::Write;

#[doc = "One formatted input in a `recant.fmt.v1` report."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonEntry<'a> {
    #[doc = "The path or stdin label the report shows for this input."]
    pub path: &'a str,
    #[doc = "True if the formatted text is different from the source."]
    pub changed: bool,
    #[doc = "The unified diff for this input. The report shows it only for a changed input."]
    pub diff: Option<&'a str>,
}

#[doc = "Render the one-line `recant.fmt.v1` JSON report for `mode` and `entries`."]
#[doc = ""]
#[doc = "The report ends with a newline. `clean` is true if no entry is changed, `checked` is the number of entries and `changed` is the number of changed entries. An entry carries `diff` only if it is changed and has a diff."]
#[must_use]
pub fn format_json(mode: &str, entries: &[JsonEntry<'_>]) -> String {
    render(mode, entries.iter().map(|&entry| (entry, None)))
}

#[doc = "Render a report with original-source edits for each changed entry."]
#[must_use]
pub fn format_json_with_edits(mode: &str, entries: &[(JsonEntry<'_>, &[TextEdit])]) -> String {
    render(
        mode,
        entries.iter().map(|&(entry, edits)| (entry, Some(edits))),
    )
}

fn render<'a>(
    mode: &str,
    entries: impl ExactSizeIterator<Item = (JsonEntry<'a>, Option<&'a [TextEdit]>)> + Clone,
) -> String {
    let mut changed = 0usize;
    let mut cap = 88usize.saturating_add(mode.len());
    for (entry, _) in entries.clone() {
        cap = cap.saturating_add(28 + entry.path.len());
        if entry.changed {
            changed += 1;
            if let Some(diff) = entry.diff {
                cap = cap.saturating_add(10 + diff.len() + diff.len() / 8);
            }
        }
    }
    let mut out = String::with_capacity(cap);
    out.push_str("{\"schema\":\"recant.fmt.v1\",\"mode\":");
    push_json_str(&mut out, mode);
    let _ = write!(
        out,
        ",\"clean\":{},\"checked\":{},\"changed\":{changed},\"files\":[",
        changed == 0,
        entries.len()
    );
    for (i, (entry, edits)) in entries.enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"path\":");
        push_json_str(&mut out, entry.path);
        out.push_str(if entry.changed {
            ",\"changed\":true"
        } else {
            ",\"changed\":false"
        });
        if let (true, Some(diff)) = (entry.changed, entry.diff) {
            out.push_str(",\"diff\":");
            push_json_str(&mut out, diff);
        }
        if let (true, Some(edits)) = (entry.changed, edits) {
            push_edits(&mut out, edits);
        }
        out.push('}');
    }
    out.push_str("]}\n");
    out
}

fn push_edits(out: &mut String, edits: &[TextEdit]) {
    out.push_str(",\"edits\":[");
    for (i, edit) in edits.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"start_byte\":{},\"end_byte\":{},\"start_line\":{},\"end_line\":{},\"text\":",
            edit.start_byte, edit.end_byte, edit.start_line, edit.end_line
        );
        push_json_str(out, &edit.text);
        out.push('}');
    }
    out.push(']');
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    let mut start = 0;
    for (i, b) in s.bytes().enumerate() {
        let esc = match b {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            _ if b < 0x20 => {
                out.push_str(&s[start..i]);
                let _ = write!(out, "\\u{b:04x}");
                start = i + 1;
                continue;
            }
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(esc);
        start = i + 1;
    }
    out.push_str(&s[start..]);
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_json_str_matches_syntax_render_string() {
        let control: String = (0u8..=0x25).map(char::from).collect();
        for sample in ["", "a.rc", "a\"b\\c\nd\re\tf", &control, "éλ", "\x7f€😀"] {
            let mut got = String::new();
            push_json_str(&mut got, sample);
            let want = recant_syntax::render::string(sample);
            assert_eq!(got, want);
        }
    }

    #[test]
    fn format_json_preserves_schema_and_omits_unchanged_diff() {
        let entries = [
            JsonEntry {
                path: "a.rc",
                changed: false,
                diff: Some("ignored"),
            },
            JsonEntry {
                path: "b\"c.rc",
                changed: true,
                diff: Some("--- a/b\n+++ b/b\n"),
            },
        ];
        let got = format_json("diff", &entries);
        let want = concat!(
            "{\"schema\":\"recant.fmt.v1\",\"mode\":\"diff\",\"clean\":false,",
            "\"checked\":2,\"changed\":1,\"files\":[",
            "{\"path\":\"a.rc\",\"changed\":false},",
            "{\"path\":\"b\\\"c.rc\",\"changed\":true,",
            "\"diff\":\"--- a/b\\n+++ b/b\\n\"}]}\n"
        );
        assert_eq!(got, want);
    }
}
