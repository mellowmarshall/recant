#![doc = "Replay the live signoff models and read back the exported documents."]

#[path = "viz/spatial_signoff_panels.rs"]
mod panels;
#[path = "viz/signoff/strict_json.rs"]
mod strict_json;
#[path = "viz/xml.rs"]
mod xml;

use recant_energy::spatial_reliability as energy;
use recant_engine::spatial_thermal as engine;
use recant_sim::spatial_transient as transient;
use recant_spice::schedule_signoff as spice;
use recant_viz::spatial_signoff_atlas::*;
use std::{collections::BTreeSet, fs};
use strict_json::{Json, parse_strict};
use xml::parse;

const BADGE: &str = "[I] UNCALIBRATED";

fn capture() -> Bundle {
    render_bundle(&build_atlas(capture_canonical().unwrap()).unwrap()).unwrap()
}

fn rows<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    j.get(key).as_arr()
}

fn matches_values(row: &Json, pairs: &[(&str, f64)]) {
    for &(key, value) in pairs {
        assert_eq!(row.get(key).as_f64().to_bits(), value.to_bits(), "{key}");
    }
}

#[test]
fn manifest_replays_all_three_live_suites() {
    let bundle = capture();
    let j = parse_strict(&bundle.json).unwrap();
    let suite = engine::run_suite().unwrap();
    let thermal = rows(&j, "thermal");
    assert_eq!((thermal.len(), suite.rows.len()), (80, 80));
    for r in &suite.rows {
        let check = |case: &&engine::Row| {
            case.workload == r.workload
                && case.fabric == r.fabric
                && case.depth == engine::Depth::Full
        };
        let base = suite
            .rows
            .iter()
            .find(check)
            .unwrap()
            .signoff
            .metrics
            .unwrap();
        let row = thermal
            .iter()
            .find(|t| {
                t.get("workload").as_str() == r.workload
                    && t.get("fabric").as_str() == r.fabric.key()
                    && t.get("depth").as_str() == r.depth.key()
            })
            .unwrap();
        let m = r.signoff.metrics.unwrap();
        let a = &r.activity;
        assert_eq!(
            row.get("verdict").as_str(),
            format!("{:?}", r.signoff.verdict)
        );
        assert_eq!(row.get("send_stalls").as_u64(), a.run.total_send_stalls);
        assert_eq!(row.get("recv_stalls").as_u64(), a.run.total_recv_stalls);
        matches_values(
            row,
            &[
                ("active", a.mean_duty()),
                (
                    "stalled",
                    a.islands.iter().map(|i| i.stalled).sum::<f64>() / a.islands.len() as f64,
                ),
                ("bit_rate_bps", a.bit_rate_bps()),
                ("peak_c", m.peak_temp_c),
                ("edp_j_s", m.edp_j_s),
                ("edp_full_ratio", m.edp_j_s / base.edp_j_s),
            ],
        );
    }
    let report = energy::suite(Default::default(), SAMPLES).unwrap();
    let years = report.mission.mission_years;
    assert_eq!(j.get("mission_years").as_f64(), years);
    assert_eq!(j.get("samples").as_u128(), SAMPLES as u128);
    assert_eq!(rows(&j, "aging").len(), report.scenarios.len());
    for (s, (name, t, c)) in report
        .scenarios
        .iter()
        .zip(transient::benchmarks::canonical())
    {
        let run = transient::solve(&t, &c).unwrap();
        let p = &s.nominal;
        assert_eq!(s.name, name);
        let row = named(&j, "aging", name);
        let life = p
            .links
            .iter()
            .map(|l| l.mttf_years)
            .reduce(f64::min)
            .unwrap();
        let shift = p
            .devices
            .iter()
            .map(|d| d.aging.nbti_v + d.aging.hci_v)
            .reduce(f64::max)
            .unwrap();
        let peak = run
            .islands
            .iter()
            .map(|i| i.t_max_c)
            .reduce(f64::max)
            .unwrap();
        matches_values(
            row,
            &[
                ("shift_v", shift),
                ("mttf_years", life),
                ("margin_years", life - years),
                ("peak_c", peak),
                ("cutoff_c", c.t_runaway_c),
            ],
        );
        assert_eq!(row.get("bol_pass").as_u64(), s.bol_pass as u64);
        assert_eq!(row.get("eol_pass").as_u64(), s.eol_pass as u64);
        assert_eq!(
            row.get("bol").as_str(),
            match p.bol {
                transient::TransientVerdict::Pass => "Pass",
                transient::TransientVerdict::ThermalRunaway { .. } => "Runaway",
                other => panic!("{other:?}"),
            }
        );
        match p.eol {
            Some(v) => assert_eq!(row.get("eol").as_str(), format!("{v:?}")),
            None => assert!(row.get("eol").is_null()),
        }
    }
    assert_eq!(rows(&j, "cryo").len(), 3);
    for (row, k) in rows(&j, "cryo").iter().zip([300.0, 77.0, 4.0]) {
        let c = energy::cryo::regime(k).unwrap();
        matches_values(
            row,
            &[
                ("temperature_k", k),
                ("tank_q", c.tank_q),
                ("f_opt_hz", c.f_opt_hz),
                ("min_energy_j", c.min_energy_j),
            ],
        );
    }
    let benches = spice::canonical_benchmarks();
    assert_eq!(rows(&j, "schedules").len(), benches.len());
    for b in benches {
        let row = named(&j, "schedules", &b.id);
        for c in &b.candidates {
            if c.kind == spice::ScheduleKind::WorstSkew {
                continue;
            }
            let m = spice::analyze_candidate(&b, c).unwrap();
            assert_eq!(m.provenance, BADGE);
            matches_values(
                row.get(&c.name),
                &[
                    ("papr", m.analytical_ripple_papr),
                    ("variance_f2", m.phase_load_variance_f2),
                ],
            );
        }
    }
}

fn named<'a>(j: &'a Json, domain: &str, name: &str) -> &'a Json {
    rows(j, domain)
        .iter()
        .find(|r| r.get("name").as_str() == name)
        .unwrap()
}

fn scores(bundle: &Bundle, j: &Json, name: &str, counts: [usize; 3]) {
    let card = named(j, "scorecard", name);
    for (k, count) in ["pass", "warn", "fail"].into_iter().zip(counts) {
        assert_eq!(card.get(k).as_u64(), count as u64);
    }
    let [p, w, f] = counts;
    assert!(
        bundle
            .html
            .contains(&format!("{p} Pass  ·  {w} Warn  ·  {f} Fail"))
    );
    assert!(
        bundle
            .markdown
            .contains(&format!("| {name} | {p} | {w} | {f} |"))
    );
}

#[test]
fn panels_match_the_manifest_and_have_bounded_geometry() {
    let bundle = capture();
    let j = parse_strict(&bundle.json).unwrap();
    assert_eq!(
        j.get("schema").as_str(),
        "recant.viz.spatial_signoff_atlas.v1"
    );
    assert_eq!(j.get("provenance").as_str(), BADGE);
    assert_eq!(j.get("edition").as_str(), "2028");
    assert!(!j.get("calibrated").as_bool());
    assert!(!j.get("spice_executed").as_bool());
    assert_eq!(j.opt("svgs").unwrap().as_arr().len(), MAX_PANELS);
    assert_eq!(bundle.svgs.len(), 3);
    let page = parse(&bundle.html).unwrap();
    assert_eq!(page.find("template")[0].text, bundle.json);
    assert_eq!(page.find("svg").len(), MAX_PANELS);
    assert_eq!(page.find("strong")[0].text, BADGE);
    assert!(bundle.markdown.contains(BADGE));
    panels::verify(&bundle, &j);
    assert_eq!(rows(&j, "scorecard").len(), 3);
    let mut nodes = Vec::new();
    page.walk(None, &mut nodes);
    for (el, _) in nodes {
        assert!(!matches!(
            el.name.as_str(),
            "script" | "iframe" | "image" | "foreignObject"
        ));
        for (k, v) in &el.attrs {
            assert!(!k.starts_with("on") && k != "src");
            if k == "href" {
                assert!(v.starts_with('#'));
            }
        }
    }
    let mut thermal = [0; 3];
    for r in rows(&j, "thermal") {
        let bucket = match r.get("verdict").as_str() {
            "Pass" if r.get("edp_full_ratio").as_f64() <= 1.0 => 0,
            "Pass" => 1,
            _ => 2,
        };
        thermal[bucket] += 1;
    }
    scores(&bundle, &j, "Thermal", thermal);
    scores(&bundle, &j, "Aging", [2, 1, 1]);
    scores(&bundle, &j, "Schedule", [4, 0, 0]);
}

#[test]
fn adversarial_names_and_rejected_telemetry() {
    use SignoffAtlasError::*;
    let data = capture_canonical().unwrap();
    let change = |edit: &dyn Fn(&mut Telemetry)| {
        let mut d = data.clone();
        edit(&mut d);
        build_atlas(d).unwrap_err()
    };
    assert!(matches!(change(&|d| d.thermal.clear()), Empty("thermal")));
    assert!(matches!(change(&|d| d.aging.clear()), Empty("aging")));
    assert!(matches!(change(&|d| d.cryo.clear()), Empty("cryo")));
    assert!(matches!(
        change(&|d| d.schedules.clear()),
        Empty("schedule")
    ));
    assert!(matches!(
        change(&|d| d.thermal.resize(MAX_ROWS + 1, d.thermal[0].clone())),
        TooManyRows(_)
    ));
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            change(&|d| d.thermal[0].edp_j_s = v),
            NonFinite(_)
        ));
        assert!(matches!(
            change(&|d| d.thermal[0].stalled = v),
            NonFinite(_)
        ));
        assert!(matches!(change(&|d| d.aging[0].shift_v = v), NonFinite(_)));
        assert!(matches!(
            change(&|d| d.aging[0].mttf_years = v),
            NonFinite(_)
        ));
        assert!(matches!(
            change(&|d| d.cryo[0].min_energy_j = v),
            NonFinite(_)
        ));
        assert!(matches!(
            change(&|d| d.schedules[0].phase_balanced.variance_f2 = v),
            NonFinite(_)
        ));
        assert!(matches!(
            change(&|d| d.schedules[0].unbalanced.papr = v),
            NonFinite(_)
        ));
    }
    for v in [0.0, -1.0] {
        assert!(matches!(
            change(&|d| d.thermal[0].bit_rate_bps = v),
            Invalid(_)
        ));
        assert!(matches!(change(&|d| d.thermal[0].peak_c = v), Invalid(_)));
        assert!(matches!(
            change(&|d| d.cryo[0].temperature_k = v),
            Invalid(_)
        ));
        assert!(matches!(change(&|d| d.cryo[0].f_opt_hz = v), Invalid(_)));
        assert!(matches!(
            change(&|d| d.schedules[0].unbalanced.papr = v),
            Invalid(_)
        ));
    }
    assert!(matches!(change(&|d| d.thermal[0].active = 1.0), Invalid(_)));
    assert!(matches!(
        change(&|d| d.thermal[1] = d.thermal[0].clone()),
        Invalid(_)
    ));
    assert!(matches!(
        change(&|d| d.thermal.retain(|r| r.depth != engine::Depth::Full)),
        Empty(_)
    ));
    assert!(matches!(
        change(&|d| d.thermal[3].edp_j_s = f64::from_bits(1)),
        NonFinite(_)
    ));
    assert!(matches!(
        change(&|d| d.aging[0].eol_pass = d.samples + 1),
        Invalid(_)
    ));
    assert!(matches!(
        change(&|d| d.schedules[0].phase_balanced.variance_f2 = -1.0),
        Invalid(_)
    ));
    for name in ["", "\n", "\u{0}", "\u{ffff}", &"x".repeat(513)] {
        assert!(matches!(
            change(&|d| d.aging[0].name = name.into()),
            Invalid(_)
        ));
    }
    let mut compare = data.clone();
    let pair = &mut compare.schedules[0];
    std::mem::swap(&mut pair.unbalanced, &mut pair.phase_balanced);
    compare.schedules[1].unbalanced = compare.schedules[1].phase_balanced;
    let bundle = render_bundle(&build_atlas(compare).unwrap()).unwrap();
    scores(
        &bundle,
        &parse_strict(&bundle.json).unwrap(),
        "Schedule",
        [2, 1, 1],
    );

    let mut custom = data;
    let name = r#"<script>&"'|`</script>\\Ω"#;
    custom.aging[0].name = name.into();
    custom.schedules[0].name = name.into();
    for r in &mut custom.thermal {
        if r.workload == "fft8_spatial_dsp" {
            r.workload = name.into();
        }
    }
    let out = render_bundle(&build_atlas(custom).unwrap()).unwrap();
    let j = parse_strict(&out.json).unwrap();
    assert!(!out.json.contains(['<', '>', '&']));
    for key in ["aging", "schedules"] {
        named(&j, key, name);
    }
    assert!(
        rows(&j, "thermal")
            .iter()
            .any(|r| r.get("workload").as_str() == name)
    );
    let page = parse(&out.html).unwrap();
    assert_eq!(page.find("template")[0].text, out.json);
    assert!(page.find("script").is_empty());
    for svg in out.svgs.values() {
        assert!(svg.contains("&lt;script&gt;&amp;&quot;&#39;"));
        let doc = parse(svg).unwrap();
        assert!(
            doc.find("g")
                .iter()
                .any(|g| g.attr("data-name") == Some(name))
        );
    }
    assert!(!out.markdown.contains("<script>"));
    assert!(
        out.markdown
            .contains("&#60;script&#62;&#38;&#34;&#39;&#124;&#96;")
    );
}

#[test]
fn independent_exports_are_identical_even_with_reordered_inputs() {
    let dir = std::env::temp_dir().join(format!("recant-spatial-signoff-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let (a, b) = (dir.join("a"), dir.join("b"));
    export_dir(&build_atlas(capture_canonical().unwrap()).unwrap(), &a).unwrap();
    let mut fresh = capture_canonical().unwrap();
    fresh.thermal.reverse();
    fresh.aging.reverse();
    fresh.cryo.reverse();
    fresh.schedules.reverse();
    export_dir(&build_atlas(fresh).unwrap(), &b).unwrap();
    let files = [
        "index.html",
        "manifest.json",
        "summary.md",
        "thermal.svg",
        "reliability.svg",
        "schedule.svg",
    ];
    for path in [&a, &b] {
        let names = fs::read_dir(path)
            .unwrap()
            .map(|p| p.unwrap().file_name().into_string().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(names, files.map(str::to_owned).into_iter().collect());
    }
    for name in files {
        let bytes = fs::read(a.join(name)).unwrap();
        assert!(
            !bytes.is_empty() && bytes == fs::read(b.join(name)).unwrap(),
            "{name}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
