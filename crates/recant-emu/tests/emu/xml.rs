//! Strict XML 1.0 well-formedness parser for emulator SVG export tests.

use std::collections::BTreeMap;

type Res<T> = Result<T, &'static str>;

const MAX_DEPTH: usize = 256;

pub(crate) struct El {
    pub(crate) name: String,
    pub(crate) attrs: BTreeMap<String, String>,
    pub(crate) children: Vec<El>,
    pub(crate) text: String,
}

impl El {
    pub(crate) fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    pub(crate) fn all(&self) -> Vec<&El> {
        let mut out = vec![self];
        self.children.iter().for_each(|c| out.extend(c.all()));
        out
    }

    pub(crate) fn find(&self, name: &str) -> Vec<&El> {
        self.all().into_iter().filter(|e| e.name == name).collect()
    }
}

fn is_xml_char(c: char) -> bool {
    matches!(
        c as u32,
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn is_name_start(c: char) -> bool {
    matches!(
        c as u32,
        0x3A | 0x41..=0x5A
            | 0x5F
            | 0x61..=0x7A
            | 0xC0..=0xD6
            | 0xD8..=0xF6
            | 0xF8..=0x2FF
            | 0x370..=0x37D
            | 0x37F..=0x1FFF
            | 0x200C..=0x200D
            | 0x2070..=0x218F
            | 0x2C00..=0x2FEF
            | 0x3001..=0xD7FF
            | 0xF900..=0xFDCF
            | 0xFDF0..=0xFFFD
            | 0x10000..=0xEFFFF
    )
}

fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(
            c as u32,
            0x2D | 0x2E | 0x30..=0x39 | 0xB7 | 0x0300..=0x036F | 0x203F..=0x2040
        )
}

fn skip_ws(s: &mut &str) -> usize {
    let n = s
        .char_indices()
        .find(|&(_, c)| !is_ws(c))
        .map_or(s.len(), |(i, _)| i);
    *s = &s[n..];
    n
}

fn take_name(s: &mut &str) -> Res<String> {
    let mut chars = s.char_indices();
    let Some((_, first)) = chars.next() else {
        return Err("name");
    };
    if !is_name_start(first) {
        return Err("name");
    }
    let end = chars
        .find(|&(_, c)| !is_name_char(c))
        .map_or(s.len(), |(i, _)| i);
    let name = s[..end].to_string();
    *s = &s[end..];
    Ok(name)
}

fn unescape(mut rest: &str) -> Res<String> {
    let mut out = String::with_capacity(rest.len());
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find(';').ok_or("bare &")?;
        let ent = &after[..end];
        let ch = match ent {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let num = ent.strip_prefix('#').ok_or("entity")?;
                let cp = if let Some(hex) = num.strip_prefix('x') {
                    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err("entity");
                    }
                    u32::from_str_radix(hex, 16)
                } else {
                    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("entity");
                    }
                    num.parse::<u32>()
                }
                .map_err(|_| "entity")?;
                char::from_u32(cp)
                    .filter(|&c| is_xml_char(c))
                    .ok_or("char")?
            }
        };
        out.push(ch);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn skip_comment(s: &mut &str) -> Res<()> {
    *s = s.strip_prefix("<!--").ok_or("comment")?;
    let end = s.find("-->").ok_or("comment")?;
    let body = &s[..end];
    if body.contains("--") || body.ends_with('-') {
        return Err("comment --");
    }
    *s = &s[end + 3..];
    Ok(())
}

fn skip_pi(s: &mut &str) -> Res<()> {
    *s = s.strip_prefix("<?").ok_or("pi")?;
    let target = take_name(s)?;
    if target.eq_ignore_ascii_case("xml") {
        return Err("xml decl");
    }
    if let Some(rest) = s.strip_prefix("?>") {
        *s = rest;
        return Ok(());
    }
    if skip_ws(s) == 0 {
        return Err("pi ws");
    }
    let end = s.find("?>").ok_or("pi")?;
    *s = &s[end + 2..];
    Ok(())
}

fn skip_xml_decl(s: &mut &str) -> Res<()> {
    let Some(mut rest) = s.strip_prefix("<?xml") else {
        return Ok(());
    };
    if skip_ws(&mut rest) == 0 {
        return Err("xml decl");
    }
    let end = rest.find("?>").ok_or("xml decl")?;
    let mut inner = &rest[..end];
    let mut seen = Vec::new();
    while !inner.is_empty() {
        let k = take_name(&mut inner)?;
        skip_ws(&mut inner);
        inner = inner.strip_prefix('=').ok_or("xml decl")?;
        skip_ws(&mut inner);
        let q = inner
            .chars()
            .next()
            .filter(|&c| c == '"' || c == '\'')
            .ok_or("xml decl")?;
        inner = &inner[1..];
        let (v, tail) = inner.split_once(q).ok_or("xml decl")?;
        seen.push((k, v));
        inner = tail;
        if !inner.is_empty() && skip_ws(&mut inner) == 0 {
            return Err("xml decl");
        }
    }
    let mut idx = 0;
    if seen.get(idx).map(|(k, v)| (k.as_str(), *v)) != Some(("version", "1.0")) {
        return Err("xml version");
    }
    idx += 1;
    if let Some((k, v)) = seen.get(idx)
        && k == "encoding"
    {
        let valid = v.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !valid {
            return Err("xml encoding");
        }
        idx += 1;
    }
    if let Some((k, v)) = seen.get(idx)
        && k == "standalone"
    {
        if !matches!(*v, "yes" | "no") {
            return Err("xml standalone");
        }
        idx += 1;
    }
    if idx != seen.len() {
        return Err("xml decl");
    }
    *s = &rest[end + 2..];
    Ok(())
}

fn skip_misc(s: &mut &str) -> Res<()> {
    loop {
        skip_ws(s);
        if s.starts_with("<!--") {
            skip_comment(s)?;
        } else if s.starts_with("<?") {
            skip_pi(s)?;
        } else {
            return Ok(());
        }
    }
}

fn element(s: &mut &str, depth: usize) -> Res<El> {
    if depth > MAX_DEPTH {
        return Err("depth");
    }
    *s = s.strip_prefix('<').ok_or("<")?;
    let (name, mut attrs) = (take_name(s)?, BTreeMap::new());
    let (mut children, mut text) = (Vec::new(), String::new());
    let self_closing = loop {
        let had_ws = skip_ws(s) > 0;
        if let Some(rest) = s.strip_prefix("/>") {
            *s = rest;
            break true;
        }
        if let Some(rest) = s.strip_prefix('>') {
            *s = rest;
            break false;
        }
        if !had_ws {
            return Err("attr ws");
        }
        let k = take_name(s)?;
        skip_ws(s);
        *s = s.strip_prefix('=').ok_or("=")?;
        skip_ws(s);
        let q = s
            .chars()
            .next()
            .filter(|&c| c == '"' || c == '\'')
            .ok_or("quote")?;
        *s = &s[1..];
        let (raw, rest) = s.split_once(q).ok_or("attr")?;
        if raw.contains('<') {
            return Err("raw <");
        }
        *s = rest;
        if attrs.insert(k, unescape(raw)?).is_some() {
            return Err("dup");
        }
    };
    if !self_closing {
        loop {
            let lt = s.find('<').ok_or("unclosed")?;
            let chunk = &s[..lt];
            if chunk.contains("]]>") {
                return Err("]]>");
            }
            text.push_str(&unescape(chunk)?);
            *s = &s[lt..];
            if let Some(rest) = s.strip_prefix("</") {
                *s = rest;
                let close = take_name(s)?;
                skip_ws(s);
                *s = s.strip_prefix('>').ok_or(">")?;
                if close != name {
                    return Err("mismatch");
                }
                break;
            }
            if s.starts_with("<!--") {
                skip_comment(s)?;
            } else if let Some(rest) = s.strip_prefix("<![CDATA[") {
                let end = rest.find("]]>").ok_or("cdata")?;
                text.push_str(&rest[..end]);
                *s = &rest[end + 3..];
            } else if s.starts_with("<?") {
                skip_pi(s)?;
            } else {
                children.push(element(s, depth + 1)?);
            }
        }
    }
    Ok(El {
        name,
        attrs,
        children,
        text,
    })
}

pub(crate) fn parse(mut doc: &str) -> Res<El> {
    if doc.chars().any(|c| !is_xml_char(c)) {
        return Err("illegal char");
    }
    skip_xml_decl(&mut doc)?;
    skip_misc(&mut doc)?;
    let root = element(&mut doc, 0)?;
    skip_misc(&mut doc)?;
    doc.is_empty().then_some(root).ok_or("tail")
}

#[test]
fn xml_validator_rejects_malformed_and_forbidden_xml() {
    for bad in [
        "<svg>\0</svg>",
        "<svg>\x01</svg>",
        "<svg>\x0b</svg>",
        "<svg>\u{fffe}</svg>",
        "<svg>\u{ffff}</svg>",
        "<svg>&#0;</svg>",
        "<svg>&#x0;</svg>",
        "<svg>&#1;</svg>",
        "<svg>&#x1F;</svg>",
        "<svg>&#xFFFE;</svg>",
        "<svg>&#xFFFF;</svg>",
        "<svg>&#X41;</svg>",
        "<svg a=\"1\" a=\"2\"/>",
        "<svg a=\"1\"b=\"2\"/>",
        "<svg a=1/>",
        "<svg a=\"<\"/>",
        "<svg a=\"&\"/>",
        "<1svg/>",
        "<-svg/>",
        "<svg 1=\"a\"/>",
        "<svg><g></svg>",
        "<svg",
        "<svg><!-- bad -- comment --></svg>",
        "<svg><!-- bad ---></svg>",
        "<svg><!-- unterminated",
        "<svg><![CDATA[unterminated",
        "<svg>]]></svg>",
        "<svg><?pi unterminated",
        " <?xml version=\"1.0\"?><svg/>",
        "<svg/><svg/>",
        "<svg/>junk",
    ] {
        assert!(parse(bad).is_err(), "accepted {bad:?}");
    }
    let ok = parse("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- ok --><svg a='1' b=\"&#39;&amp;\"><![CDATA[<raw>]]></svg>").unwrap();
    assert_eq!(ok.attr("a"), Some("1"));
    assert_eq!(ok.attr("b"), Some("'&"));
    assert_eq!(ok.text, "<raw>");
}
