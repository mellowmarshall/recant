use super::{
    BADGE, Bundle, rows,
    strict_json::{Json, same},
    xml::{El, parse},
};
use std::collections::BTreeSet;

fn attr<'a>(el: &'a El, k: &str) -> &'a str {
    el.attr(k)
        .unwrap_or_else(|| panic!("{} missing {k}", el.name))
}

fn n(v: &str) -> f64 {
    let value = v.parse::<f64>().unwrap();
    assert!(value.is_finite());
    value
}

fn check_geometry(root: &El) {
    let vb = attr(root, "viewBox")
        .split_whitespace()
        .map(n)
        .collect::<Vec<_>>();
    assert_eq!(&vb[..2], &[0.0, 0.0]);
    let (w, h) = (vb[2], vb[3]);
    let mut all = Vec::new();
    root.walk(None, &mut all);
    let mut labels: Vec<(f64, f64, f64)> = Vec::new();
    for (el, _) in all {
        for (k, v) in &el.attrs {
            let bound = match k.as_str() {
                "x" | "cx" | "width" | "x1" | "x2" | "rx" => w,
                "y" | "cy" | "height" | "y1" | "y2" | "ry" => h,
                "r" => w.min(h),
                "points" | "d" => {
                    let values = v
                        .split(['M', 'L', 'Z', ',', ' '])
                        .filter(|v| !v.is_empty())
                        .map(n)
                        .collect::<Vec<_>>();
                    assert!(!values.is_empty() && values.len() % 2 == 0);
                    for xy in values.as_chunks::<2>().0 {
                        assert!((0.0..=w).contains(&xy[0]) && (0.0..=h).contains(&xy[1]));
                    }
                    continue;
                }
                _ => continue,
            };
            assert!((0.0..=bound).contains(&n(v)), "{k}={v}");
        }
        let x = el.attr("x").map_or(0.0, n);
        let y = el.attr("y").map_or(0.0, n);
        assert!(
            x + el.attr("width").map_or(0.0, n) <= w && y + el.attr("height").map_or(0.0, n) <= h
        );
        if el.name == "text" {
            let advance = match el.attr("class") {
                Some("title" | "flag") => 9.0,
                _ => 7.35,
            };
            let right = x + advance * el.text.chars().count() as f64;
            assert!(right <= w, "{}", el.text);
            for &(left, end, base) in &labels {
                assert!(
                    (y - base).abs() >= 15.0 || right <= left || end <= x,
                    "overlap at {}",
                    el.text
                );
            }
            labels.push((x, right, y));
        }
    }
}

fn bar(g: &El, key: &str, width: f64) {
    let rect = g
        .find("rect")
        .into_iter()
        .find(|r| r.attr("data-bar") == Some(key))
        .unwrap();
    assert!((n(attr(rect, "width")) - width).abs() <= 0.00501, "{key}");
}

fn displayed(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if (0.01..1e5).contains(&v.abs()) {
        format!("{v:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    } else {
        format!("{v:.2e}")
    }
}

fn fields(g: &El, row: &Json, required: &str) {
    let mut seen = BTreeSet::new();
    for el in g
        .children
        .iter()
        .filter(|e| e.attr("data-series").is_some() && e.name == "text")
    {
        let key = attr(el, "data-series");
        let source = attr(el, "data-source");
        let expected = if key == "candidate" {
            attr(g, "data-candidate").to_string()
        } else {
            match row.get(key) {
                Json::Str(s) => s.clone(),
                Json::Null => "—".into(),
                v => {
                    same(source, v.as_f64());
                    displayed(v.as_f64())
                }
            }
        };
        if !matches!(row.opt(key), Some(Json::Num(_))) {
            assert_eq!(source, expected);
        }
        assert_eq!(el.text, expected, "{key}");
        assert!(seen.insert(key));
    }
    assert_eq!(seen, required.split_whitespace().collect());
}

fn marker(g: &El, key: &str, value: f64, x: f64) {
    let l = g.find("line")[0];
    assert_eq!(attr(l, "data-series"), key);
    same(attr(l, "data-source"), value);
    for k in ["x1", "x2"] {
        assert!((n(attr(l, k)) - x).abs() <= 0.00501);
    }
}

fn check_row(g: &El, j: &Json, domain: &str, i: usize) {
    let data = rows(j, domain);
    let row = &data[i];
    let value = |k| row.get(k).as_f64();
    let max = |k: &str| data.iter().map(|r| r.get(k).as_f64()).fold(0.0, f64::max);
    let name = attr(g, "data-name");
    assert_eq!(g.find("title")[0].text, name);
    match domain {
        "thermal" => {
            assert_eq!(name, row.get("workload").as_str());
            fields(
                g,
                row,
                "fabric depth send_stalls recv_stalls edp_full_ratio peak_c active stalled verdict",
            );
            let desc = format!("{} bit/s · {} J s", value("bit_rate_bps"), value("edp_j_s"));
            assert_eq!(g.find("desc")[0].text, desc);
            let top = max("edp_full_ratio");
            marker(g, "full", 1.0, 418.0 + 86.0 / top);
            bar(g, "edp_full_ratio", 86.0 * value("edp_full_ratio") / top);
            for key in ["active", "stalled"] {
                bar(g, key, 84.0 * value(key));
            }
            let stalled = g
                .find("rect")
                .into_iter()
                .find(|r| r.attr("data-bar") == Some("stalled"))
                .unwrap();
            assert!((n(attr(stalled, "x")) - 784.0 - 84.0 * value("active")).abs() <= 0.00501);
        }
        "aging" => {
            assert_eq!(name, row.get("name").as_str());
            fields(
                g,
                row,
                "name peak_c cutoff_c shift_v mttf_years margin_years bol eol",
            );
            let top = max("peak_c").max(max("cutoff_c"));
            marker(
                g,
                "cutoff_c",
                value("cutoff_c"),
                270.0 + 194.0 * value("cutoff_c") / top,
            );
            bar(g, "peak_c", 194.0 * value("peak_c") / top);
            let passes = format!(
                "Paired passes   {} → {}",
                value("bol_pass"),
                value("eol_pass")
            );
            assert!(g.all_text().contains(&passes));
        }
        "cryo" => {
            fields(g, row, "temperature_k f_opt_hz tank_q min_energy_j");
            bar(
                g,
                "min_energy_j",
                312.0 * value("min_energy_j") / max("min_energy_j"),
            );
        }
        "schedules" => {
            assert_eq!(name, row.get("name").as_str());
            fields(g, row, "name");
            let candidates = ["unbalanced", "phase_balanced"];
            let groups = g.find("g");
            assert_eq!(groups.len(), 3);
            for (group, key) in groups[1..].iter().zip(candidates) {
                assert_eq!(attr(group, "data-candidate"), key);
                let load = row.get(key);
                fields(group, load, "candidate papr variance_f2");
                for (metric, width) in [("papr", 150.0), ("variance_f2", 164.0)] {
                    let top = data
                        .iter()
                        .flat_map(|s| candidates.map(|k| s.get(k).get(metric).as_f64()))
                        .fold(0.0, f64::max);
                    bar(group, metric, width * load.get(metric).as_f64() / top);
                }
            }
        }
        "scorecard" => {
            assert_eq!(name, row.get("name").as_str());
            fields(g, row, "name pass warn fail");
            assert!(g.all_text().contains(row.get("rule").as_str()));
        }
        _ => panic!("{domain}"),
    }
}

pub(super) fn verify(bundle: &Bundle, j: &Json) {
    let mut seen = BTreeSet::new();
    for file in rows(j, "svgs") {
        let svg = &bundle.svgs[file.as_str()];
        assert!(bundle.html.contains(svg));
        let root = parse(svg).unwrap();
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("data-provenance"), Some(BADGE));
        assert!(root.find("text").iter().any(|t| t.text == BADGE));
        check_geometry(&root);
        for g in root.find("g") {
            let Some(domain) = g.attr("data-row") else {
                continue;
            };
            let index = attr(g, "data-index").parse::<usize>().unwrap();
            assert!(seen.insert((domain.to_owned(), index)));
            check_row(g, j, domain, index);
        }
        if file.as_str() == "thermal.svg" {
            let headers = root
                .find("text")
                .into_iter()
                .filter(|t| t.attr("data-series") == Some("workload"))
                .map(|t| {
                    assert_eq!(t.text, attr(t, "data-source"));
                    t.text.as_str()
                })
                .collect::<Vec<_>>();
            let mut expected = rows(j, "thermal")
                .iter()
                .map(|r| r.get("workload").as_str())
                .collect::<Vec<_>>();
            expected.dedup();
            assert_eq!(headers, expected);
        }
    }
    for domain in ["thermal", "aging", "cryo", "schedules", "scorecard"] {
        for i in 0..rows(j, domain).len() {
            assert!(seen.remove(&(domain.to_owned(), i)));
        }
    }
    assert!(seen.is_empty());
}
