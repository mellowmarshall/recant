use std::collections::BTreeMap;

const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Obj(map) => map.get(key),
            _ => None,
        }
    }

    pub(crate) fn field(&self, key: &str) -> &Json {
        self.as_obj()
            .get(key)
            .unwrap_or_else(|| panic!("missing JSON field `{key}` in {self:?}"))
    }

    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub(crate) fn as_bool(&self) -> bool {
        match *self {
            Self::Bool(b) => b,
            _ => panic!("expected JSON bool, got {self:?}"),
        }
    }

    pub(crate) fn as_i64(&self) -> i64 {
        match *self {
            Self::Int(n) => n,
            _ => panic!("expected JSON int, got {self:?}"),
        }
    }

    pub(crate) fn as_f64(&self) -> f64 {
        match *self {
            Self::Float(f) => f,
            Self::Int(n) => n as f64,
            _ => panic!("expected JSON number, got {self:?}"),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Str(s) => s,
            _ => panic!("expected JSON string, got {self:?}"),
        }
    }

    pub(crate) fn as_opt_str(&self) -> Option<&str> {
        match self {
            Self::Null => None,
            Self::Str(s) => Some(s),
            _ => panic!("expected JSON string or null, got {self:?}"),
        }
    }

    pub(crate) fn as_arr(&self) -> &[Json] {
        match self {
            Self::Arr(items) => items,
            _ => panic!("expected JSON array, got {self:?}"),
        }
    }

    pub(crate) fn as_obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Self::Obj(map) => map,
            _ => panic!("expected JSON object, got {self:?}"),
        }
    }

    pub(crate) fn keys(&self) -> Vec<&str> {
        self.as_obj().keys().map(String::as_str).collect()
    }
}

pub(crate) fn try_parse(text: &str) -> Result<Json, String> {
    let mut parser = Parser {
        s: text,
        b: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    let val = parser.value()?;
    parser.skip_ws();
    if parser.i != parser.b.len() {
        return Err(format!("trailing JSON token at byte {}", parser.i));
    }
    Ok(val)
}

pub(crate) fn parse(text: &str) -> Json {
    try_parse(text).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{text}"))
}

pub(crate) fn parse_lines(text: &str) -> Vec<Json> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(parse)
        .collect()
}

pub(crate) fn parse_record_sep(text: &str) -> Vec<Json> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\x1e').map(parse).collect()
    }
}

struct Parser<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.i += 1;
        }
    }

    fn expect_bytes(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.b[self.i..].starts_with(lit) {
            self.i += lit.len();
            Ok(())
        } else {
            Err(format!("unexpected token at byte {}", self.i))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(Json::Str),
            Some(b't') => self.expect_bytes(b"true").map(|()| Json::Bool(true)),
            Some(b'f') => self.expect_bytes(b"false").map(|()| Json::Bool(false)),
            Some(b'n') => self.expect_bytes(b"null").map(|()| Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(format!("unexpected token at byte {}", self.i)),
            None => Err("unexpected EOF in JSON".into()),
        }
    }

    fn hex4(&mut self) -> Result<u16, String> {
        let end = self
            .i
            .checked_add(4)
            .ok_or_else(|| "EOF in \\u escape".to_string())?;
        let slice = self
            .b
            .get(self.i..end)
            .ok_or_else(|| "short \\u escape".to_string())?;
        if !slice.iter().all(u8::is_ascii_hexdigit) {
            return Err(format!("invalid \\u escape at byte {}", self.i));
        }
        let hex = &self.s[self.i..end];
        self.i = end;
        u16::from_str_radix(hex, 16).map_err(|e| format!("invalid \\u escape: {e}"))
    }

    fn string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected '\"' at byte {}", self.i));
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("unterminated JSON string".into());
            };
            if c == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if c < 0x20 {
                return Err(format!("unescaped control byte 0x{c:02x}"));
            }
            if c == b'\\' {
                self.i += 1;
                let Some(esc) = self.peek() else {
                    return Err("unterminated JSON escape".into());
                };
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if !self.b[self.i..].starts_with(b"\\u") {
                                return Err("unpaired high surrogate".into());
                            }
                            self.i += 2;
                            let low = self.hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate".into());
                            }
                            let cp = 0x10000
                                + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            let ch = char::from_u32(cp)
                                .ok_or_else(|| "invalid surrogate pair".to_string())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired low surrogate".into());
                        } else {
                            let ch = char::from_u32(u32::from(code))
                                .ok_or_else(|| "invalid unicode scalar".to_string())?;
                            out.push(ch);
                        }
                    }
                    _ => return Err(format!("invalid escape \\x{esc:02x}")),
                }
            } else {
                let ch = self.s[self.i..]
                    .chars()
                    .next()
                    .ok_or_else(|| "unterminated JSON string".to_string())?;
                self.i += ch.len_utf8();
                out.push(ch);
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.i += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(format!("leading zero at byte {start}"));
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
            _ => return Err(format!("expected digit at byte {}", self.i)),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.i += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("expected fraction digit at byte {}", self.i));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("expected exponent digit at byte {}", self.i));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.i += 1;
            }
        }
        let raw = &self.s[start..self.i];
        if !is_float && let Ok(n) = raw.parse::<i64>() {
            return Ok(Json::Int(n));
        }
        let f: f64 = raw
            .parse()
            .map_err(|e| format!("invalid number {raw}: {e}"))?;
        if !f.is_finite() {
            return Err(format!("non-finite number {raw}"));
        }
        Ok(Json::Float(f))
    }

    fn array(&mut self) -> Result<Json, String> {
        if self.depth >= MAX_DEPTH {
            return Err("JSON nesting too deep".into());
        }
        self.depth += 1;
        self.i += 1;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Json::Arr(out));
        }
        loop {
            out.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    self.depth -= 1;
                    return Ok(Json::Arr(out));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.i)),
            }
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        if self.depth >= MAX_DEPTH {
            return Err("JSON nesting too deep".into());
        }
        self.depth += 1;
        self.i += 1;
        let mut out = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Json::Obj(out));
        }
        loop {
            self.skip_ws();
            let k = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.i));
            }
            self.i += 1;
            let v = self.value()?;
            out.insert(k, v);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    self.depth -= 1;
                    return Ok(Json::Obj(out));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.i)),
            }
        }
    }
}

#[test]
fn cli_json_parses_rfc8259_values_ndjson_and_records() {
    let v =
        parse(r#"{"a":1,"b":-2.5e1,"c":true,"d":null,"e":"x\n\u0041\uD83D\uDE00","f":[false,0]}"#);
    assert_eq!(v.keys(), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!(v.field("a").as_i64(), 1);
    assert!((v.field("b").as_f64() + 25.0).abs() < 1e-12);
    assert!(v.field("c").as_bool());
    assert!(v.field("d").is_null());
    assert_eq!(v.field("d").as_opt_str(), None);
    assert_eq!(v.field("e").as_str(), "x\nA\u{1F600}");
    assert_eq!(v.field("e").as_opt_str(), Some("x\nA\u{1F600}"));
    assert_eq!(v.field("f").as_arr().len(), 2);
    assert!(!v.field("f").as_arr()[0].as_bool());
    assert_eq!(v.field("f").as_arr()[1].as_i64(), 0);
    assert_eq!(v.as_obj().len(), 6);
    assert!(v.get("missing").is_none());
    assert!(parse("[]").as_arr().is_empty());
    assert!(parse("{}").as_obj().is_empty());
    assert_eq!(parse("\"\"").as_str(), "");

    let lines = parse_lines("{\"k\":1}\n\n{\"k\":2}\n");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].field("k").as_i64(), 1);
    assert_eq!(lines[1].field("k").as_i64(), 2);

    assert!(parse_record_sep("").is_empty());
    let recs = parse_record_sep("{\"n\":3}\x1e{\"n\":4}");
    assert_eq!(recs.len(), 2);
    assert_eq!(recs[0].field("n").as_i64(), 3);
    assert_eq!(recs[1].field("n").as_i64(), 4);
}

#[test]
fn cli_json_rejects_malformed_and_nonstandard_inputs() {
    for bad in [
        "",
        "   ",
        "NaN",
        "Infinity",
        "-Infinity",
        "{\"a\":1} trailing",
        "1 2",
        "[1,]",
        "{\"a\":1,}",
        "01",
        "-01",
        "1.",
        "1e",
        "\"line\nbreak\"",
        "\"ctrl\x01\"",
        "\"\\q\"",
        "\"\\uD800\"",
        "\"\\uDC00\"",
        "\"\\uD800\\u0041\"",
        "\"\\u+041\"",
        "'single'",
        "tru",
        "\x0c1",
    ] {
        assert!(try_parse(bad).is_err(), "must reject {bad:?}");
    }
}
