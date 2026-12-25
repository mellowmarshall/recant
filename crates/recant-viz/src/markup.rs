//! XML markup for the SVG and HTML documents: escaping, coordinates, the
//! exact text of a source value, and an element writer ([`Doc`]) that
//! escapes every attribute and text and closes every element it opens.

use std::fmt::{Display, Write};

/// `s` with the five XML special characters replaced by entities, safe in
/// text and in a double- or single-quoted attribute.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape_into(&mut out, s);
    out
}

fn escape_into(out: &mut String, s: &str) {
    let mut start = 0;
    for (i, byte) in s.bytes().enumerate() {
        let entity = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(entity);
        start = i + 1;
    }
    out.push_str(&s[start..]);
}

struct Escaper<'a>(&'a mut String);

impl Write for Escaper<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        escape_into(self.0, s);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Px(pub f64);

impl Display for Px {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let x = self.0;
        if !x.is_finite() || x == 0.0 || (x > -0.005 && x < 0.0) {
            f.write_str("0.00")
        } else {
            write!(f, "{x:.2}")
        }
    }
}

/// A coordinate in user units: two decimals, never `-0.00`; `0.00` for
/// a value that is not finite (the views refuse such data first).
pub fn px(x: f64) -> String {
    Px(x).to_string()
}

pub(crate) fn push_json_escaped(out: &mut String, s: &str) {
    let mut start = 0;
    for (i, byte) in s.bytes().enumerate() {
        let esc = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            b'<' => "\\u003c",
            b'>' => "\\u003e",
            b'&' => "\\u0026",
            0..=0x1f => {
                out.push_str(&s[start..i]);
                let _ = write!(out, "\\u{byte:04x}");
                start = i + 1;
                continue;
            }
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(esc);
        start = i + 1;
    }
    out.push_str(&s[start..]);
}

pub(crate) fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    push_json_escaped(out, s);
    out.push('"');
}

/// The exact text of a source value: Rust's shortest round-trip form, so
/// `text.parse::<f64>()` gives back the same bits.
///
/// ```
/// let v = 0.1 + 0.2;
/// assert_eq!(recant_viz::markup::exact(v).parse::<f64>().unwrap().to_bits(), v.to_bits());
/// ```
pub fn exact(x: f64) -> String {
    format!("{x}")
}

/// An element's attributes: name and value (escaped when written).
pub type Attrs<'a> = [(&'a str, &'a dyn Display)];

/// A document being written, element by element.
#[derive(Debug, Default)]
pub struct Doc {
    out: String,
    open: Vec<&'static str>,
}

impl Doc {
    /// An empty document.
    pub fn new() -> Doc {
        Doc::default()
    }

    fn start(&mut self, name: &str, attrs: &Attrs) {
        self.out.push('<');
        self.out.push_str(name);
        for (k, v) in attrs {
            let _ = write!(self.out, " {k}=\"");
            write!(Escaper(&mut self.out), "{v}")
                .expect("a Display implementation returned an error unexpectedly");
            self.out.push('"');
        }
    }

    /// Open `<name attrs>`; [`Doc::close`] closes it.
    pub fn open(&mut self, name: &'static str, attrs: &Attrs) {
        self.start(name, attrs);
        self.out.push('>');
        self.open.push(name);
    }

    /// An empty element `<name attrs/>`.
    pub fn leaf(&mut self, name: &str, attrs: &Attrs) {
        self.start(name, attrs);
        self.out.push_str("/>");
    }

    /// `<name attrs>text</name>`, the text escaped.
    pub fn text_el(&mut self, name: &str, attrs: &Attrs, text: &str) {
        self.start(name, attrs);
        self.out.push('>');
        escape_into(&mut self.out, text);
        let _ = write!(self.out, "</{name}>");
    }

    /// Escaped text in the open element.
    pub fn text(&mut self, text: &str) {
        escape_into(&mut self.out, text);
    }

    /// Markup this crate wrote itself (a style sheet, a finished SVG).
    pub fn raw(&mut self, markup: &str) {
        self.out.push_str(markup);
    }

    /// A line break between elements, for readable source.
    pub fn nl(&mut self) {
        self.out.push('\n');
    }

    /// Close the innermost open element; nothing when none is open.
    pub fn close(&mut self) {
        if let Some(name) = self.open.pop() {
            let _ = write!(self.out, "</{name}>");
        }
    }

    /// The document, every element still open closed.
    pub fn finish(mut self) -> String {
        while !self.open.is_empty() {
            self.close();
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::{Px, push_json_str, px};

    #[test]
    fn px_display_matches_boundaries() {
        assert_eq!(Px(0.0).to_string(), "0.00");
        assert_eq!(Px(-0.0).to_string(), "0.00");
        assert_eq!(Px(-0.004999999999999999).to_string(), "0.00");
        assert_eq!(Px(-0.005).to_string(), "-0.01");
        assert_eq!(Px(f64::NAN).to_string(), "0.00");
        assert_eq!(Px(f64::INFINITY).to_string(), "0.00");
        assert_eq!(px(12.345), "12.35");
    }

    #[test]
    fn push_json_str_escapes_html_and_controls() {
        let mut out = String::new();
        push_json_str(&mut out, "a\"b\\c\n\r\t</script>&\x01η");
        let want = "\"a\\\"b\\\\c\\n\\r\\t\\u003c/script\\u003e\\u0026\\u0001η\"";
        assert_eq!(out, want);
    }
}
