use super::cmd::index;
use super::cmd_types::Format;
use super::engine::Session;
use super::path::{self, Host};
use super::render;
use recant_syntax::render::string;

pub(super) struct DisplayEntry {
    pub target: String,
    pub format: Option<Format>,
    pub enabled: bool,
}

impl DisplayEntry {
    pub fn spec(&self) -> String {
        match self.format {
            Some(f) => format!("/{} {}", f.spec(), self.target),
            None => self.target.clone(),
        }
    }

    fn evaluate(&self, s: &Session, host: &Host) -> Result<String, String> {
        match self.format {
            Some(format) => path::show_as(s, host, format, &self.target),
            None => match memory_word(&self.target) {
                Some(addr) => render::memory(s, index(addr)?, Some(1))
                    .map_err(|_| "memory address out of range".into()),
                None => print(s, host, &self.target),
            },
        }
    }

    fn value(&self, s: &Session, host: &Host) -> String {
        self.evaluate(s, host)
            .unwrap_or_else(|e| format!("error: {e}\n"))
    }
}

fn memory_word(target: &str) -> Option<&str> {
    target.strip_prefix("m[").and_then(|r| r.strip_suffix(']'))
}

pub(super) fn print(s: &Session, host: &Host, target: &str) -> Result<String, String> {
    render::variables(s, Some(target)).or_else(|e| {
        path::show(s, host, Some(target)).map_err(
            |typed| {
                if path::structured(target) { typed } else { e }
            },
        )
    })
}

fn entry(id: u64, value: &str) -> String {
    let label = format!("  {id}: ");
    let indent = " ".repeat(label.len());
    let mut out = String::new();
    for (i, line) in value.lines().enumerate() {
        out += if i == 0 { &label } else { &indent };
        out += line;
        out.push('\n');
    }
    out
}

pub(super) fn add(
    s: &mut Session,
    host: &Host,
    format: Option<Format>,
    target: String,
) -> Result<String, String> {
    let display = DisplayEntry {
        target,
        format,
        enabled: true,
    };
    let value = display.evaluate(s, host)?;
    let id = s.next_display;
    s.next_display = id.checked_add(1).ok_or("display IDs exhausted")?;
    let out = format!("display {id}: {}\n{}", display.spec(), entry(id, &value));
    s.displays.insert(id, display);
    Ok(out)
}

pub(super) fn list(s: &Session) -> String {
    let mut out = String::from("displays:\n");
    for (id, d) in &s.displays {
        let disabled = if d.enabled { "" } else { " [disabled]" };
        out += &format!("  {id}: {}{disabled}\n", d.spec());
    }
    out
}

pub(super) fn active(s: &Session, host: &Host) -> String {
    let mut out = String::new();
    for (id, d) in s.displays.iter().filter(|(_, d)| d.enabled) {
        if out.is_empty() {
            out += "displays:\n";
        }
        out += &entry(*id, &d.value(s, host));
    }
    out
}

pub(super) fn json(s: &Session, host: &Host) -> String {
    if s.displays.is_empty() {
        return String::new();
    }
    let entries = s
        .displays
        .iter()
        .map(|(id, d)| {
            let format = d
                .format
                .map_or("null".into(), |f| string(&f.spec().to_string()));
            let value = match d.enabled {
                true => string(d.value(s, host).trim_end_matches('\n')),
                false => "null".into(),
            };
            format!(
                "{{\"id\":{id},\"target\":{},\"format\":{format},\"enabled\":{},\"value\":{value}}}",
                string(&d.target),
                d.enabled
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(",\"displays\":[{entries}]")
}
