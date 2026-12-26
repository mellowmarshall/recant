use crate::diff;

#[doc = "Replace a half-open byte range in the original source. Line numbers are inclusive."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    #[doc = "First byte of the original text, or the insertion point."]
    pub start_byte: usize,
    #[doc = "Byte immediately after the original text."]
    pub end_byte: usize,
    #[doc = "First affected line, starting at one."]
    pub start_line: usize,
    #[doc = "Last affected line, or the insertion line for an empty span."]
    pub end_line: usize,
    #[doc = "UTF-8 text to insert in place of the original bytes."]
    pub text: String,
}

#[doc = "Find ordered, disjoint replacements in original-source coordinates."]
#[doc = "Refine changed lines at whitespace boundaries so adjacent changes remain independent."]
#[doc = "If repeated lines match the wrong occurrence, realign the unchanged characters across the file."]
#[must_use]
pub fn format_edits(source: &str, formatted: &str) -> Vec<TextEdit> {
    if source == formatted {
        return Vec::new();
    }
    let mut out = Builder::new(source);
    let mut aligned = true;
    for (left, right) in diff::changes(source, formatted) {
        let (old, new) = (&source[left.clone()], &formatted[right]);
        if same_content(old, new) {
            out.whitespace(left.start, old, new);
        } else {
            aligned = false;
            out.replace(left.start, old, new);
        }
    }
    if !aligned && same_content(source, formatted) {
        out.edits.clear();
        out.whitespace(0, source, formatted);
    }
    out.edits
}

fn same_content(old: &str, new: &str) -> bool {
    let keep = |c: &char| !c.is_whitespace();
    old.chars().filter(keep).eq(new.chars().filter(keep))
}

pub(crate) fn line_ends(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices(['\r', '\n']).filter_map(|(i, c)| {
        (c == "\n" || text.as_bytes().get(i + 1) != Some(&b'\n')).then_some(i + 1)
    })
}

struct Builder {
    ends: Vec<usize>,
    edits: Vec<TextEdit>,
}

impl Builder {
    fn new(source: &str) -> Self {
        Self {
            ends: line_ends(source).collect(),
            edits: Vec::new(),
        }
    }

    #[doc = "Pair the whitespace before each unchanged character, including the gap at EOF."]
    fn whitespace(&mut self, base: usize, old: &str, new: &str) {
        let mut a = 0;
        let mut b = 0;
        let content = |c: char| !c.is_whitespace();
        for ((i, c), (j, _)) in old.match_indices(content).zip(new.match_indices(content)) {
            if i != a || j != b {
                self.gap(base + a, &old[a..i], &new[b..j]);
            }
            a = i + c.len();
            b = j + c.len();
        }
        self.gap(base + a, &old[a..], &new[b..]);
    }

    #[doc = "Keep a line ending separate from the next line's indentation."]
    fn gap(&mut self, base: usize, old: &str, new: &str) {
        if old == new {
            return;
        }
        let mut a = 0;
        let mut b = 0;
        let mut breaks = line_ends(new);
        let join = !new.contains(['\r', '\n']) && !old.ends_with(new);
        for i in line_ends(old) {
            let j = breaks.next().unwrap_or(if join { new.len() } else { b });
            self.replace(base + a, &old[a..i], &new[b..j]);
            a = i;
            b = j;
        }
        self.replace(base + a, &old[a..], &new[b..]);
    }

    fn replace(&mut self, base: usize, old: &str, new: &str) {
        if old == new {
            return;
        }
        let prefix: usize = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum();
        let suffix: usize = old[prefix..]
            .chars()
            .rev()
            .zip(new[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum();
        let start_byte = base + prefix;
        let end_byte = base + old.len() - suffix;
        let start_line = 1 + self.ends.partition_point(|&end| end <= start_byte);
        let end_line = 1 + self.ends.partition_point(|&end| end < end_byte);
        self.edits.push(TextEdit {
            start_byte,
            end_byte,
            start_line,
            end_line: end_line.max(start_line),
            text: new[prefix..new.len() - suffix].to_owned(),
        });
    }
}

#[doc = "Apply replacements in one pass using offsets into the original source."]
#[doc = ""]
#[doc = "# Errors"]
#[doc = "Rejects unsorted, overlapping, reversed, out-of-bounds or non-UTF-8-boundary spans."]
pub fn apply_edits(source: &str, edits: &[TextEdit]) -> Result<String, String> {
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for edit in edits {
        let (start, end) = (edit.start_byte, edit.end_byte);
        if start < cursor || source.get(start..end).is_none() {
            return Err(format!("invalid or overlapping byte range {start}..{end}"));
        }
        output.push_str(&source[cursor..start]);
        output.push_str(&edit.text);
        cursor = end;
    }
    output.push_str(&source[cursor..]);
    Ok(output)
}
