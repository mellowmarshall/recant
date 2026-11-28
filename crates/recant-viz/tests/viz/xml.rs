//! A strict, small XML reader for the tests: it accepts only well-formed
//! markup (matched tags, quoted and unique attributes, the five entities
//! the renderer writes, no raw `<` or `&` in text), and returns the
//! element tree. A leading `<!DOCTYPE html>` is skipped.

use std::collections::BTreeMap;

/// An element: name, attributes, children and its own text.
#[derive(Debug)]
pub struct El {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<El>,
    pub text: String,
}

impl El {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    /// Every element under this one (itself included), depth first, with
    /// the nearest enclosing `<svg>` (itself when it is one).
    pub fn walk<'a>(&'a self, svg: Option<&'a El>, out: &mut Vec<(&'a El, Option<&'a El>)>) {
        let svg = if self.name == "svg" { Some(self) } else { svg };
        out.push((self, svg));
        for c in &self.children {
            c.walk(svg, out);
        }
    }

    /// Every element named `name` under this one.
    pub fn find<'a>(&'a self, name: &str) -> Vec<&'a El> {
        let mut all = Vec::new();
        self.walk(None, &mut all);
        all.into_iter()
            .map(|(e, _)| e)
            .filter(|e| e.name == name)
            .collect()
    }

    /// All text under this element, in order.
    pub fn all_text(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.all_text());
        }
        s
    }
}

fn unescape(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find(';').ok_or(format!("bare & in {s:?}"))?;
        out.push(match &rest[i..i + end + 1] {
            "&amp;" => '&',
            "&lt;" => '<',
            "&gt;" => '>',
            "&quot;" => '"',
            "&#39;" => '\'',
            e => return Err(format!("unknown entity {e}")),
        });
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

struct Reader<'a> {
    s: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn rest(&self) -> &str {
        &self.s[self.at..]
    }

    fn skip_ws(&mut self) {
        let n = self.rest().len() - self.rest().trim_start().len();
        self.at += n;
    }

    fn name(&mut self) -> Result<String, String> {
        let n = self
            .rest()
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':' || c == '_'))
            .unwrap_or(self.rest().len());
        if n == 0 {
            return Err(format!("expected a name at {}", self.at));
        }
        let name = self.rest()[..n].to_string();
        self.at += n;
        Ok(name)
    }

    fn element(&mut self) -> Result<El, String> {
        if !self.rest().starts_with('<') {
            return Err(format!("expected < at {}", self.at));
        }
        self.at += 1;
        let name = self.name()?;
        let mut attrs = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.rest().starts_with("/>") {
                self.at += 2;
                return Ok(El {
                    name,
                    attrs,
                    children: vec![],
                    text: String::new(),
                });
            }
            if self.rest().starts_with('>') {
                self.at += 1;
                break;
            }
            let k = self.name()?;
            if !self.rest().starts_with("=\"") {
                return Err(format!("<{name}> attribute {k} is not =\"…\""));
            }
            self.at += 2;
            let end = self.rest().find('"').ok_or("unterminated attribute")?;
            let raw = &self.rest()[..end];
            if raw.contains('<') {
                return Err(format!("raw < in attribute {k}"));
            }
            let v = unescape(raw)?;
            self.at += end + 1;
            if attrs.insert(k.clone(), v).is_some() {
                return Err(format!("<{name}> repeats attribute {k}"));
            }
        }
        let mut children = Vec::new();
        let mut text = String::new();
        loop {
            let lt = self
                .rest()
                .find('<')
                .ok_or(format!("<{name}> never closed"))?;
            text.push_str(&unescape(&self.rest()[..lt])?);
            self.at += lt;
            if self.rest().starts_with("</") {
                self.at += 2;
                let close = self.name()?;
                if close != name {
                    return Err(format!("<{name}> closed by </{close}>"));
                }
                if !self.rest().starts_with('>') {
                    return Err(format!("</{close} not ended by >"));
                }
                self.at += 1;
                return Ok(El {
                    name,
                    attrs,
                    children,
                    text,
                });
            }
            children.push(self.element()?);
        }
    }
}

/// The document's root element; nothing but white space may follow it.
pub fn parse(doc: &str) -> Result<El, String> {
    let body = match doc.strip_prefix("<!DOCTYPE html>") {
        Some(b) => b,
        None => doc,
    };
    let mut r = Reader { s: body, at: 0 };
    r.skip_ws();
    let root = r.element()?;
    r.skip_ws();
    match r.rest().is_empty() {
        true => Ok(root),
        false => Err(format!("content after the root at {}", r.at)),
    }
}

#[test]
fn the_reader_refuses_malformed_markup() {
    for bad in [
        "<a><b></a></b>",
        "<a x=1/>",
        "<a x=\"1\" x=\"2\"/>",
        "<a>1 < 2</a>",
        "<a>&nbsp;</a>",
        "<a>",
        "<a/><b/>",
        "<a x=\"<\"/>",
    ] {
        assert!(parse(bad).is_err(), "accepted {bad}");
    }
    let ok = parse("<!DOCTYPE html>\n<a k=\"&quot;&amp;\"><b/>x &lt; y</a>\n").unwrap();
    assert_eq!(ok.attr("k"), Some("\"&"));
    assert_eq!(ok.all_text(), "x < y");
}
