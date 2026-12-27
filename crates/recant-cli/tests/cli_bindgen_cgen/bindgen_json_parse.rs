use crate::support::Ran;

const TOP_KEYS: [&str; 16] = [
    "schema",
    "ok",
    "status",
    "file",
    "lang",
    "name",
    "opt",
    "consts",
    "check",
    "out",
    "written",
    "drift_line",
    "burn_sites",
    "stats",
    "code",
    "diff",
];

const STATS_KEYS: [&str; 9] = [
    "procedures",
    "globals",
    "records",
    "arrays",
    "words",
    "memory",
    "consts",
    "bytes",
    "lines",
];

#[derive(Debug, PartialEq, Eq)]
pub(super) enum JVal {
    Null,
    Bool(bool),
    Int(u64),
    Str(String),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    fn as_obj(&self) -> &[(String, JVal)] {
        match self {
            JVal::Obj(entries) => entries,
            other => panic!("expected JSON object, got {other:?}"),
        }
    }

    pub(super) fn get(&self, key: &str) -> &JVal {
        self.as_obj()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .unwrap_or_else(|| panic!("missing JSON key {key:?}"))
    }

    pub(super) fn as_bool(&self) -> bool {
        match self {
            JVal::Bool(b) => *b,
            other => panic!("expected JSON bool, got {other:?}"),
        }
    }

    pub(super) fn as_u64(&self) -> u64 {
        match self {
            JVal::Int(n) => *n,
            other => panic!("expected JSON int, got {other:?}"),
        }
    }

    pub(super) fn as_str(&self) -> &str {
        match self {
            JVal::Str(s) => s,
            other => panic!("expected JSON string, got {other:?}"),
        }
    }

    pub(super) fn is_null(&self) -> bool {
        matches!(self, JVal::Null)
    }
}

struct JsonParser<'a> {
    s: &'a str,
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\r' | b'\n') = self.b.get(self.i).copied() {
            self.i += 1;
        }
    }

    fn parse(&mut self) -> JVal {
        self.skip_ws();
        match *self.b.get(self.i).expect("unexpected EOF in JSON") {
            b'{' => self.obj(),
            b'"' => JVal::Str(self.string()),
            b't' => {
                assert!(self.b[self.i..].starts_with(b"true"));
                self.i += 4;
                JVal::Bool(true)
            }
            b'f' => {
                assert!(self.b[self.i..].starts_with(b"false"));
                self.i += 5;
                JVal::Bool(false)
            }
            b'n' => {
                assert!(self.b[self.i..].starts_with(b"null"));
                self.i += 4;
                JVal::Null
            }
            _ => JVal::Int(self.int()),
        }
    }

    fn int(&mut self) -> u64 {
        let start = self.i;
        assert!(
            self.i < self.b.len() && self.b[self.i].is_ascii_digit(),
            "expected JSON integer at {}",
            self.i
        );
        if self.b[self.i] == b'0' {
            self.i += 1;
            assert!(
                self.i == self.b.len() || !self.b[self.i].is_ascii_digit(),
                "leading zero in JSON integer"
            );
        } else {
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
        }
        self.s[start..self.i].parse().unwrap()
    }

    fn hex4(&mut self) -> u16 {
        assert!(self.i + 4 <= self.b.len(), "short unicode escape");
        let bytes = &self.b[self.i..self.i + 4];
        assert!(bytes.iter().all(u8::is_ascii_hexdigit), "bad hex");
        self.i += 4;
        u16::from_str_radix(&self.s[self.i - 4..self.i], 16).unwrap()
    }

    fn unicode_escape(&mut self) -> char {
        let first = self.hex4();
        if (0xD800..=0xDBFF).contains(&first) {
            assert!(self.b[self.i..].starts_with(b"\\u"), "high pair");
            self.i += 2;
            let low = self.hex4();
            assert!((0xDC00..=0xDFFF).contains(&low), "low pair");
            let hi = u32::from(first - 0xD800) << 10;
            let lo = u32::from(low - 0xDC00);
            char::from_u32(0x10000 + (hi | lo)).expect("unicode scalar")
        } else {
            assert!(!(0xDC00..=0xDFFF).contains(&first), "low lone");
            char::from_u32(u32::from(first)).expect("unicode scalar")
        }
    }

    fn string(&mut self) -> String {
        assert_eq!(self.b.get(self.i), Some(&b'"'));
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let run_start = self.i;
            while self.i < self.b.len() {
                let c = self.b[self.i];
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.i += 1;
            }
            out.push_str(&self.s[run_start..self.i]);
            let c = *self.b.get(self.i).expect("unterminated JSON string");
            self.i += 1;
            if c == b'"' {
                return out;
            }
            if c == b'\\' {
                let esc = *self.b.get(self.i).expect("truncated escape");
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'u' => out.push(self.unicode_escape()),
                    other => panic!("invalid JSON escape \\{}", other as char),
                }
            } else {
                panic!("unescaped control byte 0x{c:02x}");
            }
        }
        panic!("unterminated JSON string");
    }

    fn obj(&mut self) -> JVal {
        self.i += 1;
        let mut out: Vec<(String, JVal)> = Vec::new();
        self.skip_ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return JVal::Obj(out);
        }
        loop {
            self.skip_ws();
            let k = self.string();
            assert!(!out.iter().any(|(prev, _)| prev == &k), "duplicate key {k}");
            self.skip_ws();
            assert_eq!(self.b.get(self.i), Some(&b':'));
            self.i += 1;
            let v = self.parse();
            out.push((k, v));
            self.skip_ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return JVal::Obj(out);
                }
                other => panic!("unexpected byte in JSON object: {other:?}"),
            }
        }
    }
}

pub(super) fn parse_json(r: &Ran) -> JVal {
    assert_eq!(r.out.matches('\n').count(), 1, "{r:?}");
    assert!(r.out.ends_with('\n'), "{r:?}");
    let mut p = JsonParser {
        s: &r.out,
        b: r.out.as_bytes(),
        i: 0,
    };
    let v = p.parse();
    p.skip_ws();
    assert_eq!(p.i, p.b.len(), "trailing JSON: {r:?}");
    let keys: Vec<&str> = v.as_obj().iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, TOP_KEYS, "{r:?}");
    assert_eq!(v.get("schema").as_str(), "recant.bindgen.v1");
    let stats_keys: Vec<&str> = v
        .get("stats")
        .as_obj()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(stats_keys, STATS_KEYS, "{r:?}");
    let status = v.get("status").as_str();
    assert_eq!(
        v.get("ok").as_bool(),
        matches!(status, "generated" | "written" | "up-to-date"),
        "{r:?}"
    );
    v
}
