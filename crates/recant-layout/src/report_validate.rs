//! In-process strict RFC 8259 JSON and XML/SVG validators for layout report tests.

use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct XmlEl {
    pub(crate) name: String,
    attrs: BTreeMap<String, String>,
    children: Vec<XmlEl>,
}

impl XmlEl {
    pub(crate) fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    pub(crate) fn descendants(&self) -> Vec<&XmlEl> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect<'a>(&'a self, out: &mut Vec<&'a XmlEl>) {
        out.push(self);
        for child in &self.children {
            child.collect(out);
        }
    }
}

fn unescape_xml(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let end = rest[i..]
            .find(';')
            .ok_or_else(|| format!("bare & in {s:?}"))?;
        out.push(match &rest[i..i + end + 1] {
            "&amp;" => '&',
            "&lt;" => '<',
            "&gt;" => '>',
            "&quot;" => '"',
            "&#39;" | "&apos;" => '\'',
            ent => return Err(format!("unknown XML entity {ent}")),
        });
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

struct XmlReader<'a> {
    s: &'a str,
    at: usize,
}

impl XmlReader<'_> {
    fn rest(&self) -> &str {
        &self.s[self.at..]
    }

    fn skip_ws(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn name(&mut self) -> Result<String, String> {
        let n = self
            .rest()
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '_')))
            .unwrap_or(self.rest().len());
        if n == 0 {
            return Err(format!("expected XML name at {}", self.at));
        }
        let out = self.rest()[..n].to_string();
        self.at += n;
        Ok(out)
    }

    fn element(&mut self) -> Result<XmlEl, String> {
        if !self.rest().starts_with('<') {
            return Err(format!("expected '<' at {}", self.at));
        }
        self.at += 1;
        let name = self.name()?;
        let mut attrs = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.rest().starts_with("/>") {
                self.at += 2;
                return Ok(XmlEl {
                    name,
                    attrs,
                    children: Vec::new(),
                });
            }
            if self.rest().starts_with('>') {
                self.at += 1;
                break;
            }
            let k = self.name()?;
            if !self.rest().starts_with("=\"") {
                return Err(format!("bad attribute {k} on <{name}>"));
            }
            self.at += 2;
            let end = self.rest().find('"').ok_or("unterminated XML attribute")?;
            let raw = &self.rest()[..end];
            if raw.contains('<') {
                return Err(format!("raw '<' inside attribute {k}"));
            }
            let v = unescape_xml(raw)?;
            self.at += end + 1;
            if attrs.insert(k.clone(), v).is_some() {
                return Err(format!("duplicate XML attribute {k} on <{name}>"));
            }
        }
        let mut children = Vec::new();
        loop {
            let lt = self
                .rest()
                .find('<')
                .ok_or_else(|| format!("unclosed <{name}>"))?;
            let _ = unescape_xml(&self.rest()[..lt])?;
            self.at += lt;
            if self.rest().starts_with("</") {
                self.at += 2;
                let close = self.name()?;
                if close != name || !self.rest().starts_with('>') {
                    return Err(format!("mismatched close </{close}> for <{name}>"));
                }
                self.at += 1;
                return Ok(XmlEl {
                    name,
                    attrs,
                    children,
                });
            }
            children.push(self.element()?);
        }
    }
}

pub(crate) fn parse_svg(doc: &str) -> Result<XmlEl, String> {
    let mut r = XmlReader { s: doc, at: 0 };
    r.skip_ws();
    let root = r.element()?;
    r.skip_ws();
    if !r.rest().is_empty() {
        return Err(format!("trailing XML content at {}", r.at));
    }
    if root.name != "svg" || root.attr("xmlns") != Some("http://www.w3.org/2000/svg") {
        return Err(format!(
            "expected SVG root, got <{} xmlns={:?}>",
            root.name,
            root.attr("xmlns")
        ));
    }
    if root.descendants().iter().any(|e| e.name == "script") {
        return Err("unexpected <script> element in SVG".to_string());
    }
    Ok(root)
}

#[derive(Debug, PartialEq)]
pub(crate) enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

impl JVal {
    pub(crate) fn get(&self, key: &str) -> &JVal {
        let Self::Obj(map) = self else {
            panic!("expected JSON object for key {key:?}, got {self:?}");
        };
        map.get(key)
            .unwrap_or_else(|| panic!("missing JSON key {key:?}"))
    }

    pub(crate) fn as_str(&self) -> &str {
        let Self::Str(s) = self else {
            panic!("expected JSON string, got {self:?}");
        };
        s
    }

    pub(crate) fn as_f64(&self) -> f64 {
        let Self::Num(n) = self else {
            panic!("expected JSON number, got {self:?}");
        };
        *n
    }

    pub(crate) fn as_usize(&self) -> usize {
        let n = self.as_f64();
        assert!(
            n >= 0.0 && n.fract() == 0.0 && n < 9_007_199_254_740_992.0,
            "expected non-negative integer JSON number, got {n}"
        );
        n as usize
    }

    pub(crate) fn as_arr(&self) -> &[JVal] {
        let Self::Arr(arr) = self else {
            panic!("expected JSON array, got {self:?}");
        };
        arr
    }

    fn check_finite(&self) -> Result<usize, String> {
        match self {
            Self::Null => Ok(4),
            Self::Bool(b) => Ok(if *b { 4 } else { 5 }),
            Self::Num(n) if n.is_finite() => Ok(1),
            Self::Num(n) => Err(format!("non-finite JSON number {n}")),
            Self::Str(s) => Ok(s.len() + 2),
            Self::Arr(a) => a
                .iter()
                .try_fold(2usize, |acc, v| v.check_finite().map(|n| acc + n)),
            Self::Obj(m) => m.iter().try_fold(2usize, |acc, (k, v)| {
                v.check_finite().map(|n| acc + k.len() + 3 + n)
            }),
        }
    }
}

struct JsonReader<'a> {
    text: &'a str,
    s: &'a [u8],
    at: usize,
}

impl JsonReader<'_> {
    fn skip_ws(&mut self) {
        while self.at < self.s.len() && matches!(self.s[self.at], b' ' | b'\n' | b'\r' | b'\t') {
            self.at += 1;
        }
    }

    fn read_u16_hex(&mut self) -> Result<u16, String> {
        let bytes = self.s.get(self.at..self.at + 4).ok_or("short \\u")?;
        let hex = std::str::from_utf8(bytes).map_err(|_| "bad utf8")?;
        let code = u16::from_str_radix(hex, 16).map_err(|_| "bad \\u hex")?;
        self.at += 4;
        Ok(code)
    }

    fn parse_str(&mut self) -> Result<String, String> {
        if self.s.get(self.at) != Some(&b'"') {
            return Err("expected '\"'".to_string());
        }
        self.at += 1;
        let mut out = String::new();
        while self.at < self.s.len() {
            let b = self.s[self.at];
            self.at += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = *self.s.get(self.at).ok_or("eof in escape")?;
                    self.at += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.read_u16_hex()?;
                            let ch = if (0xD800..=0xDBFF).contains(&code) {
                                if self.s.get(self.at..self.at + 2) != Some(b"\\u") {
                                    return Err("unpaired high surrogate".to_string());
                                }
                                self.at += 2;
                                let low = self.read_u16_hex()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low surrogate".to_string());
                                }
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                char::from_u32(cp).ok_or("bad surrogate scalar")?
                            } else {
                                char::from_u32(u32::from(code)).ok_or("bad unicode scalar")?
                            };
                            out.push(ch);
                        }
                        _ => return Err(format!("unknown JSON escape \\{}", esc as char)),
                    }
                }
                0x00..=0x1f => return Err("unescaped control char in JSON".to_string()),
                0x20..=0x7f => out.push(b as char),
                _ => {
                    let ch = self.text[self.at - 1..]
                        .chars()
                        .next()
                        .ok_or("empty utf8 tail")?;
                    self.at += ch.len_utf8() - 1;
                    out.push(ch);
                }
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_num(&mut self) -> Result<f64, String> {
        let start = self.at;
        if self.s.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        match self.s.get(self.at) {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => {
                self.at += 1;
                while matches!(self.s.get(self.at), Some(b'0'..=b'9')) {
                    self.at += 1;
                }
            }
            _ => return Err(format!("invalid JSON number at {start}")),
        }
        if self.s.get(self.at) == Some(&b'.') {
            self.at += 1;
            let frac_start = self.at;
            while matches!(self.s.get(self.at), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            if self.at == frac_start {
                return Err(format!("invalid JSON fraction at {start}"));
            }
        }
        if matches!(self.s.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.s.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            let exp_start = self.at;
            while matches!(self.s.get(self.at), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            if self.at == exp_start {
                return Err(format!("invalid JSON exponent at {start}"));
            }
        }
        let tok = &self.text[start..self.at];
        let v = tok
            .parse::<f64>()
            .map_err(|_| format!("invalid JSON number {tok:?}"))?;
        if !v.is_finite() || (v == 0.0 && tok.starts_with('-')) {
            return Err(format!("disallowed JSON number {tok:?}"));
        }
        Ok(v)
    }

    fn parse_val(&mut self) -> Result<JVal, String> {
        self.skip_ws();
        let b = *self.s.get(self.at).ok_or("unexpected JSON eof")?;
        match b {
            b'"' => Ok(JVal::Str(self.parse_str()?)),
            b'{' => {
                self.at += 1;
                let mut map = BTreeMap::new();
                self.skip_ws();
                if self.s.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(JVal::Obj(map));
                }
                loop {
                    self.skip_ws();
                    let k = self.parse_str()?;
                    self.skip_ws();
                    if self.s.get(self.at) != Some(&b':') {
                        return Err("expected ':'".to_string());
                    }
                    self.at += 1;
                    let v = self.parse_val()?;
                    if map.insert(k.clone(), v).is_some() {
                        return Err(format!("duplicate JSON key {k}"));
                    }
                    self.skip_ws();
                    match self.s.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(JVal::Obj(map));
                        }
                        _ => return Err("expected ',' or '}'".to_string()),
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut arr = Vec::new();
                self.skip_ws();
                if self.s.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(JVal::Arr(arr));
                }
                loop {
                    arr.push(self.parse_val()?);
                    self.skip_ws();
                    match self.s.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(JVal::Arr(arr));
                        }
                        _ => return Err("expected ',' or ']'".to_string()),
                    }
                }
            }
            b't' if self.s[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok(JVal::Bool(true))
            }
            b'f' if self.s[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok(JVal::Bool(false))
            }
            b'n' if self.s[self.at..].starts_with(b"null") => {
                self.at += 4;
                Ok(JVal::Null)
            }
            b'-' | b'0'..=b'9' => Ok(JVal::Num(self.parse_num()?)),
            _ => Err(format!("unexpected JSON token at {}", self.at)),
        }
    }
}

pub(crate) fn parse_json(text: &str) -> Result<JVal, String> {
    let mut r = JsonReader {
        text,
        s: text.as_bytes(),
        at: 0,
    };
    let val = r.parse_val()?;
    r.skip_ws();
    if r.at != r.s.len() {
        return Err("trailing JSON tokens".to_string());
    }
    let _ = val.check_finite()?;
    Ok(val)
}
