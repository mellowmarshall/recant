//! How a reading of the parser (`crate::parse`) reads `i64` and `i128`.

use crate::error::Error;
use std::collections::HashMap;
use std::fmt::Write;

/// How a reading reads `i64` and `i128`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Only values proven `< 2^32` with slice capacities (`crate::slice`).
    Plain,
    /// Counted loops with proven word-sized indices.
    Counted,
    /// As low words (`crate::low64`).
    Low,
    /// As two words (`crate::two64`).
    Two,
    /// `i128` as four words (`crate::wide128`).
    Wide,
    /// `i128` as four words and `i64` as two (`crate::wide128_two`, #1011).
    WideTwo,
}

impl Mode {
    /// Whether `i64` values are read as two words.
    pub(crate) fn two64(self) -> bool {
        matches!(self, Mode::Two | Mode::WideTwo)
    }

    /// Whether `i128` values are read as four words.
    pub(crate) fn wide128(self) -> bool {
        matches!(self, Mode::Wide | Mode::WideTwo)
    }
}

pub(crate) struct Matcher<'a> {
    name: &'a str,
    path: String,
    nesting: String,
    seg_count: usize,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(name: &'a str) -> Self {
        let mut seg_count = 0usize;
        let mut path = String::with_capacity(name.len() + 8);
        for s in name.split("::") {
            seg_count += 1;
            let _ = write!(path, "{}{s}", s.len());
        }
        let nesting = "Nt".repeat(seg_count.saturating_sub(2));
        Matcher {
            name,
            path,
            nesting,
            seg_count,
        }
    }

    pub(crate) fn matches(&self, sym: &str) -> bool {
        if sym == self.name {
            return true;
        }
        let legacy = sym
            .strip_prefix("_ZN")
            .and_then(|r| r.strip_prefix(self.path.as_str()))
            .and_then(|r| r.strip_prefix("17h"))
            .and_then(|r| r.strip_suffix('E'))
            .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let v0 = self.seg_count >= 2
            && sym
                .strip_prefix("_RNv")
                .and_then(|r| r.strip_prefix(self.nesting.as_str()))
                .and_then(|r| r.strip_prefix('C'))
                .map(|r| {
                    r.strip_prefix('s')
                        .and_then(|r| r.split_once('_'))
                        .map_or(r, |(_, r)| r)
                })
                .is_some_and(|r| r == self.path);
        legacy || v0
    }
}

pub(crate) struct Resolved<'a> {
    pub(crate) start: usize,
    pub(crate) sym: &'a str,
    pub(crate) sigs: HashMap<String, crate::scall::Sig>,
    pub(crate) pre: crate::parse_body::PreWide,
}

impl<'a> Resolved<'a> {
    pub(crate) fn of(gated: &'a crate::Gated<'_>, name: &str) -> Result<Self, Error> {
        let index = gated.index();
        let matcher = Matcher::new(name);
        let mut found: Option<(usize, usize, &'a str)> = None;
        for d in index.defines() {
            let Some(raw) = d.sym else {
                continue;
            };
            if !matcher.matches(raw.trim_matches('"')) {
                continue;
            }
            if let Some((start, _, _)) = found {
                return Err(Error::Unsupported {
                    func: name.to_string(),
                    line: start + 1,
                    construct: format!("{} `{name}`", crate::gate_text::TWICE),
                });
            }
            found = Some((d.start, d.end, raw));
        }
        let (start, end, sym) = found.ok_or_else(|| Error::NoFunction(name.to_string()))?;
        let body_lines = &index.lines()[start..=end];
        let pre = crate::parse_body::pre_wide(gated, name, start, body_lines)?;
        let sigs = crate::scall::signatures(index, body_lines);
        Ok(Resolved {
            start,
            sym,
            sigs,
            pre,
        })
    }
}
