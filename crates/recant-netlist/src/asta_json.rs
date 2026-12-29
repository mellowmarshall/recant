#![doc = "Strict pure-Rust RFC 8259 JSON parser rejecting duplicate keys and malformed UTF-8/surrogates."]

use std::collections::BTreeMap;

const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_JSON_DEPTH: usize = 64;

#[doc = "One parsed JSON value."]
pub enum JsonVal {
    #[doc = "`null`."]
    Null,
    #[doc = "Boolean."]
    Bool(bool),
    #[doc = "Number."]
    Num(f64),
    #[doc = "String."]
    Str(String),
    #[doc = "Array."]
    Arr(Vec<JsonVal>),
    #[doc = "Object with unique keys."]
    Obj(BTreeMap<String, JsonVal>),
}

struct JsonParser<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.i).copied()
    }

    fn parse_val(&mut self) -> Result<JsonVal, String> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err("JSON nesting depth limit exceeded".into());
        }
        self.depth += 1;
        let res = match self.peek().ok_or("unexpected EOF")? {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => self.parse_str().map(JsonVal::Str),
            b't' => self.parse_lit(b"true", JsonVal::Bool(true)),
            b'f' => self.parse_lit(b"false", JsonVal::Bool(false)),
            b'n' => self.parse_lit(b"null", JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_num().map(JsonVal::Num),
            c => Err(format!(
                "unexpected JSON byte '{}' at {}",
                c as char, self.i
            )),
        };
        self.depth -= 1;
        res
    }

    fn parse_lit(&mut self, word: &[u8], val: JsonVal) -> Result<JsonVal, String> {
        if self.b[self.i..].starts_with(word) {
            self.i += word.len();
            Ok(val)
        } else {
            Err(format!("invalid JSON literal at {}", self.i))
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let hex = self
            .b
            .get(self.i..self.i + 4)
            .ok_or("truncated unicode escape")?;
        if !hex.iter().all(u8::is_ascii_hexdigit) {
            return Err("invalid hex digit in unicode escape".into());
        }
        let s = std::str::from_utf8(hex).map_err(|_| "bad utf8 in unicode escape")?;
        self.i += 4;
        u16::from_str_radix(s, 16).map_err(|_| "bad hex in unicode escape".into())
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if c == b'\\' {
                self.i += 1;
                let esc = *self.b.get(self.i).ok_or("EOF in escape")?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                                return Err("unpaired UTF-16 high surrogate".into());
                            }
                            self.i += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid UTF-16 low surrogate".into());
                            }
                            let scalar = 0x10000
                                + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            out.push(
                                char::from_u32(scalar)
                                    .ok_or("invalid UTF-16 surrogate pair scalar")?,
                            );
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired UTF-16 low surrogate".into());
                        } else {
                            out.push(
                                char::from_u32(u32::from(code)).ok_or("invalid unicode scalar")?,
                            );
                        }
                    }
                    _ => return Err("unsupported JSON escape".into()),
                }
            } else if c < 0x20 {
                return Err("unescaped control character in JSON string".into());
            } else if c < 0x80 {
                out.push(c as char);
                self.i += 1;
            } else {
                let ch = self.s[self.i..]
                    .chars()
                    .next()
                    .ok_or("invalid UTF-8 boundary in JSON string")?;
                out.push(ch);
                self.i += ch.len_utf8();
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_num(&mut self) -> Result<f64, String> {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        match self.b.get(self.i) {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            _ => return Err(format!("bad JSON number at {}", self.i)),
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            if !self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                return Err("missing fraction digits".into());
            }
            while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.b.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                return Err("missing exponent digits".into());
            }
            while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad utf8")?;
        let val = s
            .parse::<f64>()
            .map_err(|e| format!("invalid float {s:?}: {e}"))?;
        if !val.is_finite() {
            return Err(format!("non-finite float {s:?}"));
        }
        Ok(val)
    }

    fn parse_arr(&mut self) -> Result<JsonVal, String> {
        self.i += 1;
        let mut out = Vec::new();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(JsonVal::Arr(out));
        }
        loop {
            out.push(self.parse_val()?);
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(JsonVal::Arr(out));
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.i)),
            }
        }
    }

    fn parse_obj(&mut self) -> Result<JsonVal, String> {
        self.i += 1;
        let mut out = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(JsonVal::Obj(out));
        }
        loop {
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key at {}", self.i));
            }
            let key = self.parse_str()?;
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.i));
            }
            self.i += 1;
            let val = self.parse_val()?;
            if out.insert(key.clone(), val).is_some() {
                return Err(format!("duplicate JSON object key {key:?}"));
            }
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JsonVal::Obj(out));
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.i)),
            }
        }
    }
}

#[doc = "Parse `text` as one JSON object, rejecting duplicate keys and trailing data."]
pub fn parse_json_object(text: &str) -> Result<BTreeMap<String, JsonVal>, String> {
    if text.len() > MAX_JSON_BYTES {
        return Err(format!("JSON payload exceeds {MAX_JSON_BYTES} byte cap"));
    }
    let mut p = JsonParser {
        s: text,
        b: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    let root = p.parse_val()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("trailing JSON bytes at {}", p.i));
    }
    match root {
        JsonVal::Obj(map) => Ok(map),
        _ => Err("expected top-level JSON object".into()),
    }
}

#[doc = "Required string field `k`."]
pub fn req_str<'a>(m: &'a BTreeMap<String, JsonVal>, k: &str) -> Result<&'a str, String> {
    match m.get(k) {
        Some(JsonVal::Str(s)) if !s.is_empty() => Ok(s.as_str()),
        Some(JsonVal::Str(_)) => Err(format!("field {k:?} cannot be empty")),
        _ => Err(format!("missing required string field {k:?}")),
    }
}

#[doc = "Optional string field `k`."]
pub fn opt_str<'a>(m: &'a BTreeMap<String, JsonVal>, k: &str) -> Result<Option<&'a str>, String> {
    match m.get(k) {
        None | Some(JsonVal::Null) => Ok(None),
        Some(JsonVal::Str(s)) if !s.is_empty() => Ok(Some(s.as_str())),
        _ => Err(format!("field {k:?} must be a non-empty string")),
    }
}

#[doc = "Required finite number field `k`."]
pub fn req_num(m: &BTreeMap<String, JsonVal>, k: &str) -> Result<f64, String> {
    match m.get(k) {
        Some(JsonVal::Num(v)) if v.is_finite() => Ok(*v),
        _ => Err(format!("missing required finite numeric field {k:?}")),
    }
}

#[doc = "Optional finite number field `k`."]
pub fn opt_num(m: &BTreeMap<String, JsonVal>, k: &str) -> Result<Option<f64>, String> {
    match m.get(k) {
        None | Some(JsonVal::Null) => Ok(None),
        Some(JsonVal::Num(v)) if v.is_finite() => Ok(Some(*v)),
        _ => Err(format!("field {k:?} must be a finite number")),
    }
}

#[doc = "Required boolean field `k`."]
pub fn req_bool(m: &BTreeMap<String, JsonVal>, k: &str) -> Result<bool, String> {
    match m.get(k) {
        Some(JsonVal::Bool(v)) => Ok(*v),
        _ => Err(format!("missing required boolean field {k:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_keys_and_invalid_surrogates_while_preserving_utf8() {
        let dup = r#"{"verified_by_exact_pde": false, "verified_by_exact_pde": true}"#;
        assert!(parse_json_object(dup).is_err());

        let utf8 = parse_json_object(r#"{"unit": "40 mΩ/sq · 0.28 µm", "sym": "\uD83D\uDE80"}"#)
            .expect("valid utf8 + surrogate pair");
        assert_eq!(req_str(&utf8, "unit").unwrap(), "40 mΩ/sq · 0.28 µm");
        assert_eq!(req_str(&utf8, "sym").unwrap(), "🚀");

        assert!(parse_json_object(r#"{"bad": "\uD800"}"#).is_err());
        assert!(parse_json_object(r#"{"bad": "\uDC00"}"#).is_err());
        assert!(parse_json_object(r#"{"bad": "\uD800\u0041"}"#).is_err());
        assert!(parse_json_object(r#"{"inf": 1e999}"#).is_err());
    }
}
