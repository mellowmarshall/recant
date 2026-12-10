use recant_syntax::render::string;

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
    let changed = entries.iter().filter(|entry| entry.changed).count();
    let files: Vec<String> = entries
        .iter()
        .map(|entry| {
            let diff = match entry.diff {
                Some(diff) if entry.changed => format!(",\"diff\":{}", string(diff)),
                _ => String::new(),
            };
            format!(
                "{{\"path\":{},\"changed\":{}{diff}}}",
                string(entry.path),
                entry.changed
            )
        })
        .collect();
    format!(
        "{{\"schema\":\"recant.fmt.v1\",\"mode\":{},\"clean\":{},\"checked\":{},\"changed\":{changed},\"files\":[{}]}}\n",
        string(mode),
        changed == 0,
        entries.len(),
        files.join(",")
    )
}
