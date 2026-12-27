use super::*;
use crate::cli_stack_profile::xml;
use recant_emu::profile::ProfileConfig;
use recant_emu::profile_arch::ArchKind;
use recant_emu::profile_stack::profile_stack_program;
use std::collections::BTreeMap;

#[derive(Debug)]
enum StrictJson {
    Null,
    Bool,
    Num(String),
    Str(String),
    Arr(Vec<StrictJson>),
    Obj(BTreeMap<String, StrictJson>),
}

impl StrictJson {
    fn get(&self, key: &str) -> &StrictJson {
        match self {
            StrictJson::Obj(m) => m.get(key).unwrap_or_else(|| panic!("missing {key:?}")),
            _ => panic!("not an object: {self:?}"),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            StrictJson::Str(s) => s,
            _ => panic!("not a string: {self:?}"),
        }
    }

    fn as_u64(&self) -> u64 {
        match self {
            StrictJson::Num(s) => s.parse().expect("u64"),
            _ => panic!("not a u64: {self:?}"),
        }
    }

    fn as_arr(&self) -> &[StrictJson] {
        match self {
            StrictJson::Arr(a) => a,
            _ => panic!("not an array: {self:?}"),
        }
    }
}

struct StrictParser<'a> {
    src: &'a str,
    b: &'a [u8],
    i: usize,
}

impl<'a> StrictParser<'a> {
    fn parse(src: &'a str) -> Result<StrictJson, String> {
        let mut p = Self {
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

    fn lit(&mut self, word: &[u8], val: StrictJson) -> Result<StrictJson, String> {
        if self.b[self.i..].starts_with(word) {
            self.i += word.len();
            Ok(val)
        } else {
            Err(format!("invalid literal at {}", self.i))
        }
    }

    fn value(&mut self) -> Result<StrictJson, String> {
        self.ws();
        match self.b.get(self.i) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(StrictJson::Str),
            Some(b't') => self.lit(b"true", StrictJson::Bool),
            Some(b'f') => self.lit(b"false", StrictJson::Bool),
            Some(b'n') => self.lit(b"null", StrictJson::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            other => Err(format!("unexpected {other:?} at {}", self.i)),
        }
    }

    fn hex4(&mut self) -> Result<u16, String> {
        let slice = self.src.get(self.i..self.i + 4).ok_or("short \\u")?;
        if !slice.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("bad \\u {slice:?}"));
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
                0..=0x1f => return Err(format!("control byte {c} at {}", self.i)),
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

    fn number(&mut self) -> Result<StrictJson, String> {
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
            _ => return Err(format!("bad number at {start}")),
        }
        if self.b.get(self.i) == Some(&b'.') {
            self.i += 1;
            if !matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                return Err(format!("missing fraction at {}", self.i));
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
                return Err(format!("missing exponent at {}", self.i));
            }
            while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                self.i += 1;
            }
        }
        let slice = &self.src[start..self.i];
        if !slice.parse::<f64>().is_ok_and(f64::is_finite) {
            return Err(format!("non-finite {slice:?}"));
        }
        Ok(StrictJson::Num(slice.to_owned()))
    }

    fn array(&mut self) -> Result<StrictJson, String> {
        self.eat(b'[')?;
        self.ws();
        let mut items = Vec::new();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(StrictJson::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(StrictJson::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.i)),
            }
        }
    }

    fn object(&mut self) -> Result<StrictJson, String> {
        self.eat(b'{')?;
        self.ws();
        let mut map = BTreeMap::new();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(StrictJson::Obj(map));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            self.eat(b':')?;
            let v = self.value()?;
            if map.insert(k.clone(), v).is_some() {
                return Err(format!("duplicate key {k:?}"));
            }
            self.ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(StrictJson::Obj(map));
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.i)),
            }
        }
    }
}

#[test]
fn dynamic_opcode_costs_match_the_stack_profiler() {
    let body = include_str!("../../../programs/ex_nest.s");
    let profile = profile_stack_program(&assemble(body).unwrap(), &ProfileConfig::default()).report;
    for (arch, model) in [
        (ProfileArch::Pisa, ArchKind::PisaT),
        (ProfileArch::TwoLal, ArchKind::Adiabatic2Lal),
        (ProfileArch::S2Lal, ArchKind::Adiabatic2Lal),
        (ProfileArch::Rtwo, ArchKind::Rtwo8Phase),
        (ProfileArch::Optical, ArchKind::OpticalMzi),
    ] {
        let mut spec = pair(vec![], vec![]);
        spec.islands[0] = island(A, body, vec![RunPisa { steps: 7 }, RunUntilHalt]);
        spec.islands[0].arch = arch;
        let run = exec_forward(&spec, RR).unwrap();
        let row = &run.profile().islands[&A];
        assert_eq!(
            row.compute_cost,
            model.cost(&profile.root().inclusive_opcodes)
        );
        assert_eq!(row.steps, profile.total_steps);
        assert_eq!(row.finish_ps, 230);
        let folded = run.profile().to_folded();
        for name in [
            "proc:f;compute;EXCH",
            "proc:g;compute;ADD",
            "compute;SWAPBR",
        ] {
            assert!(folded.contains(name));
        }
    }
}

#[test]
fn every_boundary_is_charged_at_the_executing_endpoint() {
    use ClusterLinkKind::*;
    use ProfileArch::*;
    let mut spec = pair(vec![send(1)], vec![recv(2)]);
    let mut totals = Vec::new();
    for (kind, cost) in [
        (SyncWire, 4),
        (HybridBond, 2),
        (SerDes, 250),
        (OpticalWdm, 10),
    ] {
        spec.channels[0].link = kind;
        for (src, dst) in [
            (Pisa, Pisa),
            (Optical, Pisa),
            (Pisa, Optical),
            (Optical, Optical),
        ] {
            spec.islands[0].arch = src;
            spec.islands[1].arch = dst;
            let run = exec_forward(&spec, RR).unwrap();
            let link = &run.profile().links[&AB];
            let optical = u64::from(src == Optical) + u64::from(dst == Optical);
            let conversions = if kind == OpticalWdm {
                2 - optical
            } else {
                optical
            };
            assert_eq!(link.conversions, conversions);
            assert_eq!(link.transfer_cost, cost);
            assert_eq!(link.eoe_cost, 20 * u128::from(conversions));
            assert_eq!(run.profile().total_cost(), cost + link.eoe_cost);
            if optical == 2 {
                totals.push(run.profile().total_cost());
            }
        }
    }
    assert!(totals[1] > totals[3]);
    spec.islands[1].actions.clear();
    spec.islands[0].arch = Pisa;
    let run = exec_forward(&spec, RR).unwrap();
    let link = &run.profile().links[&AB];
    assert_eq!(
        (link.transfer_cost, link.eoe_cost, link.conversions),
        (5, 20, 1)
    );
}

#[test]
fn spatial_cost_conservation_and_policy_independent_exports() {
    let spec = networks::pipeline();
    let reference = exec_forward(&spec, RR).unwrap();
    let profile = reference.profile();
    let folded = profile.to_folded();
    let svg = profile.to_flamegraph_svg();
    assert!(folded.contains("island:rotate(optical);channel:deltas(serdes);eoe 20\n"));
    assert!(folded.contains("island:mix(s2lal);compute;ADDI 12\n"));
    assert!(folded.contains("island:history(rtwo);channel:mixed(hybrid_bond);recv 4\n"));
    assert!(svg.contains("stack_path=island:source(2lal);proc:g;compute;ADD"));
    let mut sum = 0u128;
    let mut last = "";
    for line in folded.lines() {
        let (path, value) = line.rsplit_once(' ').unwrap();
        assert!(last < path);
        last = path;
        sum += value.parse::<u128>().unwrap();
    }
    assert_eq!(sum, 603);
    assert_eq!(sum, profile.total_cost());
    let compute: u128 = profile.islands.values().map(|i| i.compute_cost).sum();
    let transport: u128 = profile
        .links
        .values()
        .map(|l| l.transfer_cost + l.eoe_cost)
        .sum();
    assert_eq!((compute, transport), (275, 328));
    assert_eq!(sum, compute + transport);
    assert_eq!(
        transport,
        profile.islands.values().map(|i| i.channel_cost).sum()
    );
    for policy in SchedulePolicy::ALL {
        let run = exec_forward(&spec, policy).unwrap();
        assert_eq!(run.profile().to_json(), profile.to_json());
        assert_eq!(run.profile().to_markdown(), profile.to_markdown());
        assert_eq!(run.profile().to_folded(), folded);
        assert_eq!(run.profile().to_flamegraph_svg(), svg);
    }
}

#[test]
fn strict_json_and_standalone_xml_with_hostile_labels() {
    let mut spec = pair(vec![send(1)], vec![recv(2)]);
    spec.islands[0].name = "<script>\"'&</script>|;\n\u{0}\\\u{ffff}".into();
    spec.channels[0].name = "a|b[]!\t\r\u{1f}\u{fffe}".into();
    let run = exec_forward(&spec, RR).unwrap();
    let profile = run.profile();
    let json = profile.to_json();
    let md = profile.to_markdown();
    let svg = profile.to_flamegraph_svg();
    let folded = profile.to_folded();
    for report in [&json, &md, &svg] {
        assert!(report.contains("[I] UNCALIBRATED"));
    }
    assert!(md.contains("&lt;script&gt;"));
    assert!(md.contains("a&#124;b&#91;&#93;&#33;"));
    assert!(!md.chars().any(|c| c.is_control() && c != '\n'));
    assert_eq!(folded.lines().count(), 2);
    assert!(folded.lines().all(|line| line.matches(';').count() == 2));
    assert!(svg.contains("&lt;script&gt;&quot;&apos;&amp;&lt;/script&gt;"));
    assert!(!svg.contains("<script"));
    assert!(!json.contains("-0.0"));
    let report = StrictParser::parse(&json).unwrap();
    assert!(
        report.get("islands").as_arr()[0]
            .get("name")
            .as_str()
            .ends_with("|;\n\0\\\u{ffff}")
    );
    assert_eq!(
        report.get("links").as_arr()[0].get("name").as_str(),
        "a|b[]!\t\r\x1f\u{fffe}"
    );
    let leaf_sum: u64 = report
        .get("leaves")
        .as_arr()
        .iter()
        .map(|x| x.get("cost").as_u64())
        .sum();
    assert_eq!(leaf_sum, report.get("total_cost").as_u64());
    assert_eq!(leaf_sum, 4);
    let root = xml::parse(&svg).unwrap();
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
    assert_eq!(root.find("rect").len(), 6);
    for node in root.all() {
        assert!(
            ["svg", "g", "title", "text", "rect"].contains(&node.name.as_str()),
            "unexpected tag {}",
            node.name
        );
        for (key, val) in &node.attrs {
            assert!(!key.contains("href") && !key.starts_with("on") && !val.contains("url("));
        }
    }
}

#[test]
fn zero_cost_instructions_remain_visible_in_json() {
    let mut spec = pair(vec![], vec![]);
    spec.islands[0] = island(A, "SWAP r1, r2\nHALT", vec![RunUntilHalt]);
    spec.islands[0].arch = ProfileArch::Optical;
    let run = exec_forward(&spec, RR).unwrap();
    let profile = run.profile();
    assert_eq!((profile.total_steps(), profile.total_cost()), (1, 0));
    assert!(profile.to_folded().is_empty());
    assert!(profile.to_flamegraph_svg().contains("No active cost"));
    assert!(profile.to_json().contains(r#""SWAP"],"count":1,"cost":0"#));
}
