//! Integration tests for `recant_viz::dvfs_svg`: log-log thermal-corner DVFS
//! U-curves, `f_opt` callouts, adiabatic-vs-CMOS breakeven frequency band,
//! provenance banners, XML escaping, determinism, and fail-closed `VizError`.

use recant_viz::dvfs_svg::{
    BreakevenWindow, CmosReferenceCurve, DvfsChartSpec, DvfsCornerCurve, DvfsPoint,
    MAX_DVFS_CURVES, MAX_DVFS_POINTS, ProvenanceTag, VizError, find_breakeven_window,
    find_minimum_energy_point, render_dvfs_svg,
};

use crate::xml::parse;

fn synthetic_u_curve(
    id: &str,
    label: &str,
    temp_k: f64,
    a: f64,
    b: f64,
    prov: ProvenanceTag,
) -> DvfsCornerCurve {
    let freqs: Vec<f64> = (0..=40)
        .map(|i| 10f64.powf(4.0 + (i as f64) * (5.0 / 40.0)))
        .collect();
    let points = freqs
        .into_iter()
        .map(|f| DvfsPoint {
            frequency_hz: f,
            energy_j: a * f + b / f,
        })
        .collect();
    DvfsCornerCurve {
        id: id.to_string(),
        label: label.to_string(),
        temperature_k: temp_k,
        vdd_v: 0.70,
        provenance: prov,
        points,
    }
}

#[test]
fn asap7_thermal_corners_render_strict_svg_fopt_callouts_and_breakeven_band() {
    let spec = DvfsChartSpec::asap7_thermal_corners().expect("asap7 thermal preset");
    assert_eq!(spec.curves.len(), 3);
    let svg_a = render_dvfs_svg(&spec).expect("render a");
    let svg_b = render_dvfs_svg(&spec).expect("render b");
    assert_eq!(svg_a, svg_b, "DVFS SVG must be byte-deterministic");

    let root = parse(&svg_a).expect("strict well-formed DVFS SVG");
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("data-view"), Some("dvfs-ucurve"));
    assert_eq!(root.attr("data-curves"), Some("3"));
    assert_eq!(root.attr("data-has-breakeven"), Some("true"));
    assert_eq!(root.attr("data-provenance"), Some("uncalibrated"));

    let circles = root.find("circle");
    let fopt_dots: Vec<_> = circles
        .iter()
        .filter(|c| c.attr("class") == Some("fopt-dot") && c.attr("data-corner").is_some())
        .collect();
    assert_eq!(fopt_dots.len(), 3);
    for (curve, dot) in spec.curves.iter().zip(&fopt_dots) {
        let opt = find_minimum_energy_point(curve).expect("f_opt");
        assert_eq!(dot.attr("data-corner"), Some(curve.id.as_str()));
        let got_f: f64 = dot.attr("data-f-opt-hz").unwrap().parse().unwrap();
        let got_e: f64 = dot.attr("data-e-opt-j").unwrap().parse().unwrap();
        assert_eq!(got_f.to_bits(), opt.frequency_hz.to_bits());
        assert_eq!(got_e.to_bits(), opt.energy_j.to_bits());
    }

    let rects = root.find("rect");
    let band = rects
        .iter()
        .find(|r| r.attr("class") == Some("breakeven-band") && r.attr("data-f-min-hz").is_some())
        .expect("breakeven shaded band");
    let f_min: f64 = band.attr("data-f-min-hz").unwrap().parse().unwrap();
    let f_max: f64 = band.attr("data-f-max-hz").unwrap().parse().unwrap();
    assert!(f_min > 0.0 && f_max > f_min);

    let text = root.all_text();
    assert!(text.contains("[I] UNCALIBRATED"));
    assert!(text.contains("Cryo 77 K"));
    assert!(text.contains("Room 300 K"));
    assert!(text.contains("Hot 358 K"));
    assert!(text.contains("RV32I CMOS"));
    assert!(text.contains("f_opt="));
}

#[test]
fn breakeven_window_solver_matches_analytical_u_curve_crossings() {
    let a = 1.0e-22;
    let b = 1.0e-10;
    let e_cmos = 1.0e-15;
    let curve = synthetic_u_curve(
        "room_300k",
        "Room 300 K",
        300.0,
        a,
        b,
        ProvenanceTag::CalibratedSim,
    );
    let cmos = CmosReferenceCurve {
        label: "RV32I CMOS".to_string(),
        provenance: ProvenanceTag::CalibratedSim,
        points: vec![DvfsPoint {
            frequency_hz: 1.0e6,
            energy_j: e_cmos,
        }],
    };
    let opt = find_minimum_energy_point(&curve).expect("opt");
    let analytic_f_opt = (b / a).sqrt();
    assert!((opt.frequency_hz / analytic_f_opt - 1.0).abs() < 0.25);

    let (f_min, f_max) = find_breakeven_window(&curve, &cmos)
        .expect("solve")
        .expect("has breakeven window");
    let disc = (e_cmos * e_cmos - 4.0 * a * b).sqrt();
    let analytic_lo = (e_cmos - disc) / (2.0 * a);
    let analytic_hi = (e_cmos + disc) / (2.0 * a);
    assert!((f_min / analytic_lo - 1.0).abs() < 0.08);
    assert!((f_max / analytic_hi - 1.0).abs() < 0.08);
    assert!(f_min < opt.frequency_hz && opt.frequency_hz < f_max);

    let unreachable = CmosReferenceCurve {
        label: "Ultra-low ref".to_string(),
        provenance: ProvenanceTag::CalibratedSim,
        points: vec![DvfsPoint {
            frequency_hz: 1.0e6,
            energy_j: 1.0e-20,
        }],
    };
    assert_eq!(find_breakeven_window(&curve, &unreachable).unwrap(), None);
}

#[test]
fn dvfs_svg_supports_calibrated_banner_explicit_window_and_xml_escaping() {
    let curve = synthetic_u_curve(
        "room_300k",
        "Room <300K> & \"0.7V\" 'cal'",
        300.0,
        1.0e-22,
        1.0e-10,
        ProvenanceTag::CalibratedSim,
    );
    let spec = DvfsChartSpec {
        title: "DVFS <U-Curve> & \"Calibrated\" 'View'".to_string(),
        subtitle: "E(f) <test> & verify".to_string(),
        x_axis_label: "Frequency (Hz)".to_string(),
        y_axis_label: "Energy (J)".to_string(),
        provenance_note: "SPICE <gate closed> & verified".to_string(),
        curves: vec![curve],
        cmos_reference: None,
        breakeven_window: Some(BreakevenWindow {
            f_min_hz: 2.0e5,
            f_max_hz: 5.0e6,
            label: "Target <Window> & Band".to_string(),
        }),
    };
    let svg = render_dvfs_svg(&spec).expect("calibrated svg");
    let root = parse(&svg).expect("strict escaped XML");
    assert_eq!(root.attr("data-provenance"), Some("calibrated"));
    assert_eq!(root.attr("data-has-breakeven"), Some("true"));
    let text = root.all_text();
    assert!(text.contains("[S] CALIBRATED"));
    assert!(!text.contains("UNCALIBRATED"));
    assert!(text.contains("DVFS <U-Curve> & \"Calibrated\" 'View'"));
}

#[test]
fn dvfs_svg_fails_closed_on_empty_non_monotonic_nonpositive_and_invalid_windows() {
    let base = DvfsChartSpec::asap7_thermal_corners().expect("preset");

    let mut empty_curves = base.clone();
    empty_curves.curves.clear();
    assert!(matches!(
        render_dvfs_svg(&empty_curves),
        Err(VizError::EmptySeries("curves"))
    ));

    let mut empty_pts = base.clone();
    empty_pts.curves[0].points.clear();
    assert!(matches!(
        render_dvfs_svg(&empty_pts),
        Err(VizError::EmptySeries("points"))
    ));

    let mut non_mono = base.clone();
    non_mono.curves[0].points[5].frequency_hz = non_mono.curves[0].points[4].frequency_hz;
    assert!(matches!(
        render_dvfs_svg(&non_mono),
        Err(VizError::NonMonotonicFrequency { index: 5, .. })
    ));

    let mut reversed_freq = base.clone();
    reversed_freq.curves[1].points.reverse();
    assert!(matches!(
        render_dvfs_svg(&reversed_freq),
        Err(VizError::NonMonotonicFrequency { .. })
    ));

    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut bad_f = base.clone();
        bad_f.curves[0].points[0].frequency_hz = bad;
        assert!(matches!(
            render_dvfs_svg(&bad_f),
            Err(VizError::InvalidLogValue {
                axis: "frequency_hz",
                ..
            })
        ));

        let mut bad_e = base.clone();
        bad_e.curves[0].points[0].energy_j = bad;
        assert!(matches!(
            render_dvfs_svg(&bad_e),
            Err(VizError::InvalidLogValue {
                axis: "energy_j",
                ..
            })
        ));
    }

    let mut bad_temp = base.clone();
    bad_temp.curves[0].temperature_k = 0.0;
    assert!(matches!(
        render_dvfs_svg(&bad_temp),
        Err(VizError::InvalidParameter {
            field: "temperature_k",
            ..
        })
    ));

    let mut bad_win = base.clone();
    bad_win.breakeven_window = Some(BreakevenWindow {
        f_min_hz: 10.0e6,
        f_max_hz: 5.0e6,
        label: "reversed".to_string(),
    });
    assert!(matches!(
        render_dvfs_svg(&bad_win),
        Err(VizError::InvalidBreakevenWindow { .. })
    ));

    let mut too_many_curves = base.clone();
    too_many_curves.curves = vec![base.curves[0].clone(); MAX_DVFS_CURVES + 1];
    assert!(matches!(
        render_dvfs_svg(&too_many_curves),
        Err(VizError::TooManyPoints { .. })
    ));

    let mut too_many_pts = base.clone();
    too_many_pts.curves[0].points = (1..=MAX_DVFS_POINTS + 1)
        .map(|i| DvfsPoint {
            frequency_hz: i as f64 * 100.0,
            energy_j: 1.0e-15,
        })
        .collect();
    assert!(matches!(
        render_dvfs_svg(&too_many_pts),
        Err(VizError::TooManyPoints { .. })
    ));

    let mut blank_win = base.clone();
    blank_win.breakeven_window = Some(BreakevenWindow {
        f_min_hz: 1.0e5,
        f_max_hz: 1.0e6,
        label: "   ".to_string(),
    });
    assert!(matches!(
        render_dvfs_svg(&blank_win),
        Err(VizError::EmptyLabel("breakeven_window.label"))
    ));

    let mut ctrl_win = base.clone();
    ctrl_win.breakeven_window = Some(BreakevenWindow {
        f_min_hz: 1.0e5,
        f_max_hz: 1.0e6,
        label: "bad\x0bwin".to_string(),
    });
    assert!(matches!(
        render_dvfs_svg(&ctrl_win),
        Err(VizError::InvalidParameter {
            field: "breakeven_window.label",
            ..
        })
    ));

    let mut ctrl_curve = base.clone();
    ctrl_curve.curves[0].label = "bad\x08corner".to_string();
    assert!(matches!(
        render_dvfs_svg(&ctrl_curve),
        Err(VizError::InvalidParameter {
            field: "curve.label",
            ..
        })
    ));
}

#[test]
fn dvfs_svg_wraps_legend_past_three_curves_without_truncation() {
    let mut spec = DvfsChartSpec::asap7_thermal_corners().expect("preset");
    spec.curves.push(synthetic_u_curve(
        "cold_233k",
        "Cold 233 K (0.70 V)",
        233.0,
        0.8e-22,
        0.2e-10,
        ProvenanceTag::UncalibratedAnalytical,
    ));
    spec.curves.push(synthetic_u_curve(
        "hot_398k",
        "Extreme 398 K (0.70 V)",
        398.0,
        1.5e-22,
        2.5e-10,
        ProvenanceTag::UncalibratedAnalytical,
    ));
    let svg = render_dvfs_svg(&spec).expect("render 5 corners");
    let root = parse(&svg).expect("strict XML on 5 corners");
    assert_eq!(root.attr("data-curves"), Some("5"));
    let height: f64 = root.attr("height").unwrap().parse().unwrap();
    assert!(
        height > 620.0,
        "expected wrapped legend height > 620, got {height}"
    );
    let text = root.all_text();
    assert!(text.contains("Cold 233 K (0.70 V)"));
    assert!(text.contains("Extreme 398 K (0.70 V)"));
}
