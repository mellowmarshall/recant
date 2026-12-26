//! Integration tests for `recant_viz::pareto_svg`: log-log rendering, exact 2D
//! Pareto dominance frontier, distinct architecture markers, provenance badges,
//! XML escaping, determinism, and fail-closed `VizError` validation.

use recant_viz::pareto_svg::{
    ARCHITECTURE_STYLES, Architecture, MAX_PARETO_POINTS, ParetoChartSpec, ParetoDatum,
    ProvenanceTag, VizError, compute_pareto_frontier_2d, dominates_2d, render_pareto_svg,
    style_for,
};

use crate::xml::parse;

fn sample_points() -> Vec<ParetoDatum> {
    vec![
        ParetoDatum {
            label: "2LAL 1 MHz".to_string(),
            architecture: Architecture::Adiabatic2Lal,
            latency_s: 1.0e-6,
            energy_per_op_j: 2.5e-15,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: "slow adiabatic ramp".to_string(),
        },
        ParetoDatum {
            label: "2LAL 10 MHz".to_string(),
            architecture: Architecture::Adiabatic2Lal,
            latency_s: 1.0e-7,
            energy_per_op_j: 8.0e-15,
            provenance: ProvenanceTag::CalibratedSim,
            note: "stage2-10MHz closed gate".to_string(),
        },
        ParetoDatum {
            label: "S2LAL 10 MHz (dominated)".to_string(),
            architecture: Architecture::AdiabaticS2lal,
            latency_s: 2.0e-7,
            energy_per_op_j: 2.0e-14,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: "dominated by 2LAL 10 MHz".to_string(),
        },
        ParetoDatum {
            label: "Photonic LiNbO3 5 GHz".to_string(),
            architecture: Architecture::PhotonicClementsLn,
            latency_s: 2.0e-10,
            energy_per_op_j: 9.0e-14,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: "electro-optic Pockels".to_string(),
        },
        ParetoDatum {
            label: "Photonic Si 100 MHz (dominated)".to_string(),
            architecture: Architecture::PhotonicClementsSi,
            latency_s: 1.0e-8,
            energy_per_op_j: 5.0e-13,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: "dominated by LiNbO3".to_string(),
        },
        ParetoDatum {
            label: "RV32I CMOS 25 MHz (dominated)".to_string(),
            architecture: Architecture::Rv32iCmos,
            latency_s: 4.0e-8,
            energy_per_op_j: 1.6e-12,
            provenance: ProvenanceTag::CalibratedSim,
            note: "Baseline A".to_string(),
        },
    ]
}

#[test]
fn pareto_frontier_computation_and_monotonic_sorting_are_exact() {
    let pts = sample_points();
    assert!(dominates_2d(&pts[1], &pts[2]));
    assert!(dominates_2d(&pts[3], &pts[4]));
    assert!(dominates_2d(&pts[3], &pts[5]));
    assert!(!dominates_2d(&pts[0], &pts[1]));
    assert!(!dominates_2d(&pts[1], &pts[0]));

    let frontier = compute_pareto_frontier_2d(&pts).expect("frontier");
    assert_eq!(frontier, vec![3, 1, 0]);
    for w in frontier.windows(2) {
        assert!(pts[w[0]].latency_s <= pts[w[1]].latency_s);
        assert!(pts[w[0]].energy_per_op_j >= pts[w[1]].energy_per_op_j);
    }

    let mut reversed = pts.clone();
    reversed.reverse();
    let rev_frontier = compute_pareto_frontier_2d(&reversed).expect("reversed frontier");
    let rev_labels: Vec<&str> = rev_frontier
        .iter()
        .map(|&i| reversed[i].label.as_str())
        .collect();
    let orig_labels: Vec<&str> = frontier.iter().map(|&i| pts[i].label.as_str()).collect();
    assert_eq!(rev_labels, orig_labels);
}

#[test]
fn five_architectures_have_distinct_shapes_and_colors() {
    for (i, a) in ARCHITECTURE_STYLES.iter().enumerate() {
        assert_eq!(style_for(a.architecture), *a);
        for b in &ARCHITECTURE_STYLES[i + 1..] {
            assert_ne!(a.shape, b.shape, "duplicate marker shape");
            assert_ne!(a.color, b.color, "duplicate palette color");
        }
    }
}

#[test]
fn pareto_svg_renders_strict_xml_frontier_polyline_and_provenance_badges() {
    let spec = ParetoChartSpec::new("Energy vs Latency Pareto", sample_points());
    let svg_a = render_pareto_svg(&spec).expect("render a");
    let svg_b = render_pareto_svg(&spec).expect("render b");
    assert_eq!(svg_a, svg_b, "Pareto SVG must be byte-deterministic");

    let root = parse(&svg_a).expect("strict well-formed Pareto SVG");
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("data-view"), Some("pareto-loglog"));
    assert_eq!(root.attr("data-points"), Some("6"));
    assert_eq!(root.attr("data-frontier-count"), Some("3"));
    assert_eq!(root.attr("data-provenance"), Some("uncalibrated"));

    let polylines = root.find("polyline");
    let fp = polylines
        .iter()
        .find(|p| p.attr("data-series") == Some("pareto_frontier"))
        .expect("pareto_frontier polyline");
    assert_eq!(fp.attr("data-frontier-count"), Some("3"));
    let coords: Vec<&str> = fp.attr("points").unwrap().split_whitespace().collect();
    assert_eq!(coords.len(), 3);

    let mut all = Vec::new();
    root.walk(None, &mut all);
    let optimal_markers = all
        .iter()
        .filter(|(e, _)| e.attr("data-pareto-optimal") == Some("true"))
        .count();
    let dominated_markers = all
        .iter()
        .filter(|(e, _)| e.attr("data-pareto-optimal") == Some("false"))
        .count();
    assert_eq!(optimal_markers, 3);
    assert_eq!(dominated_markers, 3);

    let text = root.all_text();
    assert!(text.contains("[S] CALIBRATED"));
    assert!(text.contains("[I] UNCALIBRATED"));
    assert!(text.contains("Adiabatic 2LAL"));
    assert!(text.contains("Adiabatic S2LAL"));
    assert!(text.contains("Photonic Clements Si"));
    assert!(text.contains("Photonic Clements LiNbO3"));
    assert!(text.contains("RV32I CMOS"));
}

#[test]
fn pareto_svg_handles_calibrated_only_room_temp_preset_and_xml_escaping() {
    let preset = ParetoChartSpec::default_room_temp_comparison().expect("room temp preset");
    let svg = render_pareto_svg(&preset).expect("render room temp");
    let root = parse(&svg).expect("strict XML on room temp preset");
    assert_eq!(root.attr("data-view"), Some("pareto-loglog"));
    assert_eq!(root.attr("data-provenance"), Some("uncalibrated"));

    let cal_pts = vec![
        ParetoDatum {
            label: "2LAL <10MHz> & \"cal\" 'ok'".to_string(),
            architecture: Architecture::Adiabatic2Lal,
            latency_s: 1.0e-7,
            energy_per_op_j: 8.0e-15,
            provenance: ProvenanceTag::CalibratedSim,
            note: "gate <closed> & verified".to_string(),
        },
        ParetoDatum {
            label: "RV32I <ref>".to_string(),
            architecture: Architecture::Rv32iCmos,
            latency_s: 4.0e-8,
            energy_per_op_j: 1.6e-12,
            provenance: ProvenanceTag::CalibratedSim,
            note: "Baseline A".to_string(),
        },
    ];
    let mut cal_spec = ParetoChartSpec::new("Calibrated <Pareto> & \"Chart\" '1'", cal_pts);
    cal_spec.provenance_note = "All points <SPICE> & gate-closed".to_string();
    let cal_svg = render_pareto_svg(&cal_spec).expect("calibrated svg");
    let cal_root = parse(&cal_svg).expect("escaped calibrated svg");
    assert_eq!(cal_root.attr("data-provenance"), Some("calibrated"));
    assert!(
        cal_root
            .all_text()
            .contains("Calibrated <Pareto> & \"Chart\" '1'")
    );
}

#[test]
fn pareto_svg_fails_closed_on_empty_nan_inf_nonpositive_and_oversized_inputs() {
    let empty = ParetoChartSpec::new("Empty", Vec::new());
    assert!(matches!(
        render_pareto_svg(&empty),
        Err(VizError::EmptySeries("points"))
    ));

    let blank_title = ParetoChartSpec::new("   ", sample_points());
    assert!(matches!(
        render_pareto_svg(&blank_title),
        Err(VizError::EmptyLabel("title"))
    ));

    let bad_vals = [0.0, -1e-12, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for bad in bad_vals {
        let mut pts_l = sample_points();
        pts_l[0].latency_s = bad;
        assert!(matches!(
            render_pareto_svg(&ParetoChartSpec::new("Bad Latency", pts_l)),
            Err(VizError::InvalidLogValue {
                axis: "latency_s",
                ..
            })
        ));

        let mut pts_e = sample_points();
        pts_e[0].energy_per_op_j = bad;
        assert!(matches!(
            render_pareto_svg(&ParetoChartSpec::new("Bad Energy", pts_e)),
            Err(VizError::InvalidLogValue {
                axis: "energy_per_op_j",
                ..
            })
        ));
    }

    let mut blank_pt = sample_points();
    blank_pt[0].label = "  ".to_string();
    assert!(matches!(
        render_pareto_svg(&ParetoChartSpec::new("Blank Label", blank_pt)),
        Err(VizError::EmptyLabel("point.label"))
    ));

    let huge = vec![sample_points()[0].clone(); MAX_PARETO_POINTS + 1];
    assert!(matches!(
        render_pareto_svg(&ParetoChartSpec::new("Huge", huge)),
        Err(VizError::TooManyPoints { .. })
    ));

    let ctrl_title = ParetoChartSpec::new("Bad\x07Title", sample_points());
    assert!(matches!(
        render_pareto_svg(&ctrl_title),
        Err(VizError::InvalidParameter { field: "title", .. })
    ));

    let mut ctrl_note = sample_points();
    ctrl_note[0].note = "bad\x00note".to_string();
    assert!(matches!(
        render_pareto_svg(&ParetoChartSpec::new("Ctrl Note", ctrl_note)),
        Err(VizError::InvalidParameter {
            field: "point.note",
            ..
        })
    ));
}

#[test]
fn pareto_svg_handles_extreme_log_ranges_without_tick_pileup() {
    let huge_pts = vec![
        ParetoDatum {
            label: "Huge A".to_string(),
            architecture: Architecture::Adiabatic2Lal,
            latency_s: 1.0e307,
            energy_per_op_j: 1.5e308,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: String::new(),
        },
        ParetoDatum {
            label: "Huge B".to_string(),
            architecture: Architecture::PhotonicClementsSi,
            latency_s: 1.5e308,
            energy_per_op_j: 1.0e307,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: String::new(),
        },
    ];
    let huge_svg = render_pareto_svg(&ParetoChartSpec::new("Extreme Large", huge_pts))
        .expect("render extreme large");
    let huge_root = parse(&huge_svg).expect("strict XML on extreme large");
    let lines = huge_root.find("line");
    let x_307: f64 = lines
        .iter()
        .find(|l| l.attr("data-decade-x") == Some("307"))
        .and_then(|l| l.attr("x1"))
        .unwrap()
        .parse()
        .unwrap();
    let x_309: f64 = lines
        .iter()
        .find(|l| l.attr("data-decade-x") == Some("309"))
        .and_then(|l| l.attr("x1"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        x_309 > x_307 + 200.0,
        "1e309 tick piled at r0: x_307={x_307}, x_309={x_309}"
    );
    let minor_xs: Vec<f64> = lines
        .iter()
        .filter(|l| l.attr("class") == Some("grid-minor") && l.attr("x1") == l.attr("x2"))
        .map(|l| l.attr("x1").unwrap().parse::<f64>().unwrap())
        .collect();
    assert!(!minor_xs.is_empty());
    assert!(minor_xs.iter().all(|&x| x > x_307 + 1.0));

    let sub_pts = vec![
        ParetoDatum {
            label: "Sub A".to_string(),
            architecture: Architecture::Adiabatic2Lal,
            latency_s: f64::from_bits(1),
            energy_per_op_j: 1.0e-322,
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: String::new(),
        },
        ParetoDatum {
            label: "Sub B".to_string(),
            architecture: Architecture::AdiabaticS2lal,
            latency_s: 1.0e-322,
            energy_per_op_j: f64::from_bits(1),
            provenance: ProvenanceTag::UncalibratedAnalytical,
            note: String::new(),
        },
    ];
    let sub_svg = render_pareto_svg(&ParetoChartSpec::new("Extreme Subnormal", sub_pts))
        .expect("render subnormal");
    let sub_root = parse(&sub_svg).expect("strict XML on subnormal");
    let sub_lines = sub_root.find("line");
    let x_m324: f64 = sub_lines
        .iter()
        .find(|l| l.attr("data-decade-x") == Some("-324"))
        .and_then(|l| l.attr("x1"))
        .unwrap()
        .parse()
        .unwrap();
    let x_m322: f64 = sub_lines
        .iter()
        .find(|l| l.attr("data-decade-x") == Some("-322"))
        .and_then(|l| l.attr("x1"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(x_m322 > x_m324 + 200.0);
    let sub_minor_xs: Vec<f64> = sub_lines
        .iter()
        .filter(|l| l.attr("class") == Some("grid-minor") && l.attr("x1") == l.attr("x2"))
        .map(|l| l.attr("x1").unwrap().parse::<f64>().unwrap())
        .collect();
    assert!(!sub_minor_xs.is_empty());
    assert!(sub_minor_xs.iter().all(|&x| x > x_m324 + 1.0));
}

#[test]
fn pareto_svg_handles_equal_point_ties_and_single_point_degenerate_range() {
    let tie_pts = vec![
        ParetoDatum {
            label: "Tie B".to_string(),
            architecture: Architecture::AdiabaticS2lal,
            latency_s: 1.0e-7,
            energy_per_op_j: 5.0e-15,
            provenance: ProvenanceTag::CalibratedSim,
            note: String::new(),
        },
        ParetoDatum {
            label: "Tie A".to_string(),
            architecture: Architecture::Adiabatic2Lal,
            latency_s: 1.0e-7,
            energy_per_op_j: 5.0e-15,
            provenance: ProvenanceTag::CalibratedSim,
            note: String::new(),
        },
        ParetoDatum {
            label: "Same Latency Worse Energy".to_string(),
            architecture: Architecture::Rv32iCmos,
            latency_s: 1.0e-7,
            energy_per_op_j: 8.0e-15,
            provenance: ProvenanceTag::CalibratedSim,
            note: String::new(),
        },
        ParetoDatum {
            label: "Worse Latency Same Energy".to_string(),
            architecture: Architecture::PhotonicClementsSi,
            latency_s: 2.0e-7,
            energy_per_op_j: 5.0e-15,
            provenance: ProvenanceTag::CalibratedSim,
            note: String::new(),
        },
    ];
    let frontier = compute_pareto_frontier_2d(&tie_pts).expect("tie frontier");
    assert_eq!(frontier, vec![1, 0]);

    let single = vec![tie_pts[1].clone()];
    let single_svg = render_pareto_svg(&ParetoChartSpec::new("Single Point", single))
        .expect("render single point");
    let single_root = parse(&single_svg).expect("strict XML on single point");
    assert_eq!(single_root.attr("data-points"), Some("1"));
    assert_eq!(single_root.attr("data-frontier-count"), Some("1"));
}
