//! The ASAP7 preset generator on the real Liberty extract: the committed
//! file is fresh, and an edit of a value or a unit in the Liberty text shows
//! up in the generated constants.

use recant_spice::presets::asap7_source;

const LIB: &str = include_str!("data/invx1_lvt_tt.lib");
const SOURCE: &str = "crates/recant-spice/tests/data/invx1_lvt_tt.lib";
const GENERATED: &str = include_str!("../../recant-sim/src/presets_asap7.rs");

/// The Liberty text with one edit, which must apply.
fn edit(from: &str, to: &str) -> String {
    assert!(LIB.contains(from), "the file has {from:?}");
    LIB.replacen(from, to, 1)
}

/// The generated file for the Liberty text with one edit.
fn generate(from: &str, to: &str) -> String {
    asap7_source(&edit(from, to), SOURCE).expect("generates")
}

#[test]
fn committed_file_is_fresh() {
    assert_eq!(asap7_source(LIB, SOURCE).expect("generates"), GENERATED);
}

#[test]
fn values_and_units_follow_the_liberty_file() {
    let g = asap7_source(LIB, SOURCE).expect("generates");
    assert!(g.contains("NOM_VOLTAGE_V: f64 = 0.7 * 1.0;"), "{g}");
    assert!(g.contains("INVX1_INPUT_F: f64 = 0.643178 * 1e-15;"), "{g}");
    assert!(g.contains("INVX1_LEAKAGE_W: f64 = 520.424 * 1e-12;"), "{g}");
    let cases = [
        ("nom_voltage : 0.7;", "nom_voltage : 0.75;", "= 0.75 * 1.0;"),
        (
            "voltage_unit : \"1V\";",
            "voltage_unit : \"1mV\";",
            "= 0.7 * 1e-3;",
        ),
        // a value no other attribute of the file has, so the right one is read
        (
            "capacitance : 0.643178;",
            "capacitance : 0.777001;",
            "= 0.777001 * 1e-15;",
        ),
        (
            "capacitive_load_unit (1,ff);",
            "capacitive_load_unit (1,pf);",
            "= 0.643178 * 1e-12;",
        ),
        (
            "leakage_power_unit : \"1pW\";",
            "leakage_power_unit : \"1nW\";",
            "= 520.424 * 1e-9;",
        ),
        ("value : 520.424;", "value : 611.5;", "= 611.5 * 1e-12;"),
    ];
    for (from, to, want) in cases {
        let g = generate(from, to);
        assert!(g.contains(want), "{from} -> {to}: {g}");
    }
}

#[test]
fn missing_or_malformed_sources_are_refused() {
    let cases = [
        ("cell (INVx1_ASAP7_75t_L)", "cell (INVx2_ASAP7_75t_L)"),
        (
            "leakage_power_unit : \"1pW\";",
            "leakage_power_unit : \"1pJ\";",
        ),
        (
            "capacitive_load_unit (1,ff);",
            "capacitive_load_unit (1,xf);",
        ),
        ("voltage_unit : \"1V\";", "voltage_unit : \"1A\";"),
        ("nom_voltage : 0.7;", "nom_voltage : high;"),
        ("when : \"(!A * Y)\";", "when : \"(A * !Y)\";"),
        // without its plain capacitance, pin A must not fall back on
        // rise_capacitance or fall_capacitance
        ("capacitance : 0.643178;", ""),
    ];
    for (from, to) in cases {
        assert!(
            asap7_source(&edit(from, to), SOURCE).is_err(),
            "{from} -> {to:?} must be refused"
        );
    }
}

/// The τ_stage file of `recant-sim` is fresh against the committed T-gate
/// sweep summary (real ngspice output, #94), and a changed R_on in the
/// summary shows up in it.
#[test]
fn tau_file_is_fresh_and_follows_the_summary() {
    use recant_spice::{pex_tg::REFERENCE_CELLS, tgate_tau};
    const SUMMARY: &str = include_str!("data/tgate_tau.tsv");
    const TAU_SOURCE: &str = "crates/recant-spice/tests/data/tgate_tau.tsv";
    const TAU_GENERATED: &str = include_str!("../../recant-sim/src/presets_tgate.rs");
    let tg = REFERENCE_CELLS[0].0;
    let g = tgate_tau::preset_source(SUMMARY, TAU_SOURCE, tg).expect("generates");
    assert_eq!(g, TAU_GENERATED);
    let rows = tgate_tau::parse(SUMMARY).expect("parse");
    let r = tgate_tau::find(&rows, "LVT", "TT", tgate_tau::FIT, tg).expect("row");
    let max = &r.fields[13];
    assert!(g.contains(&format!(
        "TG_R_ON_MAX_OHM: f64 = {};",
        r.lit("r_on_max_ohm").unwrap()
    )));
    let line = r.fields.join("\t");
    let edited = SUMMARY.replace(&line, &line.replace(max.as_str(), "1.234500e4"));
    assert_ne!(edited, SUMMARY);
    let e = tgate_tau::preset_source(&edited, TAU_SOURCE, tg).expect("generates");
    assert!(e.contains("TG_R_ON_MAX_OHM: f64 = 12345.0;"), "{e}");
}
