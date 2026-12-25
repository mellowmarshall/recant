use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

pub(crate) trait IntoNumber {
    fn into_json(self) -> Json;
}

macro_rules! impl_widening_number {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoNumber for $ty {
                fn into_json(self) -> Json {
                    Json::Int(i64::from(self))
                }
            }
        )*
    };
}

macro_rules! impl_checked_number {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoNumber for $ty {
                fn into_json(self) -> Json {
                    match i64::try_from(self) {
                        Ok(value) => Json::Int(value),
                        Err(_) => Json::Number(self.to_string()),
                    }
                }
            }
        )*
    };
}

impl IntoNumber for i64 {
    fn into_json(self) -> Json {
        Json::Int(self)
    }
}

impl_widening_number!(i8, i16, i32, u8, u16, u32);
impl_checked_number!(i128, isize, u64, u128, usize);

pub(crate) fn object<const N: usize>(items: [(&str, Json); N]) -> Json {
    Json::Object(
        items
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
    )
}

pub(crate) fn string(value: impl Into<String>) -> Json {
    Json::String(value.into())
}

pub(crate) fn number(value: impl IntoNumber) -> Json {
    value.into_json()
}

fn fmt_i64(value: i64, buf: &mut [u8; 20]) -> &str {
    let neg = value < 0;
    let mut n = value.unsigned_abs();
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if neg {
        i -= 1;
        buf[i] = b'-';
    }
    std::str::from_utf8(&buf[i..]).unwrap()
}

fn write_string(out: &mut String, value: &str) {
    out.push('"');
    let mut start = 0;
    for (index, &byte) in value.as_bytes().iter().enumerate() {
        let escaped = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            0..=0x1f => {
                out.push_str(&value[start..index]);
                let _ = write!(out, "\\u{byte:04x}");
                start = index + 1;
                continue;
            }
            _ => continue,
        };
        out.push_str(&value[start..index]);
        out.push_str(escaped);
        start = index + 1;
    }
    out.push_str(&value[start..]);
    out.push('"');
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(values) => values.get(key),
            _ => None,
        }
    }

    pub(crate) fn str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    pub(crate) fn integer<T: std::str::FromStr>(&self) -> Option<T> {
        match self {
            Self::Int(value) => {
                let mut buf = [0u8; 20];
                fmt_i64(*value, &mut buf).parse().ok()
            }
            Self::Number(value) => value.parse().ok(),
            _ => None,
        }
    }

    pub(crate) fn encode(&self) -> String {
        let mut out = String::with_capacity(256);
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Int(value) => {
                let mut buf = [0u8; 20];
                out.push_str(fmt_i64(*value, &mut buf));
            }
            Self::Number(value) => out.push_str(value),
            Self::String(value) => write_string(out, value),
            Self::Array(values) => {
                out.reserve(values.len() * 2 + 2);
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    value.write(out);
                }
                out.push(']');
            }
            Self::Object(values) => {
                out.push('{');
                for (index, (key, value)) in values.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    write_string(out, key);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

pub(crate) fn parse(input: &[u8]) -> Option<Json> {
    let text = std::str::from_utf8(input).ok()?;
    let mut parser = Parser { rest: text };
    let value = parser.value(0)?;
    parser.whitespace();
    parser.rest.is_empty().then_some(value)
}

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn whitespace(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\r', '\n', '\t']);
    }

    fn take(&mut self, value: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(value) {
            self.rest = rest;
            return true;
        }
        false
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.rest.chars().next()?;
        self.rest = &self.rest[ch.len_utf8()..];
        Some(ch)
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 128 {
            return None;
        }
        self.whitespace();
        match self.rest.as_bytes().first()? {
            b'n' if self.take("null") => Some(Json::Null),
            b't' if self.take("true") => Some(Json::Bool(true)),
            b'f' if self.take("false") => Some(Json::Bool(false)),
            b'"' => self.quoted().map(Json::String),
            b'[' => self.list("]", depth, Self::value).map(Json::Array),
            b'{' => self
                .list("}", depth, Self::member)
                .map(|items| Json::Object(items.into_iter().collect())),
            b'-' | b'0'..=b'9' => self.numeric(),
            _ => None,
        }
    }

    fn list<T>(
        &mut self,
        end: &str,
        depth: usize,
        item: fn(&mut Self, usize) -> Option<T>,
    ) -> Option<Vec<T>> {
        self.next()?;
        self.whitespace();
        let mut values = Vec::new();
        if self.take(end) {
            return Some(values);
        }
        loop {
            self.whitespace();
            values.push(item(self, depth + 1)?);
            self.whitespace();
            if self.take(end) {
                return Some(values);
            }
            if !self.take(",") {
                return None;
            }
        }
    }

    fn member(&mut self, depth: usize) -> Option<(String, Json)> {
        let key = self.quoted()?;
        self.whitespace();
        if !self.take(":") {
            return None;
        }
        Some((key, self.value(depth)?))
    }

    fn quoted(&mut self) -> Option<String> {
        if !self.take("\"") {
            return None;
        }
        let mut value = String::new();
        loop {
            let length = self
                .rest
                .bytes()
                .take_while(|b| *b >= 32 && *b != b'"' && *b != b'\\')
                .count();
            value.push_str(&self.rest[..length]);
            self.rest = &self.rest[length..];
            match self.next()? {
                '"' => return Some(value),
                '\\' => value.push(match self.next()? {
                    c @ ('"' | '\\' | '/') => c,
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => self.unicode()?,
                    _ => return None,
                }),
                _ => return None,
            }
        }
    }

    fn hex_quad(&mut self) -> Option<u16> {
        let value = self.rest.get(..4)?;
        if !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.rest = &self.rest[4..];
        u16::from_str_radix(value, 16).ok()
    }

    fn unicode(&mut self) -> Option<char> {
        let high = self.hex_quad()?;
        if !(0xd800..=0xdbff).contains(&high) {
            return char::from_u32(high.into());
        }
        if !self.take("\\u") {
            return None;
        }
        let low = self.hex_quad()?;
        if !(0xdc00..=0xdfff).contains(&low) {
            return None;
        }
        char::from_u32(0x10000 + ((u32::from(high) - 0xd800) << 10) + u32::from(low) - 0xdc00)
    }

    fn digits(&mut self) -> Option<()> {
        let length = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        self.rest = &self.rest[length..];
        (length != 0).then_some(())
    }

    fn numeric(&mut self) -> Option<Json> {
        let start = self.rest;
        let neg = self.take("-");
        let zero = self.take("0");
        if !zero {
            self.digits()?;
        }
        let frac = if self.take(".") {
            self.digits()?;
            true
        } else {
            false
        };
        let exp = if self.take("e") || self.take("E") {
            if !self.take("-") {
                self.take("+");
            }
            self.digits()?;
            true
        } else {
            false
        };
        let raw = &start[..start.len() - self.rest.len()];
        if !frac
            && !exp
            && !(neg && zero)
            && let Ok(value) = raw.parse::<i64>()
        {
            return Some(Json::Int(value));
        }
        Some(Json::Number(raw.into()))
    }
}
