use std::collections::BTreeMap;

type Res<T> = Result<T, &'static str>;
const WS: [char; 4] = [' ', '\t', '\n', '\r'];

#[derive(Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

macro_rules! unpack {
    ($f:ident, $v:ident, $t:ty) => {
        pub(crate) fn $f(&self) -> $t {
            match self {
                Json::$v(x) => x,
                _ => panic!("{self:?}"),
            }
        }
    };
    ($f:ident, $t:ty) => {
        pub(crate) fn $f(&self) -> $t {
            match self {
                Json::Num(s) => s.parse().unwrap(),
                _ => panic!("{self:?}"),
            }
        }
    };
}

impl Json {
    pub(crate) fn get(&self, k: &str) -> &Json {
        &self.as_obj()[k]
    }
    pub(crate) fn opt(&self, k: &str) -> Option<&Json> {
        self.as_obj().get(k)
    }
    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }
    pub(crate) fn as_bool(&self) -> bool {
        match self {
            Json::Bool(b) => *b,
            _ => panic!("{self:?}"),
        }
    }
    unpack!(as_str, Str, &str);
    unpack!(as_arr, Arr, &[Json]);
    unpack!(as_obj, Obj, &BTreeMap<String, Json>);
    unpack!(as_f64, f64);
    unpack!(as_u64, u64);
    unpack!(as_u128, u128);
}

pub(crate) fn same(a: &str, b: f64) {
    let fa: f64 = a.parse().unwrap();
    assert!(
        fa.is_finite() && b.is_finite() && fa.to_bits() == b.to_bits(),
        "{a} vs {b}"
    );
}

fn digs(s: &mut &str) -> Res<()> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0).then(|| *s = &s[n..]).ok_or("digit")
}

fn hex4(s: &mut &str) -> Res<u16> {
    let h = s
        .get(..4)
        .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("u")?;
    *s = &s[4..];
    u16::from_str_radix(h, 16).map_err(|_| "u")
}

fn parse_str(s: &mut &str) -> Res<String> {
    *s = s.strip_prefix('"').ok_or("quote")?;
    let mut out = String::new();
    while let Some(c) = s.chars().next() {
        *s = &s[c.len_utf8()..];
        match c {
            '"' => return Ok(out),
            '\0'..='\x1f' => return Err("ctrl"),
            '\\' => {
                let e = s.chars().next().ok_or("eof")?;
                *s = &s[e.len_utf8()..];
                if let Some(i) = "\"\\/bfnrt".find(e) {
                    out.push(b"\"\\/\x08\x0c\n\r\t"[i] as char);
                } else if e == 'u' {
                    let hi = hex4(s)?;
                    let cp = if (0xD800..=0xDBFF).contains(&hi) {
                        *s = s.strip_prefix("\\u").ok_or("sur")?;
                        let lo = hex4(s)?;
                        if !(0xDC00..=0xDFFF).contains(&lo) {
                            return Err("sur");
                        }
                        0x10000 + ((u32::from(hi) - 0xD800) << 10) + (u32::from(lo) - 0xDC00)
                    } else {
                        u32::from(hi)
                    };
                    out.push(char::from_u32(cp).ok_or("sur")?);
                } else {
                    return Err("esc");
                }
            }
            _ => out.push(c),
        }
    }
    Err("eof")
}

fn seq(s: &mut &str, end: char, mut f: impl FnMut(&mut &str) -> Res<()>) -> Res<()> {
    *s = s.trim_start_matches(WS);
    if let Some(r) = s.strip_prefix(end) {
        *s = r;
        return Ok(());
    }
    loop {
        *s = s.trim_start_matches(WS);
        f(s)?;
        *s = s.trim_start_matches(WS);
        if let Some(r) = s.strip_prefix(',') {
            *s = r;
        } else {
            *s = s.strip_prefix(end).ok_or("delim")?;
            return Ok(());
        }
    }
}

fn parse_val(s: &mut &str) -> Res<Json> {
    *s = s.trim_start_matches(WS);
    if let Some(r) = s.strip_prefix('{') {
        *s = r;
        let mut m = BTreeMap::new();
        seq(s, '}', |s| {
            let k = parse_str(s)?;
            *s = s.trim_start_matches(WS).strip_prefix(':').ok_or(":")?;
            m.insert(k, parse_val(s)?)
                .is_none()
                .then_some(())
                .ok_or("dup")
        })?;
        return Ok(Json::Obj(m));
    }
    if let Some(r) = s.strip_prefix('[') {
        *s = r;
        let mut a = Vec::new();
        seq(s, ']', |s| {
            a.push(parse_val(s)?);
            Ok(())
        })?;
        return Ok(Json::Arr(a));
    }
    if s.starts_with('"') {
        return parse_str(s).map(Json::Str);
    }
    for (lit, out) in [
        ("true", Json::Bool(true)),
        ("false", Json::Bool(false)),
        ("null", Json::Null),
    ] {
        if let Some(r) = s.strip_prefix(lit) {
            *s = r;
            return Ok(out);
        }
    }
    let orig = *s;
    *s = s.strip_prefix('-').unwrap_or(s);
    if let Some(r) = s.strip_prefix('0') {
        *s = r;
    } else {
        digs(s)?;
    }
    if let Some(r) = s.strip_prefix('.') {
        *s = r;
        digs(s)?;
    }
    if let Some(r) = s.strip_prefix(['e', 'E']) {
        *s = r.strip_prefix(['+', '-']).unwrap_or(r);
        digs(s)?;
    }
    let slice = &orig[..orig.len() - s.len()];
    slice
        .parse::<f64>()
        .is_ok_and(f64::is_finite)
        .then(|| Json::Num(slice.into()))
        .ok_or("inf")
}

pub(crate) fn parse_strict(mut src: &str) -> Res<Json> {
    let v = parse_val(&mut src)?;
    src.trim_start_matches(WS)
        .is_empty()
        .then_some(v)
        .ok_or("tail")
}
