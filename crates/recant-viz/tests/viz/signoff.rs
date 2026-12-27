#![doc = "Check source values, geometry, provenance and the embedded telemetry independently."]

mod guards;

use recant_viz::signoff_dashboard::{SignoffDashboard, SignoffOutput};
use recant_viz::sobol_tornado_svg::{ARCHITECTURES, render_sobol_tornado_svg};
use recant_viz::thermal_bifurcation_svg::{Stability, render_thermal_bifurcation_svg};

use crate::expect::{Expect, check};
use crate::xml::{El, parse};

pub(crate) mod strict_json {
    use std::collections::BTreeMap;

    type Res<T> = Result<T, &'static str>;
    const WS: [char; 4] = [' ', '\t', '\n', '\r'];

    #[derive(Debug, PartialEq)]
    pub(crate) enum Json {
        Null,
        Bool(bool),
        Num(String),
        Str(String),
        Arr(Vec<Json>),
        Obj(BTreeMap<String, Json>),
    }

    macro_rules! unpack {
        ($f:ident, $v:ident, $t:ty) => {
            pub(crate) fn $f(&self) -> $t {
                match self {
                    Json::$v(x) => x,
                    _ => panic!("{self:?}"),
                }
            }
        };
        ($f:ident, $t:ty) => {
            pub(crate) fn $f(&self) -> $t {
                match self {
                    Json::Num(s) => s.parse().unwrap(),
                    _ => panic!("{self:?}"),
                }
            }
        };
    }

    impl Json {
        pub(crate) fn get(&self, k: &str) -> &Json {
            &self.as_obj()[k]
        }
        pub(crate) fn opt(&self, k: &str) -> Option<&Json> {
            self.as_obj().get(k)
        }
        pub(crate) fn is_null(&self) -> bool {
            matches!(self, Json::Null)
        }
        pub(crate) fn as_bool(&self) -> bool {
            match self {
                Json::Bool(b) => *b,
                _ => panic!("{self:?}"),
            }
        }
        unpack!(as_str, Str, &str);
        unpack!(as_arr, Arr, &[Json]);
        unpack!(as_obj, Obj, &BTreeMap<String, Json>);
        unpack!(as_f64, f64);
        unpack!(as_u64, u64);
        unpack!(as_u128, u128);
    }

    pub(crate) fn same(a: &str, b: f64) {
        let fa: f64 = a.parse().unwrap();
        assert!(
            fa.is_finite() && b.is_finite() && fa.to_bits() == b.to_bits(),
            "{a} vs {b}"
        );
    }

    fn digs(s: &mut &str) -> Res<()> {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        (n > 0).then(|| *s = &s[n..]).ok_or("digit")
    }

    fn hex4(s: &mut &str) -> Res<u16> {
        let h = s
            .get(..4)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("u")?;
        *s = &s[4..];
        u16::from_str_radix(h, 16).map_err(|_| "u")
    }

    fn parse_str(s: &mut &str) -> Res<String> {
        *s = s.strip_prefix('"').ok_or("quote")?;
        let mut out = String::new();
        while let Some(c) = s.chars().next() {
            *s = &s[c.len_utf8()..];
            match c {
                '"' => return Ok(out),
                '\0'..='\x1f' => return Err("ctrl"),
                '\\' => {
                    let e = s.chars().next().ok_or("eof")?;
                    *s = &s[e.len_utf8()..];
                    if let Some(i) = "\"\\/bfnrt".find(e) {
                        out.push(b"\"\\/\x08\x0c\n\r\t"[i] as char);
                    } else if e == 'u' {
                        let hi = hex4(s)?;
                        let cp = if (0xD800..=0xDBFF).contains(&hi) {
                            *s = s.strip_prefix("\\u").ok_or("sur")?;
                            let lo = hex4(s)?;
                            if !(0xDC00..=0xDFFF).contains(&lo) {
                                return Err("sur");
                            }
                            0x10000 + ((u32::from(hi) - 0xD800) << 10) + (u32::from(lo) - 0xDC00)
                        } else {
                            u32::from(hi)
                        };
                        out.push(char::from_u32(cp).ok_or("sur")?);
                    } else {
                        return Err("esc");
                    }
                }
                _ => out.push(c),
            }
        }
        Err("eof")
    }

    fn seq(s: &mut &str, end: char, mut f: impl FnMut(&mut &str) -> Res<()>) -> Res<()> {
        *s = s.trim_start_matches(WS);
        if let Some(r) = s.strip_prefix(end) {
            *s = r;
            return Ok(());
        }
        loop {
            *s = s.trim_start_matches(WS);
            f(s)?;
            *s = s.trim_start_matches(WS);
            if let Some(r) = s.strip_prefix(',') {
                *s = r;
            } else {
                *s = s.strip_prefix(end).ok_or("delim")?;
                return Ok(());
            }
        }
    }

    fn parse_val(s: &mut &str) -> Res<Json> {
        *s = s.trim_start_matches(WS);
        if let Some(r) = s.strip_prefix('{') {
            *s = r;
            let mut m = BTreeMap::new();
            seq(s, '}', |s| {
                let k = parse_str(s)?;
                *s = s.trim_start_matches(WS).strip_prefix(':').ok_or(":")?;
                m.insert(k, parse_val(s)?)
                    .is_none()
                    .then_some(())
                    .ok_or("dup")
            })?;
            return Ok(Json::Obj(m));
        }
        if let Some(r) = s.strip_prefix('[') {
            *s = r;
            let mut a = Vec::new();
            seq(s, ']', |s| {
                a.push(parse_val(s)?);
                Ok(())
            })?;
            return Ok(Json::Arr(a));
        }
        if s.starts_with('"') {
            return parse_str(s).map(Json::Str);
        }
        for (lit, out) in [
            ("true", Json::Bool(true)),
            ("false", Json::Bool(false)),
            ("null", Json::Null),
        ] {
            if let Some(r) = s.strip_prefix(lit) {
                *s = r;
                return Ok(out);
            }
        }
        let orig = *s;
        *s = s.strip_prefix('-').unwrap_or(s);
        if let Some(r) = s.strip_prefix('0') {
            *s = r;
        } else {
            digs(s)?;
        }
        if let Some(r) = s.strip_prefix('.') {
            *s = r;
            digs(s)?;
        }
        if let Some(r) = s.strip_prefix(['e', 'E']) {
            *s = r.strip_prefix(['+', '-']).unwrap_or(r);
            digs(s)?;
        }
        let slice = &orig[..orig.len() - s.len()];
        slice
            .parse::<f64>()
            .is_ok_and(f64::is_finite)
            .then(|| Json::Num(slice.into()))
            .ok_or("inf")
    }

    pub(crate) fn parse_strict(mut src: &str) -> Res<Json> {
        let v = parse_val(&mut src)?;
        src.trim_start_matches(WS)
            .is_empty()
            .then_some(v)
            .ok_or("tail")
    }
}

fn svg(doc: &str) -> El {
    let root = parse(doc).unwrap();
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("data-provenance"), Some("[I] UNCALIBRATED"));
    assert!(
        root.find("text")
            .iter()
            .any(|el| el.text == "[I] UNCALIBRATED")
    );
    root
}

fn value(el: &El, key: &str) -> f64 {
    el.attr(key).unwrap().parse().unwrap()
}

#[test]
fn paired_bars_match_ranked_inputs_and_common_scale() {
    let rows = SignoffDashboard::demo().workloads;
    let root = svg(&render_sobol_tornado_svg(&rows).unwrap());
    let mut want = Expect::new();
    let mut bars = root
        .find("rect")
        .into_iter()
        .filter(|el| el.attr("data-factor").is_some());
    for (i, w) in rows.iter().enumerate() {
        let mut factors = w.factors.clone();
        factors.sort_by(|a, b| b.s_ti.partial_cmp(&a.s_ti).unwrap());
        for (j, f) in factors.iter().enumerate() {
            for (series, v, height) in [("s-ti", f.s_ti, 18.0), ("s-i", f.s_i, 8.0)] {
                want.insert((format!("{series}-{i}"), j), v);
                let bar = bars.next().unwrap();
                assert_eq!(bar.attr("data-factor"), Some(f.factor.label()));
                assert_eq!(value(bar, "height"), height);
                assert_eq!(value(bar, "x"), 96.0);
                assert!((value(bar, "width") - v * 448.0).abs() < 0.0051);
            }
        }
        for (j, rate) in w.win_rates.iter().enumerate() {
            want.insert((format!("win-rate-{j}"), i), *rate);
        }
    }
    assert!(bars.next().is_none());
    for (j, rate) in [0.2, 0.0, 0.0, 0.8, 0.0].into_iter().enumerate() {
        want.insert((format!("win-rate-{j}"), 5), rate);
    }
    check(&root, &want);
}

#[test]
fn stacked_shares_and_ties_have_canonical_geometry() {
    let mut rows = SignoffDashboard::demo().workloads;
    rows.truncate(1);
    rows[0].win_rates = [0.125, 0.25, 0.375, 0.25, 0.0];
    for f in &mut rows[0].factors {
        f.s_ti = 0.75;
        f.s_i = 0.25;
    }
    rows[0].factors.reverse();
    let root = svg(&render_sobol_tornado_svg(&rows).unwrap());
    let rects = root.find("rect");
    let mut x = 182.0;
    for (j, el) in rects
        .iter()
        .filter(|e| e.attr("data-index") == Some("0") && e.attr("data-architecture").is_some())
        .enumerate()
    {
        let width = 592.0 * rows[0].win_rates[j];
        assert_eq!(el.attr("data-architecture"), Some(ARCHITECTURES[j]));
        assert_eq!(value(el, "x"), x);
        assert_eq!(value(el, "width"), width);
        x += width;
    }
    assert_eq!(x, 774.0);
    let names: Vec<_> = rects
        .iter()
        .filter(|el| el.attr("data-series") == Some("s-ti-0"))
        .map(|el| {
            assert_eq!(value(el, "width"), 168.0);
            el.attr("data-factor").unwrap()
        })
        .collect();
    assert_eq!(
        names,
        ["Process", "V_DD", "Temperature", "Tank Q", "Optical Loss"]
    );
}

#[test]
fn equilibrium_lines_exclude_the_failed_solve_and_keep_exact_margins() {
    let data = SignoffDashboard::demo().thermal;
    let root = svg(&render_thermal_bifurcation_svg(&data).unwrap());
    let mut want = Expect::new();
    want.insert(("t-max".into(), 0), 450.0);
    want.insert(("gain-limit".into(), 0), 1.0);
    for i in 0..2 {
        want.insert(("r-crit".into(), i), 9.665);
        want.insert(("r-nominal".into(), i), 8.0);
    }
    let lines = root.find("polyline");
    assert_eq!(lines.len(), 8);
    let mut dots = root
        .find("circle")
        .into_iter()
        .filter(|n| n.attr("data-tiers").is_some());
    for (panel, series) in ["junction-k", "gain"].iter().enumerate() {
        for (i, curve) in data.curves.iter().enumerate() {
            let mut stable = Vec::new();
            for (j, p) in curve.points.iter().enumerate() {
                let v = if panel == 0 {
                    p.junction_k
                } else {
                    p.loop_gain
                };
                want.insert((format!("{series}-{}", curve.tiers), j), v);
                let dot = dots.next().unwrap();
                assert_eq!(value(dot, "data-r-th-k-per-w"), p.r_th_k_per_w);
                assert_eq!(value(dot, "data-tiers"), f64::from(curve.tiers));
                if p.state == Stability::Stable {
                    assert_eq!(dot.attr("data-state"), Some("Stable"));
                    stable.push(format!(
                        "{},{}",
                        dot.attr("cx").unwrap(),
                        dot.attr("cy").unwrap()
                    ));
                } else {
                    assert_eq!(dot.attr("data-state"), Some("ThermalRunaway"));
                    assert!(dot.attr("class").unwrap().starts_with('o'));
                }
                if p.r_th_k_per_w == 8.0 {
                    assert_eq!(value(dot, "r"), 5.0);
                    want.insert(("stability-margin".into(), i), 1.0 - p.loop_gain);
                }
            }
            assert_eq!(
                lines[panel * 4 + i].attr("points").unwrap(),
                stable.join(" ")
            );
        }
    }
    assert!(dots.next().is_none());
    check(&root, &want);
    let zones: Vec<_> = root
        .find("rect")
        .into_iter()
        .filter(|n| n.attr("data-region") == Some("ThermalRunaway"))
        .collect();
    assert_eq!(zones.len(), 2);
    for zone in zones {
        assert!(value(zone, "width") > 0.0);
        assert!((value(zone, "x") + value(zone, "width") - 972.0).abs() < 0.01);
        assert!(
            root.find("line")
                .iter()
                .any(|line| line.attr("data-series") == Some("r-crit")
                    && line.attr("x1") == zone.attr("x")
                    && line.attr("x2") == zone.attr("x"))
        );
    }
}

fn series<'a>(root: &'a El, name: &str, idx: Option<usize>) -> Vec<&'a El> {
    let mut all = Vec::new();
    root.walk(None, &mut all);
    let idx_s = idx.map(|i| i.to_string());
    all.into_iter()
        .map(|(e, _)| e)
        .filter(|e| {
            e.attr("data-series") == Some(name)
                && idx_s
                    .as_deref()
                    .is_none_or(|s| e.attr("data-index") == Some(s))
        })
        .collect()
}

fn strict(output: &SignoffOutput) {
    use strict_json::same;
    fn src(el: &El) -> &str {
        el.attr("data-source").unwrap()
    }
    let page = parse(&output.html).unwrap();
    let raw = &page.find("template")[0].text;
    assert_eq!(raw, &output.json);
    let data = strict_json::parse_strict(raw).unwrap();
    assert_eq!(data.get("schema").as_str(), "recant.viz.signoff.v1");
    assert_eq!(data.get("provenance").as_str(), "[I] UNCALIBRATED");
    assert_eq!(data.get("note").as_str(), page.find("p")[0].text);
    let (a, b) = (
        parse(&output.sobol_svg).unwrap(),
        parse(&output.thermal_svg).unwrap(),
    );
    assert_eq!(page.find("svg").len(), 2);
    for root in [&a, &b] {
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
        let mut all = Vec::new();
        root.walk(None, &mut all);
        for (el, _) in all {
            if el.attr("data-series").is_some() {
                assert!(el.attr("data-index").is_some() && el.attr("data-source").is_some());
            }
        }
    }
    assert_eq!(
        b.find("desc")[0].text,
        data.get("thermal").get("label").as_str()
    );
    let (rows, archs) = (
        data.get("workloads").as_arr(),
        data.get("architectures").as_arr(),
    );
    for (j, rate) in data.get("mean_win_rates").as_arr().iter().enumerate() {
        same(
            src(series(&a, &format!("win-rate-{j}"), Some(rows.len()))[0]),
            rate.as_f64(),
        );
    }
    let groups: Vec<_> = a
        .find("g")
        .into_iter()
        .filter(|e| e.attr("data-workload").is_some())
        .collect();
    for (idx, row) in rows.iter().enumerate() {
        assert_eq!(
            groups[idx].attr("data-workload"),
            Some(row.get("name").as_str())
        );
        let factors = row.get("factors").as_arr();
        let mut sub = Vec::new();
        groups[idx].walk(None, &mut sub);
        for (el, _) in sub
            .into_iter()
            .filter(|(e, _)| e.attr("data-factor").is_some())
        {
            let (key, num) = el.attr("data-series").unwrap().rsplit_once('-').unwrap();
            assert_eq!(num.parse::<usize>().unwrap(), idx);
            let f = &factors[el.attr("data-index").unwrap().parse::<usize>().unwrap()];
            assert_eq!(el.attr("data-factor"), Some(f.get("factor").as_str()));
            same(src(el), f.get(&key.replace('-', "_")).as_f64());
        }
        for (j, rate) in row.get("win_rates").as_arr().iter().enumerate() {
            let bar = series(&a, &format!("win-rate-{j}"), Some(idx))[0];
            assert_eq!(bar.attr("data-architecture"), Some(archs[j].as_str()));
            same(src(bar), rate.as_f64());
        }
    }
    let t = data.get("thermal");
    for (name, field) in [
        ("r-crit", "r_crit_k_per_w"),
        ("r-nominal", "nominal_r_th_k_per_w"),
        ("t-max", "t_max_k"),
    ] {
        same(src(series(&b, name, None)[0]), t.get(field).as_f64());
    }
    let nominal = t.get("nominal_r_th_k_per_w").as_f64();
    for (i, curve) in t.get("curves").as_arr().iter().enumerate() {
        let (tiers, points) = (curve.get("tiers").as_u64(), curve.get("points").as_arr());
        for (key, field) in [("junction-k", "junction_k"), ("gain", "loop_gain")] {
            let dots = series(&b, &format!("{key}-{tiers}"), None);
            assert_eq!(dots.len(), points.len());
            for (dot, p) in dots.into_iter().zip(points) {
                same(
                    dot.attr("data-r-th-k-per-w").unwrap(),
                    p.get("r_th_k_per_w").as_f64(),
                );
                same(src(dot), p.get(field).as_f64());
                assert_eq!(dot.attr("data-state"), Some(p.get("state").as_str()));
            }
        }
        let nom: Vec<_> = points
            .iter()
            .filter(|p| p.get("r_th_k_per_w").as_f64() == nominal)
            .collect();
        assert_eq!(nom.len(), 1);
        let margin = curve.get("stability_margin").as_f64();
        assert_eq!(
            margin.to_bits(),
            (1.0 - nom[0].get("loop_gain").as_f64()).to_bits()
        );
        same(src(series(&b, "stability-margin", Some(i))[0]), margin);
    }
}

#[test]
fn canonical_page_embeds_the_two_standalone_charts() {
    let mut d = SignoffDashboard::demo();
    let out = d.render().unwrap();
    assert_eq!(out, d.render().unwrap());
    assert_eq!(
        out.sobol_svg,
        render_sobol_tornado_svg(&d.workloads).unwrap()
    );
    assert_eq!(
        out.thermal_svg,
        render_thermal_bifurcation_svg(&d.thermal).unwrap()
    );
    assert!(out.html.starts_with("<!DOCTYPE html>"));
    assert!(out.html.contains(&out.sobol_svg) && out.html.contains(&out.thermal_svg));
    assert!(out.html.contains("<strong>[I] UNCALIBRATED</strong>"));
    assert!(out.html.contains("[A] TT"));
    let page = out.html.replace("xmlns=\"http://www.w3.org/2000/svg\"", "");
    for forbidden in [
        "http:",
        "https:",
        "<script",
        "href=",
        "src=",
        "url(",
        "@font-face",
    ] {
        assert!(!page.contains(forbidden));
    }
    strict(&out);
    d.workloads.reverse();
    d.thermal.curves.reverse();
    for w in &mut d.workloads {
        w.factors.reverse();
    }
    assert_eq!(out, d.render().unwrap());
}

#[test]
fn hostile_text_round_trips_and_cannot_create_markup() {
    let mut d = SignoffDashboard::demo();
    let raw = r#"</template><script>&"'\ Ω"#;
    d.workloads[0].name = raw.into();
    d.thermal.label = raw.into();
    d.note = raw.into();
    let out = d.render().unwrap();
    let esc = "&lt;/template&gt;&lt;script&gt;&amp;&quot;&#39;";
    assert!(out.sobol_svg.contains(esc) && out.thermal_svg.contains(esc));
    assert!(!out.html.contains("<script"));
    assert!(!out.json.contains(['<', '>', '&']));
    assert!(out.json.contains(r#"\u003cscript\u003e\u0026\"'\\"#));
    strict(&out);
}

#[test]
fn demo_tracks_the_energy_winners_and_balanced_stack_equations() {
    let d = SignoffDashboard::demo();
    let anchors = [
        ("fft8_q15", 3, 0.3148661206059937, 0.3302157369468169),
        ("fir", 3, 0.4073977340303396, 0.4202776295951497),
        ("arx_feistel", 0, 0.2904760982199607, 0.30642131012989776),
        ("baby_jev_tcn", 3, 0.4095144729785509, 0.4187927964710016),
        ("rev_transformer", 3, 0.4156017230210249, 0.4247397701756018),
    ];
    assert_eq!(d.workloads.len(), anchors.len());
    for (row, (key, winner, first, total)) in d.workloads.iter().zip(anchors) {
        assert_eq!(row.name, key);
        assert_eq!(row.win_rates[winner], 1.0);
        let vdd = row
            .factors
            .iter()
            .find(|f| f.factor.label() == "V_DD")
            .unwrap();
        assert_eq!((vdd.s_i, vdd.s_ti), (first, total));
    }
    let power_w = [
        0.2797496942952785,
        0.56512746173555,
        1.1625762346621324,
        2.5182940669104417,
    ];
    for (curve, clock) in d.thermal.curves.iter().zip(power_w) {
        for p in &curve.points {
            let rise = p.junction_k - 358.15;
            let leakage = f64::from(curve.tiers) * 0.01 * ((p.junction_k - 298.15) / 22.0).exp2();
            let slope = leakage * std::f64::consts::LN_2 / 22.0 + 0.001536;
            assert!((p.loop_gain - p.r_th_k_per_w * slope).abs() < 1e-12);
            if p.state == Stability::Stable {
                let power = clock + leakage + 0.106624 + 0.001536 * rise;
                assert!((rise - p.r_th_k_per_w * power).abs() < 1e-9);
            } else {
                assert_eq!((curve.tiers, p.r_th_k_per_w), (8, 9.665));
                assert!(p.loop_gain >= 1.0);
            }
        }
    }
}
