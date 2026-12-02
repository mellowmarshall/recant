use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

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

pub(crate) fn number(value: impl std::fmt::Display) -> Json {
    Json::Number(value.to_string())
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
            Self::Number(value) => value.parse().ok(),
            _ => None,
        }
    }

    pub(crate) fn encode(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(value) => out.push_str(value),
            Self::String(value) => out.push_str(&recant_syntax::render::string(value)),
            Self::Array(values) => {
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
                    out.push_str(&recant_syntax::render::string(key));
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
        self.take("-");
        if !self.take("0") {
            self.digits()?;
        }
        if self.take(".") {
            self.digits()?;
        }
        if self.take("e") || self.take("E") {
            if !self.take("-") {
                self.take("+");
            }
            self.digits()?;
        }
        Some(number(&start[..start.len() - self.rest.len()]))
    }
}
