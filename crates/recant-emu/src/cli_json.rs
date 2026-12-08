//! JSON text for `--json`: string escaping, an object builder, and the
//! machine state. Words print as signed decimal, as in the text output.

use std::fmt::{Display, Write};

use recant_emu::machine::{Dir, Machine, Trap};

/// `s` as a JSON string literal.
pub fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON object, built one member at a time.
#[derive(Default)]
pub struct Obj(String);

impl Obj {
    /// Add a member whose value is already JSON text.
    pub fn raw(mut self, key: &str, value: impl Display) -> Obj {
        if !self.0.is_empty() {
            self.0.push(',');
        }
        let _ = write!(self.0, "{}:{value}", string(key));
        self
    }

    /// Add a string member.
    pub fn str(self, key: &str, value: &str) -> Obj {
        self.raw(key, string(value))
    }

    /// The object text.
    pub fn end(self) -> String {
        format!("{{{}}}", self.0)
    }
}

/// A JSON array of values that are already JSON text.
pub fn array<T: Display>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<String> = items.into_iter().map(|v| v.to_string()).collect();
    format!("[{}]", items.join(","))
}

/// A trap name, or `null` when the machine did not stop.
pub fn trap(t: Option<Trap>) -> String {
    t.map_or_else(|| "null".to_string(), |t| string(&t.to_string()))
}

/// The direction as the text output names it.
pub fn dir(d: Dir) -> &'static str {
    match d {
        Dir::Forward => "fwd",
        Dir::Backward => "bwd",
    }
}

/// A stop and its step count: `{"trap":...,"steps":N}`.
pub fn stop(t: Option<Trap>, steps: u64) -> String {
    Obj::default()
        .raw("trap", trap(t))
        .raw("steps", steps)
        .end()
}

/// An object of the nonzero words of `v`, keyed by `key(index)`.
fn nonzero(v: &[u32], key: impl Fn(usize) -> String) -> String {
    v.iter()
        .enumerate()
        .filter(|(_, x)| **x != 0)
        .fold(Obj::default(), |o, (k, x)| o.raw(&key(k), *x as i32))
        .end()
}

/// Add the machine state to `o`: PC, BR, direction, the nonzero registers,
/// park flags and data words, the input left and the output log.
pub fn machine(o: Obj, m: &Machine) -> Obj {
    o.raw("pc", m.pc)
        .raw("br", m.br as i32)
        .str("dir", dir(m.dir))
        .raw("regs", nonzero(&m.regs, |k| format!("r{k}")))
        .raw("park", nonzero(&m.park, |k| format!("r{k}")))
        .raw("mem", nonzero(&m.mem, |k| k.to_string()))
        .raw("input", array(m.input.iter().map(|v| *v as i32)))
        .raw("output", array(m.output.iter().map(|v| *v as i32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_escape_quotes_backslashes_and_control_characters() {
        assert_eq!(
            string("a\"b\\c\nd\re\tf\u{1}g"),
            r#""a\"b\\c\nd\re\tf\u0001g""#
        );
    }

    #[test]
    fn objects_and_arrays_join_members_with_commas() {
        let o = Obj::default()
            .raw("n", 1)
            .str("s", "x")
            .raw("a", array([1, 2]));
        assert_eq!(o.end(), r#"{"n":1,"s":"x","a":[1,2]}"#);
        assert_eq!(Obj::default().end(), "{}");
        assert_eq!(array(Vec::<u32>::new()), "[]");
    }
}
