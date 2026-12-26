//! Strict XML/JSON structural verification and guard tests for `macro_svg`.

use std::collections::BTreeMap;

use super::*;
use crate::drc_budget::ParasiticModel;
use crate::macro_tile::{MacroParasiticBudget, MacroTileSpec, assemble_macro_tile};
use recant_spice::asap7::Flavor;

#[derive(Debug)]
struct XmlEl {
    name: String,
    attrs: BTreeMap<String, String>,
    children: Vec<XmlEl>,
    text: String,
}

impl XmlEl {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }

    fn all_elements<'a>(&'a self, out: &mut Vec<&'a XmlEl>) {
        out.push(self);
        for c in &self.children {
            c.all_elements(out);
        }
    }

    fn all_text(&self) -> String {
        let mut s = self.text.clone();
        for c in &self.children {
            s.push_str(&c.all_text());
        }
        s
    }
}

fn unescape_xml(s: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let end = rest[i..]
            .find(';')
            .ok_or_else(|| format!("bare & in {s:?}"))?;
        out.push(match &rest[i..i + end + 1] {
            "&amp;" => '&',
            "&lt;" => '<',
            "&gt;" => '>',
            "&quot;" => '"',
            "&#39;" => '\'',
            ent => return Err(format!("unknown XML entity {ent}")),
        });
        rest = &rest[i + end + 1..];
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

    fn skip_ws(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn name(&mut self) -> Result<String, String> {
        let n = self
            .rest()
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':' || c == '_'))
            .unwrap_or(self.rest().len());
        if n == 0 {
            return Err(format!("expected XML name at {}", self.at));
        }
        let out = self.rest()[..n].to_string();
        self.at += n;
        Ok(out)
    }

    fn element(&mut self) -> Result<XmlEl, String> {
        if !self.rest().starts_with('<') {
            return Err(format!("expected '<' at {}", self.at));
        }
        self.at += 1;
        let name = self.name()?;
        let mut attrs = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.rest().starts_with("/>") {
                self.at += 2;
                return Ok(XmlEl {
                    name,
                    attrs,
                    children: Vec::new(),
                    text: String::new(),
                });
            }
            if self.rest().starts_with('>') {
                self.at += 1;
                break;
            }
            let k = self.name()?;
            if !self.rest().starts_with("=\"") {
                return Err(format!("bad attribute {k} on <{name}>"));
            }
            self.at += 2;
            let end = self.rest().find('"').ok_or("unterminated XML attribute")?;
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
        let mut text = String::new();
        loop {
            let lt = self
                .rest()
                .find('<')
                .ok_or_else(|| format!("unclosed <{name}>"))?;
            text.push_str(&unescape_xml(&self.rest()[..lt])?);
            self.at += lt;
            if self.rest().starts_with("</") {
                self.at += 2;
                let close = self.name()?;
                if close != name || !self.rest().starts_with('>') {
                    return Err(format!("mismatched close </{close}> for <{name}>"));
                }
                self.at += 1;
                return Ok(XmlEl {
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

fn parse_xml(doc: &str) -> Result<XmlEl, String> {
    let mut r = XmlReader { s: doc, at: 0 };
    r.skip_ws();
    let root = r.element()?;
    r.skip_ws();
    if r.rest().is_empty() {
        Ok(root)
    } else {
        Err(format!("trailing XML content at {}", r.at))
    }
}

#[derive(Debug, PartialEq)]
enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(BTreeMap<String, JVal>),
}

struct JsonReader<'a> {
    s: &'a [u8],
    at: usize,
}

impl JsonReader<'_> {
    fn skip_ws(&mut self) {
        while self.at < self.s.len() && matches!(self.s[self.at], b' ' | b'\n' | b'\r' | b'\t') {
            self.at += 1;
        }
    }

    fn parse_str(&mut self) -> Result<String, String> {
        if self.s.get(self.at) != Some(&b'"') {
            return Err("expected '\"'".to_string());
        }
        self.at += 1;
        let mut out = String::new();
        while self.at < self.s.len() {
            let b = self.s[self.at];
            self.at += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = *self.s.get(self.at).ok_or("eof in escape")?;
                    self.at += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(
                                self.s.get(self.at..self.at + 4).ok_or("short \\u")?,
                            )
                            .map_err(|_| "bad utf8")?;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| "bad \\u hex")?;
                            self.at += 4;
                            out.push(char::from_u32(code).ok_or("bad unicode scalar")?);
                        }
                        _ => return Err("unknown JSON escape".to_string()),
                    }
                }
                c if c < 0x20 => return Err("unescaped control char in JSON".to_string()),
                _ => {
                    let tail =
                        std::str::from_utf8(&self.s[self.at - 1..]).map_err(|_| "invalid utf8")?;
                    let ch = tail.chars().next().ok_or("empty tail")?;
                    self.at += ch.len_utf8() - 1;
                    out.push(ch);
                }
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_val(&mut self) -> Result<JVal, String> {
        self.skip_ws();
        let b = *self.s.get(self.at).ok_or("unexpected JSON eof")?;
        match b {
            b'"' => Ok(JVal::Str(self.parse_str()?)),
            b'{' => {
                self.at += 1;
                let mut map = BTreeMap::new();
                self.skip_ws();
                if self.s.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(JVal::Obj(map));
                }
                loop {
                    self.skip_ws();
                    let k = self.parse_str()?;
                    self.skip_ws();
                    if self.s.get(self.at) != Some(&b':') {
                        return Err("expected ':'".to_string());
                    }
                    self.at += 1;
                    let v = self.parse_val()?;
                    if map.insert(k.clone(), v).is_some() {
                        return Err(format!("duplicate JSON key {k}"));
                    }
                    self.skip_ws();
                    match self.s.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(JVal::Obj(map));
                        }
                        _ => return Err("expected ',' or '}'".to_string()),
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut arr = Vec::new();
                self.skip_ws();
                if self.s.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(JVal::Arr(arr));
                }
                loop {
                    arr.push(self.parse_val()?);
                    self.skip_ws();
                    match self.s.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(JVal::Arr(arr));
                        }
                        _ => return Err("expected ',' or ']'".to_string()),
                    }
                }
            }
            b't' if self.s[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok(JVal::Bool(true))
            }
            b'f' if self.s[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok(JVal::Bool(false))
            }
            b'n' if self.s[self.at..].starts_with(b"null") => {
                self.at += 4;
                Ok(JVal::Null)
            }
            _ => {
                let start = self.at;
                while self.at < self.s.len()
                    && matches!(
                        self.s[self.at],
                        b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
                    )
                {
                    self.at += 1;
                }
                let tok = std::str::from_utf8(&self.s[start..self.at]).map_err(|_| "bad num")?;
                let v = tok
                    .parse::<f64>()
                    .map_err(|_| format!("invalid JSON number {tok:?}"))?;
                if !v.is_finite() {
                    return Err(format!("non-finite JSON number {tok:?}"));
                }
                Ok(JVal::Num(v))
            }
        }
    }
}

fn parse_json(text: &str) -> Result<JVal, String> {
    let mut r = JsonReader {
        s: text.as_bytes(),
        at: 0,
    };
    let val = r.parse_val()?;
    r.skip_ws();
    if r.at == r.s.len() {
        Ok(val)
    } else {
        Err("trailing JSON tokens".to_string())
    }
}

#[test]
fn clean_macro_svg_and_json_parse_strictly_and_are_deterministic() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let spec = MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram);
    let tile = assemble_macro_tile(&spec, &r).expect("assemble");
    let signoff = tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(signoff.is_clean());

    let b1 = render_macro_bundle(&tile, &signoff, &r).expect("bundle 1");
    let b2 = render_macro_bundle(&tile, &signoff, &r).expect("bundle 2");
    assert_eq!(b1, b2, "GDS, SVG, and JSON must be byte-identical");

    let svg = parse_xml(&b1.svg).expect("strict well-formed SVG");
    assert_eq!(svg.name, "svg");
    assert_eq!(svg.attr("data-view"), Some("macro-tile"));
    assert_eq!(svg.attr("data-drc-clean"), Some("true"));
    assert_eq!(svg.attr("data-drc-violations"), Some("0"));
    assert_eq!(svg.attr("data-cells"), Some("8"));
    let mut elems = Vec::new();
    svg.all_elements(&mut elems);
    let outlines = elems
        .iter()
        .filter(|e| e.name == "rect" && e.attr("class") == Some("cell-box"))
        .count();
    assert_eq!(outlines, 8);
    assert!(elems.iter().any(|e| e.attr("data-layer") == Some("m4")));
    assert!(elems.iter().any(|e| e.attr("data-layer") == Some("m5")));
    assert!(elems.iter().any(|e| e.attr("data-port") == Some("phi0")));
    assert!(elems.iter().any(|e| e.attr("data-port") == Some("phi3")));
    assert!(elems.iter().any(|e| e.attr("data-port") == Some("vdd")));
    assert!(elems.iter().any(|e| e.attr("data-port") == Some("vss")));
    assert!(!elems.iter().any(|e| e.attr("class") == Some("drc-marker")));
    assert!(svg.all_text().contains("DRC PASS"));

    let json = parse_json(&b1.json).expect("strict RFC 8259 JSON");
    let JVal::Obj(obj) = json else {
        panic!("expected JSON object");
    };
    assert_eq!(
        obj.get("schema"),
        Some(&JVal::Str(MACRO_TILE_JSON_SCHEMA.to_string()))
    );
    assert_eq!(obj.get("cell_count"), Some(&JVal::Num(8.0)));
    assert_eq!(obj.get("drc_violation_count"), Some(&JVal::Num(0.0)));
    assert_eq!(obj.get("drc_clean"), Some(&JVal::Bool(true)));
    assert!(matches!(obj.get("width_nm"), Some(JVal::Num(w)) if *w > 0.0));
    assert!(matches!(obj.get("height_nm"), Some(JVal::Num(h)) if *h > 0.0));
    assert!(matches!(obj.get("parasitic_summary"), Some(JVal::Obj(_))));
    assert!(matches!(obj.get("bbox_du"), Some(JVal::Obj(_))));
    assert!(matches!(obj.get("bbox_nm"), Some(JVal::Obj(_))));
}

#[test]
fn broken_tile_renders_drc_overlay_markers_and_escapes_special_chars() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let mut spec = MacroTileSpec::dual_rail_register_stage(2, Flavor::Sram);
    spec.name = "tile_<a&b>\"'x".to_string();
    let mut tile = assemble_macro_tile(&spec, &r).expect("assemble");
    tile.layout
        .rects
        .push((r.layers.m2, Rect::new(0, 100, r.m2_w - 2, 100 + r.m2_w - 2)));
    let signoff = tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(!signoff.is_clean());

    let svg_str = render_macro_svg(&tile, &signoff, &r).expect("broken svg");
    let svg = parse_xml(&svg_str).expect("escaped broken svg parses strictly");
    assert_eq!(svg.attr("data-tile"), Some("tile_<a&b>\"'x"));
    assert_eq!(svg.attr("data-drc-clean"), Some("false"));
    let mut elems = Vec::new();
    svg.all_elements(&mut elems);
    let marker_count = elems
        .iter()
        .filter(|e| e.attr("class") == Some("drc-marker"))
        .count();
    assert_eq!(marker_count, signoff.violations.len());
    assert!(svg.all_text().contains("DRC FAIL"));

    let json_str = render_macro_json(&tile, &signoff, &r).expect("broken json");
    let JVal::Obj(obj) = parse_json(&json_str).expect("escaped broken json") else {
        panic!("expected object");
    };
    assert_eq!(
        obj.get("name"),
        Some(&JVal::Str("tile_<a&b>\"'x".to_string()))
    );
    assert_eq!(obj.get("drc_clean"), Some(&JVal::Bool(false)));
    assert_eq!(
        obj.get("drc_violation_count"),
        Some(&JVal::Num(signoff.violations.len() as f64))
    );
}

#[test]
fn guards_reject_nan_nonpositive_dimensions_and_excessive_rects() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let tile = assemble_macro_tile(
        &MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram),
        &r,
    )
    .expect("assemble");
    let signoff = tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());

    let mut bad_dim = tile.clone();
    bad_dim.layout.width = 0;
    assert!(render_macro_svg(&bad_dim, &signoff, &r).is_err());
    assert!(render_macro_json(&bad_dim, &signoff, &r).is_err());

    let mut nan_signoff = signoff.clone();
    nan_signoff.parasitics.total_cap_ff = f64::NAN;
    assert!(render_macro_svg(&tile, &nan_signoff, &r).is_err());
    assert!(render_macro_json(&tile, &nan_signoff, &r).is_err());

    let mut huge = tile.clone();
    huge.layout.rects = vec![(r.layers.m2, Rect::new(0, 0, 10, 10)); MAX_SVG_RECTS + 1];
    assert!(render_macro_svg(&huge, &signoff, &r).is_err());
    assert!(render_macro_json(&huge, &signoff, &r).is_err());
}
