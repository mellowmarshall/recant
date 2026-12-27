//! Strict XML 1.0 parser and JUnit validator for `recant test --format junit`.

use std::collections::BTreeMap;

const MAX_DEPTH: usize = 64;

pub(crate) struct JunitCase {
    pub(crate) name: String,
    pub(crate) classname: String,
    pub(crate) skipped: Option<String>,
    pub(crate) failure: Option<(String, String)>,
}

pub(crate) struct JunitSuite {
    pub(crate) failures: usize,
    pub(crate) skipped: usize,
    pub(crate) cases: Vec<JunitCase>,
}

struct XmlEl {
    name: String,
    attrs: BTreeMap<String, String>,
    children: Vec<XmlEl>,
    text: String,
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

fn take_name(s: &mut &str) -> Result<String, String> {
    let mut chars = s.char_indices();
    let Some((_, first)) = chars.next() else {
        return Err("expected XML name".into());
    };
    if !is_name_start(first) {
        return Err(format!("invalid XML name start {first:?}"));
    }
    let end = chars
        .find(|&(_, c)| !is_name_char(c))
        .map_or(s.len(), |(i, _)| i);
    let name = s[..end].to_string();
    *s = &s[end..];
    Ok(name)
}

fn unescape(mut rest: &str) -> Result<String, String> {
    let mut out = String::with_capacity(rest.len());
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find(';').ok_or("unterminated XML entity")?;
        let ent = &after[..end];
        let ch = match ent {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let num = ent
                    .strip_prefix('#')
                    .ok_or_else(|| format!("unknown XML entity &{ent};"))?;
                let cp = if let Some(hex) = num.strip_prefix('x') {
                    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(format!("invalid XML char ref &{ent};"));
                    }
                    u32::from_str_radix(hex, 16)
                } else {
                    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(format!("invalid XML char ref &{ent};"));
                    }
                    num.parse::<u32>()
                }
                .map_err(|_| format!("invalid XML char ref &{ent};"))?;
                char::from_u32(cp)
                    .filter(|&c| is_xml_char(c))
                    .ok_or_else(|| format!("illegal XML 1.0 char ref &{ent};"))?
            }
        };
        out.push(ch);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn skip_comment(s: &mut &str) -> Result<(), String> {
    *s = s.strip_prefix("<!--").ok_or("expected comment")?;
    let end = s.find("-->").ok_or("unterminated XML comment")?;
    let body = &s[..end];
    if body.contains("--") || body.ends_with('-') {
        return Err("illegal '--' inside XML comment".into());
    }
    *s = &s[end + 3..];
    Ok(())
}

fn skip_pi(s: &mut &str) -> Result<(), String> {
    *s = s.strip_prefix("<?").ok_or("expected PI")?;
    let target = take_name(s)?;
    if target.eq_ignore_ascii_case("xml") {
        return Err("misplaced XML declaration".into());
    }
    if let Some(rest) = s.strip_prefix("?>") {
        *s = rest;
        return Ok(());
    }
    if skip_ws(s) == 0 {
        return Err("missing whitespace in XML PI".into());
    }
    let end = s.find("?>").ok_or("unterminated XML PI")?;
    *s = &s[end + 2..];
    Ok(())
}

fn skip_xml_decl(s: &mut &str) -> Result<(), String> {
    let Some(mut rest) = s.strip_prefix("<?xml") else {
        return Ok(());
    };
    if skip_ws(&mut rest) == 0 {
        return Err("malformed XML declaration".into());
    }
    let end = rest.find("?>").ok_or("unterminated XML declaration")?;
    let mut inner = &rest[..end];
    let mut seen = Vec::new();
    while !inner.is_empty() {
        let k = take_name(&mut inner)?;
        skip_ws(&mut inner);
        inner = inner.strip_prefix('=').ok_or("malformed XML declaration")?;
        skip_ws(&mut inner);
        let q = inner
            .chars()
            .next()
            .filter(|&c| c == '"' || c == '\'')
            .ok_or("unquoted XML declaration attribute")?;
        inner = &inner[1..];
        let (v, tail) = inner
            .split_once(q)
            .ok_or("unterminated XML declaration attribute")?;
        seen.push((k, v));
        inner = tail;
        if !inner.is_empty() && skip_ws(&mut inner) == 0 {
            return Err("missing whitespace in XML declaration".into());
        }
    }
    let mut idx = 0;
    if seen.get(idx).map(|(k, v)| (k.as_str(), *v)) != Some(("version", "1.0")) {
        return Err("XML declaration must specify version 1.0".into());
    }
    idx += 1;
    if let Some((k, v)) = seen.get(idx)
        && k == "encoding"
    {
        let valid = v.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !valid {
            return Err("invalid XML encoding".into());
        }
        idx += 1;
    }
    if let Some((k, v)) = seen.get(idx)
        && k == "standalone"
    {
        if !matches!(*v, "yes" | "no") {
            return Err("invalid XML standalone value".into());
        }
        idx += 1;
    }
    if idx != seen.len() {
        return Err("unexpected attribute in XML declaration".into());
    }
    *s = &rest[end + 2..];
    Ok(())
}

fn skip_misc(s: &mut &str) -> Result<(), String> {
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

fn parse_element(s: &mut &str, depth: usize) -> Result<XmlEl, String> {
    if depth > MAX_DEPTH {
        return Err("XML nesting too deep".into());
    }
    *s = s.strip_prefix('<').ok_or("expected '<'")?;
    let name = take_name(s)?;
    let mut attrs = BTreeMap::new();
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
            return Err(format!("missing whitespace before attribute on <{name}>"));
        }
        let k = take_name(s)?;
        skip_ws(s);
        *s = s
            .strip_prefix('=')
            .ok_or_else(|| format!("expected '=' for attribute {k}"))?;
        skip_ws(s);
        let q = s
            .chars()
            .next()
            .filter(|&c| c == '"' || c == '\'')
            .ok_or_else(|| format!("expected quoted value for attribute {k}"))?;
        *s = &s[1..];
        let (raw, rest) = s
            .split_once(q)
            .ok_or_else(|| format!("unterminated attribute {k}"))?;
        if raw.contains('<') {
            return Err(format!("unescaped '<' in attribute {k}"));
        }
        *s = rest;
        if attrs.insert(k.clone(), unescape(raw)?).is_some() {
            return Err(format!("duplicate attribute {k} on <{name}>"));
        }
    };
    let mut children = Vec::new();
    let mut text = String::new();
    if !self_closing {
        loop {
            let lt = s
                .find('<')
                .ok_or_else(|| format!("unclosed element <{name}>"))?;
            let chunk = &s[..lt];
            if chunk.contains("]]>") {
                return Err("illegal ']]>' in character data".into());
            }
            text.push_str(&unescape(chunk)?);
            *s = &s[lt..];
            if let Some(rest) = s.strip_prefix("</") {
                *s = rest;
                let close = take_name(s)?;
                skip_ws(s);
                *s = s.strip_prefix('>').ok_or("expected '>' in close tag")?;
                if close != name {
                    return Err(format!("mismatched close tag </{close}> for <{name}>"));
                }
                break;
            }
            if s.starts_with("<!--") {
                skip_comment(s)?;
            } else if let Some(rest) = s.strip_prefix("<![CDATA[") {
                let end = rest.find("]]>").ok_or("unterminated CDATA")?;
                text.push_str(&rest[..end]);
                *s = &rest[end + 3..];
            } else if s.starts_with("<?") {
                skip_pi(s)?;
            } else {
                children.push(parse_element(s, depth + 1)?);
            }
        }
    }
    Ok(XmlEl {
        name,
        attrs,
        children,
        text,
    })
}

fn parse_xml(mut doc: &str) -> Result<XmlEl, String> {
    if doc.chars().any(|c| !is_xml_char(c)) {
        return Err("illegal XML 1.0 character".into());
    }
    skip_xml_decl(&mut doc)?;
    skip_misc(&mut doc)?;
    let root = parse_element(&mut doc, 0)?;
    skip_misc(&mut doc)?;
    if !doc.is_empty() {
        return Err("trailing content after root element".into());
    }
    Ok(root)
}

fn req_attr<'a>(el: &'a XmlEl, key: &str) -> Result<&'a str, String> {
    el.attrs
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| format!("missing attribute {key} on <{}>", el.name))
}

fn parse_count(el: &XmlEl, key: &str) -> Result<usize, String> {
    req_attr(el, key)?
        .parse::<usize>()
        .map_err(|_| format!("invalid integer {key} on <{}>", el.name))
}

fn check_allowed_attrs(el: &XmlEl, allowed: &[&str]) -> Result<(), String> {
    for k in el.attrs.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("unexpected attribute {k} on <{}>", el.name));
        }
    }
    Ok(())
}

pub(crate) fn parse_junit_result(raw: &str) -> Result<JunitSuite, String> {
    if !raw.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n") {
        return Err("missing UTF-8 XML declaration".into());
    }
    let root = parse_xml(raw)?;
    if root.name != "testsuites" || !root.text.trim().is_empty() {
        return Err("expected <testsuites> root".into());
    }
    check_allowed_attrs(&root, &["errors", "failures", "name", "skipped", "tests"])?;
    if root.children.len() != 1 || root.children[0].name != "testsuite" {
        return Err("expected single <testsuite> child".into());
    }
    let suite = &root.children[0];
    if !suite.text.trim().is_empty() {
        return Err("unexpected text in <testsuite>".into());
    }
    check_allowed_attrs(suite, &["errors", "failures", "name", "skipped", "tests"])?;
    let mut cases = Vec::new();
    for tc in &suite.children {
        if tc.name != "testcase" || !tc.text.trim().is_empty() {
            return Err(format!("bad <testcase> child <{}>", tc.name));
        }
        check_allowed_attrs(tc, &["classname", "name"])?;
        let classname = req_attr(tc, "classname")?.to_owned();
        let name = req_attr(tc, "name")?.to_owned();
        let (skipped, failure) = match tc.children.as_slice() {
            [] => (None, None),
            [child] if child.name == "skipped" => {
                if !child.children.is_empty() || !child.text.is_empty() {
                    return Err("non-empty <skipped>".into());
                }
                check_allowed_attrs(child, &["message"])?;
                (Some(req_attr(child, "message")?.to_owned()), None)
            }
            [child] if child.name == "failure" => {
                if !child.children.is_empty() {
                    return Err("nested element inside <failure>".into());
                }
                check_allowed_attrs(child, &["message"])?;
                (
                    None,
                    Some((req_attr(child, "message")?.to_owned(), child.text.clone())),
                )
            }
            _ => return Err("unexpected children inside <testcase>".into()),
        };
        cases.push(JunitCase {
            name,
            classname,
            skipped,
            failure,
        });
    }
    let failures = cases.iter().filter(|c| c.failure.is_some()).count();
    let skipped = cases.iter().filter(|c| c.skipped.is_some()).count();
    for el in [&root, suite] {
        if parse_count(el, "tests")? != cases.len()
            || parse_count(el, "failures")? != failures
            || parse_count(el, "skipped")? != skipped
            || parse_count(el, "errors")? != 0
        {
            return Err(format!("count mismatch on <{}>", el.name));
        }
    }
    Ok(JunitSuite {
        failures,
        skipped,
        cases,
    })
}

pub(crate) fn parse_junit(raw: &str) -> JunitSuite {
    parse_junit_result(raw).unwrap_or_else(|e| panic!("invalid JUnit XML: {e}\n{raw}"))
}

#[test]
fn junit_xml_validator_rejects_malformed_and_forbidden_xml() {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let wrap = |inner: &str| {
        format!(
            "{head}<testsuites name=\"t\" tests=\"1\" failures=\"0\" errors=\"0\" skipped=\"0\">\n  <testsuite name=\"t\" tests=\"1\" failures=\"0\" errors=\"0\" skipped=\"0\">\n    {inner}\n  </testsuite>\n</testsuites>\n"
        )
    };
    assert!(parse_junit_result(&wrap("<testcase classname=\"c\" name=\"ok\"></testcase>")).is_ok());
    for bad in [
        wrap("<testcase classname=\"c\" name=\"a\" name=\"b\"></testcase>"),
        wrap("<testcase classname=\"c\"name=\"a\"></testcase>"),
        wrap("<testcase classname=\"c\" name=a></testcase>"),
        wrap("<testcase classname=\"c\" name=\"\0\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"\x01\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"\u{fffe}\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"\u{ffff}\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"&#0;\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"&#x0;\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"&#1;\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"&#xFFFF;\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"a\" extra=\"1\"></testcase>"),
        wrap("<testcase classname=\"c\" name=\"a\"<></testcase>"),
        wrap("<testcase classname=\"c\" name=\"a\"></failure>"),
        wrap("<testcase classname=\"c\" name=\"a\"><!-- -- --></testcase>"),
        wrap("<testcase classname=\"c\" name=\"a\"><!-- unterminated</testcase>"),
        format!(
            "{}{}",
            wrap("<testcase classname=\"c\" name=\"ok\"></testcase>"),
            "junk"
        ),
    ] {
        assert!(parse_junit_result(&bad).is_err(), "accepted {bad:?}");
    }
}
