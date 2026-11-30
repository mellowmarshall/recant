//! A small JSON reader (enough for the diagnostics rendering), and the
//! check that the JSON rendering of diagnostics reads back to the
//! diagnostics (included by the tests that use it).

use recant_syntax::diag::Diagnostic;
use recant_syntax::laws::laws_of;
use recant_syntax::render::{SEVERITY, json_all};
use recant_syntax::span::Lines;
use std::collections::BTreeMap;

/// A JSON value.
#[derive(Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(BTreeMap<String, Value>),
}

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        match self.s.get(self.i) {
            Some(&d) if d == c => {
                self.i += 1;
                Ok(())
            }
            other => Err(format!(
                "at {}: want {:?}, got {other:?}",
                self.i, c as char
            )),
        }
    }

    fn word(&mut self, w: &str, v: Value) -> Result<Value, String> {
        match self.s[self.i..].starts_with(w.as_bytes()) {
            true => {
                self.i += w.len();
                Ok(v)
            }
            false => Err(format!("at {}: bad literal", self.i)),
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.ws();
        match self.s.get(self.i).copied() {
            Some(b'{') => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Value::Obj(m));
                }
                loop {
                    self.ws();
                    let Value::Str(k) = self.value()? else {
                        return Err(format!("at {}: a key is a string", self.i));
                    };
                    self.eat(b':')?;
                    let v = self.value()?;
                    if m.insert(k, v).is_some() {
                        return Err(format!("at {}: a key twice", self.i));
                    }
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        _ => break,
                    }
                }
                self.eat(b'}')?;
                Ok(Value::Obj(m))
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Value::Arr(a));
                }
                loop {
                    a.push(self.value()?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        _ => break,
                    }
                }
                self.eat(b']')?;
                Ok(Value::Arr(a))
            }
            Some(b'"') => self.string().map(Value::Str),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(_) => {
                let start = self.i;
                while self
                    .s
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_digit() || b"-+.eE".contains(c))
                {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[start..self.i]).map_err(|e| e.to_string())?;
                t.parse().map(Value::Num).map_err(|e| format!("{t:?}: {e}"))
            }
            None => Err(String::from("unexpected end")),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.s.get(self.i).ok_or("unterminated string")?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
                b'\\' => {
                    let e = *self.s.get(self.i).ok_or("bad escape")?;
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let hex = self.s.get(self.i..self.i + 4).ok_or("bad \\u")?;
                            self.i += 4;
                            let hex = std::str::from_utf8(hex).map_err(|e| e.to_string())?;
                            let n = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                            char::from_u32(n).ok_or("bad \\u")?
                        }
                        _ => return Err(format!("bad escape {:?}", e as char)),
                    };
                    out.extend(ch.to_string().as_bytes());
                }
                c if c < 0x20 => return Err(String::from("a raw control character")),
                c => out.push(c),
            }
        }
    }
}

/// Read `text` as one JSON value.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut r = Reader {
        s: text.as_bytes(),
        i: 0,
    };
    let v = r.value()?;
    r.ws();
    match r.i == text.len() {
        true => Ok(v),
        false => Err(format!("trailing text at {}", r.i)),
    }
}

fn num(n: usize) -> Value {
    Value::Num(n as f64)
}

fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}

/// The JSON rendering of the diagnostics `ds` of `src` reads back to
/// them: every field, and nothing else.
pub fn assert_json(ds: &[Diagnostic], src: &str) {
    let rendered = json_all(ds, src);
    let Ok(Value::Arr(items)) = parse(&rendered) else {
        panic!("not a JSON array: {rendered}");
    };
    assert_eq!(items.len(), ds.len(), "{rendered}");
    let lines = Lines::new(src);
    for (v, d) in items.into_iter().zip(ds) {
        let pos = lines.pos(d.span.start);
        let want: BTreeMap<String, Value> = [
            ("code", text(&d.code.id())),
            ("name", text(d.code.name())),
            ("severity", text(SEVERITY)),
            ("message", text(&d.message)),
            (
                "span",
                Value::Obj(
                    [("start", num(d.span.start)), ("end", num(d.span.end))]
                        .into_iter()
                        .map(|(k, v)| (k.to_string(), v))
                        .collect(),
                ),
            ),
            ("line", num(pos.line as usize)),
            ("column", num(pos.col as usize)),
            (
                "expected",
                Value::Arr(d.expected.iter().map(|e| text(e)).collect()),
            ),
            ("hint", text(d.code.hint())),
            (
                "laws",
                Value::Arr(laws_of(d.code).into_iter().map(text).collect()),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        assert_eq!(v, Value::Obj(want), "{rendered}");
    }
}
