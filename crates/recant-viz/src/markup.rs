//! XML markup for the SVG and HTML documents: escaping, coordinates, the
//! exact text of a source value, and an element writer ([`Doc`]) that
//! escapes every attribute and text and closes every element it opens.

use std::fmt::{Display, Write};

/// `s` with the five XML special characters replaced by entities, safe in
/// text and in a double- or single-quoted attribute.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A coordinate in user units: two decimals, never `-0.00`; `0.00` for
/// a value that is not finite (the views refuse such data first).
pub fn px(x: f64) -> String {
    if !x.is_finite() {
        return "0.00".to_string();
    }
    let s = format!("{x:.2}");
    match s.as_str() {
        "-0.00" => "0.00".to_string(),
        _ => s,
    }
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
            let _ = write!(self.out, " {k}=\"{}\"", escape(&v.to_string()));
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
        self.out.push_str(&escape(text));
        let _ = write!(self.out, "</{name}>");
    }

    /// Escaped text in the open element.
    pub fn text(&mut self, text: &str) {
        self.out.push_str(&escape(text));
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
