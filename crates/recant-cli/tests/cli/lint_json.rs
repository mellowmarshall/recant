#[derive(Debug)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Int(i128),
    Float,
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub(crate) fn field(&self, key: &str) -> &Json {
        match self {
            Json::Obj(fs) => fs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .unwrap_or_else(|| panic!("missing key `{key}` in {self:?}")),
            _ => panic!("expected object for `{key}`, got {self:?}"),
        }
    }

    pub(crate) fn has_keys(&self, want: &[&str]) -> bool {
        let Json::Obj(fs) = self else {
            return false;
        };
        fs.len() == want.len() && want.iter().all(|k| fs.iter().any(|(n, _)| n == k))
    }

    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    pub(crate) fn as_bool(&self) -> bool {
        match *self {
            Json::Bool(b) => b,
            _ => panic!("expected bool, got {self:?}"),
        }
    }

    pub(crate) fn as_i64(&self) -> i64 {
        match *self {
            Json::Int(n) => i64::try_from(n).expect("json int out of i64 range"),
            _ => panic!("expected int, got {self:?}"),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Json::Str(s) => s,
            _ => panic!("expected string, got {self:?}"),
        }
    }

    pub(crate) fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(xs) => xs,
            _ => panic!("expected array, got {self:?}"),
        }
    }
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn parse_hex4(s: &str, start: usize) -> u16 {
    let b = s.as_bytes();
    assert!(
        start + 4 <= b.len() && b[start..start + 4].iter().all(u8::is_ascii_hexdigit),
        "bad unicode escape in {s}"
    );
    u16::from_str_radix(&s[start..start + 4], 16).unwrap()
}

fn parse_str(s: &str, i: &mut usize) -> String {
    let b = s.as_bytes();
    assert!(*i < b.len() && b[*i] == b'"', "expected string in {s}");
    *i += 1;
    let mut out = String::new();
    let mut start = *i;
    while *i < b.len() && b[*i] != b'"' {
        assert!(b[*i] >= 0x20, "control char in json string: {s}");
        if b[*i] == b'\\' {
            out.push_str(&s[start..*i]);
            *i += 1;
            assert!(*i < b.len(), "truncated json escape: {s}");
            match b[*i] {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'b' => out.push('\u{0008}'),
                b'f' => out.push('\u{000c}'),
                b'u' => {
                    let hi = parse_hex4(s, *i + 1);
                    *i += 4;
                    let cp = if (0xD800..=0xDBFF).contains(&hi) {
                        assert!(b[*i + 1..].starts_with(b"\\u"), "lone surrogate: {s}");
                        let lo = parse_hex4(s, *i + 3);
                        assert!((0xDC00..=0xDFFF).contains(&lo), "bad surrogate: {s}");
                        *i += 6;
                        0x10000 + (u32::from(hi - 0xD800) << 10) + u32::from(lo - 0xDC00)
                    } else {
                        u32::from(hi)
                    };
                    out.push(char::from_u32(cp).expect("bad unicode scalar"));
                }
                other => panic!("bad json escape byte {other} in {s}"),
            }
            *i += 1;
            start = *i;
        } else {
            *i += 1;
        }
    }
    assert!(*i < b.len() && b[*i] == b'"', "unterminated string in {s}");
    out.push_str(&s[start..*i]);
    *i += 1;
    out
}

fn parse_num(s: &str, i: &mut usize) -> Json {
    let b = s.as_bytes();
    let start = *i;
    if b[*i] == b'-' {
        *i += 1;
    }
    if *i < b.len() && b[*i] == b'0' {
        *i += 1;
        assert!(
            !b.get(*i).is_some_and(u8::is_ascii_digit),
            "leading zero in json number: {s}"
        );
    } else {
        let digits = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        assert!(*i > digits, "bad json number: {s}");
    }
    let mut is_float = false;
    if *i < b.len() && b[*i] == b'.' {
        is_float = true;
        *i += 1;
        let frac = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        assert!(*i > frac, "bad json fraction: {s}");
    }
    if *i < b.len() && matches!(b[*i], b'e' | b'E') {
        is_float = true;
        *i += 1;
        if *i < b.len() && matches!(b[*i], b'+' | b'-') {
            *i += 1;
        }
        let exp = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        assert!(*i > exp, "bad json exponent: {s}");
    }
    let raw = &s[start..*i];
    if !is_float && let Ok(n) = raw.parse::<i128>() {
        return Json::Int(n);
    }
    let v: f64 = raw.parse().unwrap();
    assert!(v.is_finite(), "non-finite json number: {raw}");
    Json::Float
}

fn parse_val(s: &str, i: &mut usize) -> Json {
    let b = s.as_bytes();
    skip_ws(b, i);
    assert!(*i < b.len(), "unexpected end of json: {s}");
    match b[*i] {
        b'{' => {
            *i += 1;
            let mut fs = Vec::new();
            skip_ws(b, i);
            assert!(*i < b.len(), "unterminated object: {s}");
            if b[*i] == b'}' {
                *i += 1;
                return Json::Obj(fs);
            }
            loop {
                skip_ws(b, i);
                let k = parse_str(s, i);
                skip_ws(b, i);
                assert!(*i < b.len() && b[*i] == b':', "expected `:` in {s}");
                *i += 1;
                let v = parse_val(s, i);
                fs.push((k, v));
                skip_ws(b, i);
                assert!(*i < b.len(), "unterminated object: {s}");
                if b[*i] == b',' {
                    *i += 1;
                } else {
                    assert_eq!(b[*i], b'}', "expected `}}` in {s}");
                    *i += 1;
                    return Json::Obj(fs);
                }
            }
        }
        b'[' => {
            *i += 1;
            let mut xs = Vec::new();
            skip_ws(b, i);
            assert!(*i < b.len(), "unterminated array: {s}");
            if b[*i] == b']' {
                *i += 1;
                return Json::Arr(xs);
            }
            loop {
                xs.push(parse_val(s, i));
                skip_ws(b, i);
                assert!(*i < b.len(), "unterminated array: {s}");
                if b[*i] == b',' {
                    *i += 1;
                } else {
                    assert_eq!(b[*i], b']', "expected `]` in {s}");
                    *i += 1;
                    return Json::Arr(xs);
                }
            }
        }
        b'"' => Json::Str(parse_str(s, i)),
        b't' => {
            assert!(b[*i..].starts_with(b"true"), "bad literal: {s}");
            *i += 4;
            Json::Bool(true)
        }
        b'f' => {
            assert!(b[*i..].starts_with(b"false"), "bad literal: {s}");
            *i += 5;
            Json::Bool(false)
        }
        b'n' => {
            assert!(b[*i..].starts_with(b"null"), "bad literal: {s}");
            *i += 4;
            Json::Null
        }
        b'-' | b'0'..=b'9' => parse_num(s, i),
        other => panic!("unexpected json byte {other} in {s}"),
    }
}

pub(crate) fn parse_json(text: &str) -> Json {
    let mut i = 0usize;
    let out = parse_val(text, &mut i);
    skip_ws(text.as_bytes(), &mut i);
    assert_eq!(i, text.len(), "trailing json: {text}");
    out
}
