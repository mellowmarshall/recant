//! In-process strict XML 1.0 / SVG validator for layout report tests.

use std::collections::BTreeMap;

const MAX_DEPTH: usize = 256;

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

fn unescape_xml(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find(';').ok_or_else(|| format!("bare & in {s:?}"))?;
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

struct XmlReader<'a> {
    s: &'a str,
    at: usize,
}

impl XmlReader<'_> {
    fn rest(&self) -> &str {
        &self.s[self.at..]
    }

    fn skip_ws(&mut self) -> usize {
        let n = self
            .rest()
            .char_indices()
            .find(|&(_, c)| !is_ws(c))
            .map_or(self.rest().len(), |(i, _)| i);
        self.at += n;
        n
    }

    fn name(&mut self) -> Result<String, String> {
        let mut chars = self.rest().char_indices();
        let Some((_, first)) = chars.next() else {
            return Err(format!("expected XML name at {}", self.at));
        };
        if !is_name_start(first) {
            return Err(format!("invalid XML name start {first:?} at {}", self.at));
        }
        let n = chars
            .find(|&(_, c)| !is_name_char(c))
            .map_or(self.rest().len(), |(i, _)| i);
        let out = self.rest()[..n].to_string();
        self.at += n;
        Ok(out)
    }

    fn skip_comment(&mut self) -> Result<(), String> {
        if !self.rest().starts_with("<!--") {
            return Err("expected XML comment".into());
        }
        self.at += 4;
        let end = self.rest().find("-->").ok_or("unterminated XML comment")?;
        let body = &self.rest()[..end];
        if body.contains("--") || body.ends_with('-') {
            return Err("illegal '--' in XML comment".into());
        }
        self.at += end + 3;
        Ok(())
    }

    fn skip_pi(&mut self) -> Result<(), String> {
        if !self.rest().starts_with("<?") {
            return Err("expected XML PI".into());
        }
        self.at += 2;
        let target = self.name()?;
        if target.eq_ignore_ascii_case("xml") {
            return Err("misplaced XML declaration".into());
        }
        if self.rest().starts_with("?>") {
            self.at += 2;
            return Ok(());
        }
        if self.skip_ws() == 0 {
            return Err("missing whitespace in XML PI".into());
        }
        let end = self.rest().find("?>").ok_or("unterminated XML PI")?;
        self.at += end + 2;
        Ok(())
    }

    fn skip_xml_decl(&mut self) -> Result<(), String> {
        let Some(mut rest) = self.rest().strip_prefix("<?xml") else {
            return Ok(());
        };
        let ws = rest
            .char_indices()
            .find(|&(_, c)| !is_ws(c))
            .map_or(rest.len(), |(i, _)| i);
        if ws == 0 {
            return Err("malformed XML declaration".into());
        }
        rest = &rest[ws..];
        let end = rest.find("?>").ok_or("unterminated XML declaration")?;
        let mut inner = XmlReader {
            s: &rest[..end],
            at: 0,
        };
        let mut seen = Vec::new();
        while !inner.rest().is_empty() {
            let k = inner.name()?;
            inner.skip_ws();
            if !inner.rest().starts_with('=') {
                return Err("malformed XML declaration".into());
            }
            inner.at += 1;
            inner.skip_ws();
            let q = inner
                .rest()
                .chars()
                .next()
                .filter(|&c| c == '"' || c == '\'')
                .ok_or("unquoted XML declaration attribute")?;
            inner.at += 1;
            let stop = inner
                .rest()
                .find(q)
                .ok_or("unterminated XML declaration attribute")?;
            let v = &inner.s[inner.at..inner.at + stop];
            inner.at += stop + 1;
            seen.push((k, v));
            if !inner.rest().is_empty() && inner.skip_ws() == 0 {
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
                return Err("invalid XML standalone".into());
            }
            idx += 1;
        }
        if idx != seen.len() {
            return Err("unexpected XML declaration attribute".into());
        }
        self.at += 5 + ws + end + 2;
        Ok(())
    }

    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_ws();
            if self.rest().starts_with("<!--") {
                self.skip_comment()?;
            } else if self.rest().starts_with("<?") {
                self.skip_pi()?;
            } else {
                return Ok(());
            }
        }
    }

    fn element(&mut self, depth: usize) -> Result<XmlEl, String> {
        if depth > MAX_DEPTH {
            return Err("XML nesting too deep".into());
        }
        if !self.rest().starts_with('<') {
            return Err(format!("expected '<' at {}", self.at));
        }
        self.at += 1;
        let name = self.name()?;
        let mut attrs = BTreeMap::new();
        loop {
            let had_ws = self.skip_ws() > 0;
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
            if !had_ws {
                return Err(format!("missing whitespace before attribute on <{name}>"));
            }
            let k = self.name()?;
            self.skip_ws();
            if !self.rest().starts_with('=') {
                return Err(format!("bad attribute {k} on <{name}>"));
            }
            self.at += 1;
            self.skip_ws();
            let q = self
                .rest()
                .chars()
                .next()
                .filter(|&c| c == '"' || c == '\'')
                .ok_or_else(|| format!("unquoted attribute {k} on <{name}>"))?;
            self.at += 1;
            let end = self.rest().find(q).ok_or("unterminated XML attribute")?;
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
            let chunk = &self.rest()[..lt];
            if chunk.contains("]]>") {
                return Err("illegal ']]>' in XML text".into());
            }
            let _ = unescape_xml(chunk)?;
            self.at += lt;
            if self.rest().starts_with("</") {
                self.at += 2;
                let close = self.name()?;
                self.skip_ws();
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
            if self.rest().starts_with("<!--") {
                self.skip_comment()?;
            } else if self.rest().starts_with("<![CDATA[") {
                self.at += 9;
                let end = self.rest().find("]]>").ok_or("unterminated CDATA")?;
                self.at += end + 3;
            } else if self.rest().starts_with("<?") {
                self.skip_pi()?;
            } else {
                children.push(self.element(depth + 1)?);
            }
        }
    }
}

pub(crate) fn parse_svg(doc: &str) -> Result<XmlEl, String> {
    if doc.chars().any(|c| !is_xml_char(c)) {
        return Err("illegal XML 1.0 character".into());
    }
    let mut r = XmlReader { s: doc, at: 0 };
    r.skip_xml_decl()?;
    r.skip_misc()?;
    let root = r.element(0)?;
    r.skip_misc()?;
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
