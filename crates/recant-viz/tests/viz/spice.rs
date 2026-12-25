//! View 8: every plotted value checked against the committed SPICE
//! records, read here from the files themselves, and the refusals.

use std::collections::BTreeMap;

use recant_viz::spice_records::{self, README_PATH, RESTART_PATH};
use recant_viz::spice_view::{gate3c_svg, restart_svg};

use crate::expect::{self, Expect};
use crate::xml::{El, parse};

const RESTART: &str = include_str!("../../../recant-energy/data/lal2_restart.tsv");
const README: &str = include_str!("../../../recant-spice/README.md");

/// The restart records, from the TSV text: per pick (legend text), each
/// condition as (corner rank, temperature, break-even), sorted.
fn restart_rows() -> BTreeMap<String, Vec<(usize, i64, f64)>> {
    let mut corners: Vec<String> = Vec::new();
    let mut out: BTreeMap<String, Vec<(usize, i64, f64)>> = BTreeMap::new();
    let body = RESTART.lines().filter(|l| !l.starts_with('#')).skip(1);
    for l in body {
        let c: Vec<&str> = l.split('\t').collect();
        assert_eq!(c.len(), 12, "{l}");
        if !corners.iter().any(|k| k == c[4]) {
            corners.push(c[4].to_string());
        }
        let mhz = c[0].parse::<f64>().unwrap() / 1e6;
        let pick = format!("{mhz} MHz {} {} V", c[1], c[2]);
        let rank = corners.iter().position(|k| k == c[4]).unwrap();
        let row = (rank, c[5].parse().unwrap(), c[11].parse().unwrap());
        out.entry(pick).or_default().push(row);
    }
    for v in out.values_mut() {
        v.sort_by_key(|a| (a.0, a.1));
    }
    out
}

/// Every datum the restart figure must carry.
pub fn restart_expect() -> Expect {
    let mut e = Expect::new();
    for (pick, rows) in restart_rows() {
        for (k, (_, _, v)) in rows.iter().enumerate() {
            e.insert((pick.clone(), k), *v);
        }
    }
    e
}

/// The Gate 3c section of the README.
fn section() -> &'static str {
    let at = README.find("## Gate 3c Law (b) `c1536`").unwrap();
    &README[at..]
}

/// `svg` is the Gate 3c figure: its verdict is the README's, each η and
/// bar is written in the η table as `slice / bank` on its row or header,
/// and each band is in the band line, in order.
pub fn check_gate3c(svg: &El) {
    let s = section();
    let verdict = svg.attr("data-verdict").unwrap();
    assert!(
        s.contains(&format!("c1536 VERDICT`: `{verdict}`")),
        "{verdict}"
    );
    assert_eq!(verdict, "CRITERION 3 PRIMARY PASS");
    assert_eq!(svg.attr("data-path"), Some(README_PATH));
    let table: Vec<&str> = s
        .lines()
        .skip_while(|l| !l.starts_with("| eta (high loop"))
        .take_while(|l| l.starts_with('|'))
        .collect();
    let rows = &table[2..];
    let data = expect::data(svg);
    let at = |series: &str, i: usize| data[&(series.to_string(), i)].clone();
    for (k, row) in rows.iter().enumerate() {
        let pair = format!("| `{} / {}` |", at("eta slice", k), at("eta bank", k));
        assert!(row.contains(&pair), "{row} has no {pair}");
    }
    let bars: Vec<(String, String)> = data
        .iter()
        .filter(|(k, _)| k.0.starts_with("bar "))
        .map(|(k, v)| (k.0.clone(), v.clone()))
        .collect();
    assert_eq!(bars.len(), 4);
    for (name, _) in bars.iter().filter(|b| b.0.ends_with(" slice")) {
        let base = name.trim_end_matches(" slice");
        let bank = &data[&(format!("{base} bank"), 0)];
        let cell = format!("{} `{} / {bank}`", &base[4..], data[&(name.clone(), 0)]);
        assert!(table[0].contains(&cell), "header has no {cell}");
    }
    let key = "Worst band per 256-cycle window: `";
    let band = &s[s.find(key).unwrap() + key.len()..];
    let band: Vec<&str> = band[..band.find('`').unwrap()]
        .trim_end_matches('%')
        .split(',')
        .map(str::trim)
        .collect();
    for (k, v) in band.iter().enumerate() {
        assert_eq!(at("worst_band", k), *v);
    }
    assert_eq!(data.len(), rows.len() * 2 + 4 + band.len());
}

#[test]
fn the_restart_figure_carries_every_committed_record() {
    let (picks, _) = spice_records::committed().unwrap();
    let root = parse(&restart_svg(&picks).unwrap()).unwrap();
    assert_eq!(root.attr("data-view"), Some("restart"));
    assert_eq!(root.attr("data-path"), Some(RESTART_PATH));
    let e = restart_expect();
    assert_eq!(e.len(), 30);
    assert_eq!(restart_rows().len(), 2);
    assert!(restart_rows().values().all(|v| v.len() == 15));
    expect::check(&root, &e);
}

#[test]
fn the_gate3c_figure_carries_the_recorded_outcome() {
    let (_, g) = spice_records::committed().unwrap();
    let root = parse(&gate3c_svg(&g).unwrap()).unwrap();
    assert_eq!(root.attr("data-view"), Some("gate3c"));
    check_gate3c(&root);
    for (label, s, b) in &g.rows {
        for (_, fs, fb) in &g.bars {
            assert!(s >= fs && b >= fb, "{label} under a bar");
        }
    }
}

#[test]
fn the_records_refuse_what_is_not_there() {
    let wrong = RESTART.replacen("breakeven_cycles", "breakeven", 1);
    assert!(spice_records::restart(&wrong).is_err());
    let unknown = RESTART.replacen("\t99.0", "\tx", 1);
    assert!(spice_records::restart(&unknown).is_err());
    assert!(spice_records::gate3c("").is_err());
    let no_band = section().replace("Worst band per 256-cycle window", "band");
    assert!(spice_records::gate3c(&no_band).is_err());
    let (picks, mut g) = spice_records::committed().unwrap();
    g.band[0] = f64::NAN;
    assert!(gate3c_svg(&g).is_err());
    assert!(restart_svg(&[]).is_err());
    let mut neg = picks.clone();
    neg[0].conditions[0].2 = -1.0;
    assert!(restart_svg(&neg).is_err());

    let mut empty_conds = picks.clone();
    empty_conds[0].conditions.clear();
    assert!(restart_svg(&empty_conds[..1]).is_err());

    let mut ragged = picks.clone();
    ragged[1].conditions.pop();
    assert!(restart_svg(&ragged).is_err());

    let mut empty_rows = g.clone();
    empty_rows.band[0] = 1.0;
    empty_rows.rows.clear();
    assert!(gate3c_svg(&empty_rows).is_err());

    let mut empty_band = g.clone();
    empty_band.band.clear();
    assert!(gate3c_svg(&empty_band).is_err());

    let truncated = concat!(
        "## Gate 3c Law (b) `c1536`\n",
        "`c1536 VERDICT`: `PASS`\n",
        "| eta (high loop, slice / bank) | val | Bar `0.5 / 0.5` |",
    );
    assert!(spice_records::gate3c(truncated).is_err());
}
