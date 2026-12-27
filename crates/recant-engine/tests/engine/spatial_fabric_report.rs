//! Integration tests for the 4-link comparison suite, 160-configuration Kahn
//! stall-invariance torture suite, strict RFC 8259 JSON, and escaped Markdown.

use recant_engine::gals_exec::Dir;
use recant_engine::spatial_fabric::{SpatialLinkKind, TORTURE_DEPTHS, build_spatial_fabric_report};

pub(crate) mod strict_json {
    use std::collections::BTreeMap;

    #[derive(Debug, PartialEq)]
    pub(crate) enum Json {
        Null,
        Bool(bool),
        Num(String),
        Str(String),
        Arr(Vec<Json>),
        Obj(BTreeMap<String, Json>),
    }

    impl Json {
        pub(crate) fn get(&self, key: &str) -> &Json {
            match self {
                Json::Obj(m) => m
                    .get(key)
                    .unwrap_or_else(|| panic!("missing key {key:?} in {self:?}")),
                _ => panic!("not an object: {self:?}"),
            }
        }

        pub(crate) fn as_str(&self) -> &str {
            match self {
                Json::Str(s) => s,
                _ => panic!("not a string: {self:?}"),
            }
        }

        pub(crate) fn as_f64(&self) -> f64 {
            match self {
                Json::Num(s) => s.parse().expect("finite f64"),
                _ => panic!("not a number: {self:?}"),
            }
        }

        pub(crate) fn as_u64(&self) -> u64 {
            match self {
                Json::Num(s) => s.parse().expect("u64"),
                _ => panic!("not a u64: {self:?}"),
            }
        }

        pub(crate) fn as_bool(&self) -> bool {
            match self {
                Json::Bool(b) => *b,
                _ => panic!("not a bool: {self:?}"),
            }
        }

        pub(crate) fn as_arr(&self) -> &[Json] {
            match self {
                Json::Arr(a) => a,
                _ => panic!("not an array: {self:?}"),
            }
        }

        pub(crate) fn is_null(&self) -> bool {
            matches!(self, Json::Null)
        }
    }

    pub(crate) fn parse_strict(src: &str) -> Result<Json, String> {
        let mut p = Parser {
            src,
            b: src.as_bytes(),
            i: 0,
        };
        p.ws();
        let v = p.value()?;
        p.ws();
        if p.i != p.b.len() {
            return Err(format!("trailing bytes at {}", p.i));
        }
        Ok(v)
    }

    struct Parser<'a> {
        src: &'a str,
        b: &'a [u8],
        i: usize,
    }

    impl<'a> Parser<'a> {
        fn ws(&mut self) {
            while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }

        fn eat(&mut self, want: u8) -> Result<(), String> {
            if self.b.get(self.i) == Some(&want) {
                self.i += 1;
                Ok(())
            } else {
                Err(format!("expected {:?} at {}", want as char, self.i))
            }
        }

        fn lit(&mut self, word: &[u8], val: Json) -> Result<Json, String> {
            if self.b[self.i..].starts_with(word) {
                self.i += word.len();
                Ok(val)
            } else {
                Err(format!("invalid literal at {}", self.i))
            }
        }

        fn value(&mut self) -> Result<Json, String> {
            self.ws();
            match self.b.get(self.i) {
                Some(b'{') => self.object(),
                Some(b'[') => self.array(),
                Some(b'"') => self.string().map(Json::Str),
                Some(b't') => self.lit(b"true", Json::Bool(true)),
                Some(b'f') => self.lit(b"false", Json::Bool(false)),
                Some(b'n') => self.lit(b"null", Json::Null),
                Some(b'-' | b'0'..=b'9') => self.number(),
                other => Err(format!("unexpected byte {other:?} at {}", self.i)),
            }
        }

        fn hex4(&mut self) -> Result<u16, String> {
            let slice = self.src.get(self.i..self.i + 4).ok_or("short \\u escape")?;
            if !slice.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("bad \\u escape {slice:?}"));
            }
            self.i += 4;
            u16::from_str_radix(slice, 16).map_err(|e| e.to_string())
        }

        fn string(&mut self) -> Result<String, String> {
            self.eat(b'"')?;
            let mut out = String::new();
            while let Some(&c) = self.b.get(self.i) {
                match c {
                    b'"' => {
                        self.i += 1;
                        return Ok(out);
                    }
                    b'\\' => {
                        self.i += 1;
                        let esc = *self.b.get(self.i).ok_or("unterminated escape")?;
                        self.i += 1;
                        match esc {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'/' => out.push('/'),
                            b'b' => out.push('\u{0008}'),
                            b'f' => out.push('\u{000c}'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            b'u' => {
                                let code = self.hex4()?;
                                let ch = if (0xD800..=0xDBFF).contains(&code) {
                                    if !self.b[self.i..].starts_with(b"\\u") {
                                        return Err("unpaired high surrogate".into());
                                    }
                                    self.i += 2;
                                    let lo = self.hex4()?;
                                    if !(0xDC00..=0xDFFF).contains(&lo) {
                                        return Err("invalid low surrogate".into());
                                    }
                                    let cp = 0x10000
                                        + ((u32::from(code) - 0xD800) << 10)
                                        + (u32::from(lo) - 0xDC00);
                                    char::from_u32(cp).ok_or("invalid codepoint")?
                                } else {
                                    char::from_u32(u32::from(code)).ok_or("lone surrogate")?
                                };
                                out.push(ch);
                            }
                            _ => return Err(format!("bad escape {esc} at {}", self.i)),
                        }
                    }
                    0..=0x1f => return Err(format!("unescaped control byte {c} at {}", self.i)),
                    _ if c < 0x80 => {
                        out.push(c as char);
                        self.i += 1;
                    }
                    _ => {
                        let ch = self.src[self.i..].chars().next().expect("utf8");
                        out.push(ch);
                        self.i += ch.len_utf8();
                    }
                }
            }
            Err("unterminated string".into())
        }

        fn number(&mut self) -> Result<Json, String> {
            let start = self.i;
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            match self.b.get(self.i) {
                Some(b'0') => self.i += 1,
                Some(b'1'..=b'9') => {
                    while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                        self.i += 1;
                    }
                }
                _ => return Err(format!("invalid number at {start}")),
            }
            if self.b.get(self.i) == Some(&b'.') {
                self.i += 1;
                if !matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    return Err(format!("missing fraction digits at {}", self.i));
                }
                while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
            if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
                self.i += 1;
                if matches!(self.b.get(self.i), Some(b'+' | b'-')) {
                    self.i += 1;
                }
                if !matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    return Err(format!("missing exponent digits at {}", self.i));
                }
                while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
            let slice = &self.src[start..self.i];
            if !slice.parse::<f64>().is_ok_and(f64::is_finite) {
                return Err(format!("non-finite number {slice:?}"));
            }
            Ok(Json::Num(slice.to_owned()))
        }

        fn array(&mut self) -> Result<Json, String> {
            self.eat(b'[')?;
            self.ws();
            let mut items = Vec::new();
            if self.b.get(self.i) == Some(&b']') {
                self.i += 1;
                return Ok(Json::Arr(items));
            }
            loop {
                items.push(self.value()?);
                self.ws();
                match self.b.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b']') => {
                        self.i += 1;
                        return Ok(Json::Arr(items));
                    }
                    _ => return Err(format!("expected ',' or ']' at {}", self.i)),
                }
            }
        }

        fn object(&mut self) -> Result<Json, String> {
            self.eat(b'{')?;
            self.ws();
            let mut map = BTreeMap::new();
            if self.b.get(self.i) == Some(&b'}') {
                self.i += 1;
                return Ok(Json::Obj(map));
            }
            loop {
                self.ws();
                let k = self.string()?;
                self.ws();
                self.eat(b':')?;
                let v = self.value()?;
                if map.insert(k.clone(), v).is_some() {
                    return Err(format!("duplicate json key {k:?}"));
                }
                self.ws();
                match self.b.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(Json::Obj(map));
                    }
                    _ => return Err(format!("expected ',' or '}}' at {}", self.i)),
                }
            }
        }
    }
}

#[test]
fn four_link_report_and_160_config_torture_suite_with_strict_json_and_md() {
    let mut report = build_spatial_fabric_report(500_000).unwrap();
    let again = build_spatial_fabric_report(500_000).unwrap();
    assert_eq!(report.to_json(), again.to_json());
    assert_eq!(report.to_markdown(), again.to_markdown());

    assert_eq!(report.comparison_rows.len(), 16);
    assert!(report.torture_summary.total_configs >= 100);
    assert_eq!(report.torture_summary.total_configs, 160);
    assert_eq!(
        report.torture_summary.passed_configs,
        report.torture_summary.total_configs
    );
    assert_eq!(report.torture_summary.fifo_depths, TORTURE_DEPTHS);
    assert_eq!(report.torture_summary.total_internal_burn, 0);
    assert!(report.torture_summary.total_forward_stalls > 0);
    assert!(report.torture_summary.max_forward_stalls > 0);
    assert!(
        report
            .torture_cases
            .iter()
            .any(|c| c.clock_profile == "prime_100_137")
    );
    assert!(
        report
            .torture_cases
            .iter()
            .any(|c| c.clock_profile == "prime_173_211")
    );
    for kind in SpatialLinkKind::ALL {
        let count = report
            .torture_cases
            .iter()
            .filter(|c| c.link_kind == kind)
            .count();
        assert_eq!(count, 40);
    }
    let mut total_send = 0u64;
    let mut total_recv = 0u64;
    for row in &report.comparison_rows {
        assert!(row.horizon_reject_verified);
        assert!(row.backward_restored);
        assert_eq!(row.forward.direction, Dir::Forward);
        assert_eq!(row.backward.direction, Dir::Backward);
        assert_eq!(row.forward.internal_burn, 0);
        assert_eq!(row.backward.internal_burn, 0);
        assert_eq!(row.committed_words, row.output.len() as u64);
        assert_eq!(row.forward.eo_events, row.backward.oe_events);
        assert_eq!(row.forward.oe_events, row.backward.eo_events);
        assert!(row.forward.throughput_words_per_ns > 0.0);
        let island_send: u64 = row
            .forward
            .islands
            .iter()
            .map(|i| i.ticks.send_stalls)
            .sum();
        let island_recv: u64 = row
            .forward
            .islands
            .iter()
            .map(|i| i.ticks.recv_stalls)
            .sum();
        assert_eq!(row.forward.total_send_stalls, island_send);
        assert_eq!(row.forward.total_recv_stalls, island_recv);
        total_send += row.forward.total_send_stalls;
        total_recv += row.forward.total_recv_stalls;
        if row.link_kind != SpatialLinkKind::OpticalWdm {
            assert_eq!(row.forward.eoe_events(), 0);
            assert_eq!(row.backward.eoe_events(), 0);
        } else {
            assert!(row.forward.eoe_events() > 0);
            if row.workload != "arx_feistel" {
                assert!(
                    row.forward
                        .links
                        .iter()
                        .any(|l| l.eo_events == 0 && l.oe_events == 0)
                );
            }
        }
    }
    assert!(total_send > 0);
    assert!(total_recv > 0);

    report.comparison_rows[0].workload = "bad&<>|`\\\x07\u{2028}row".into();
    report.comparison_rows[0].forward.conversion_pj = -0.0;
    report.comparison_rows[0].forward.transport_pj = -1e-12;
    report.comparison_rows[1].forward.total_pj = f64::NAN;
    let mutated_json = report.to_json();
    let mutated_md = report.to_markdown();
    assert!(mutated_md.contains("[I] UNCALIBRATED"));
    assert!(mutated_md.contains("bad&amp;&lt;&gt;&#124;&#96;&#92;"));
    assert!(!mutated_md.contains("-0.0"));
    assert!(!mutated_json.contains("-0.0"));

    let clean_json = again.to_json();
    let clean_md = again.to_markdown();
    assert!(!clean_json.contains("-0.0"));
    assert!(!clean_md.contains("-0.0"));
    assert!(clean_md.contains("[I] UNCALIBRATED"));

    let clean = strict_json::parse_strict(&clean_json).unwrap();
    let mutated = strict_json::parse_strict(&mutated_json).unwrap();
    assert!(
        clean
            .get("provenance")
            .as_str()
            .contains("[I] UNCALIBRATED")
    );
    assert_eq!(clean.get("calibration_tag").as_str(), "[I] UNCALIBRATED");
    assert_eq!(clean.get("comparison_rows").as_arr().len(), 16);
    let summary = clean.get("torture_summary");
    assert_eq!(summary.get("total_configs").as_u64(), 160);
    assert_eq!(summary.get("passed_configs").as_u64(), 160);
    assert_eq!(summary.get("total_internal_burn").as_u64(), 0);
    assert_eq!(clean.get("torture_cases").as_arr().len(), 160);
    let rows = mutated.get("comparison_rows").as_arr();
    assert_eq!(rows[0].get("forward").get("conversion_pj").as_f64(), 0.0);
    assert!(rows[1].get("forward").get("total_pj").is_null());
}
