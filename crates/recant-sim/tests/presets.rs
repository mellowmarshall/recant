//! The node presets against their sources: the Liberty values against the
//! real ASAP7 Liberty extract kept in the recant-spice tests.

use recant_sim::presets::ASAP7;

const LIB: &str = include_str!("../../recant-spice/tests/data/invx1_lvt_tt.lib");

fn close(a: f64, b: f64) {
    assert!(((a - b) / b).abs() < 1e-12, "{a} vs {b}");
}

fn attr<'a>(s: &'a str, key: &str) -> &'a str {
    let i = s.find(key).expect("attribute") + key.len();
    s[i..s[i..].find(';').expect("semicolon") + i]
        .trim()
        .trim_matches('"')
}

#[test]
fn asap7_preset_matches_liberty() {
    let vdd: f64 = attr(LIB, "nom_voltage :").parse().expect("number");
    assert_eq!(ASAP7.vdd_nominal_v, vdd);
    let cell = &LIB[LIB.find("cell (INVx1_ASAP7_75t_L)").expect("cell")..];
    let pin = &cell[cell.find("pin (A)").expect("pin A")..];
    let cap_ff: f64 = attr(pin, "capacitance :").parse().expect("number");
    close(ASAP7.inverter_input_f.expect("public"), cap_ff * 1e-15);
    // the (!A * Y) leakage group on VDD, in pW
    let g = &cell[cell.find("when : \"(!A * Y)\"").expect("leakage group") - 40..];
    let pw: f64 = attr(g, "value :").parse().expect("number");
    close(ASAP7.inverter_off_a.expect("public"), pw * 1e-12 / vdd);
    assert!(
        ASAP7.vdd_sweep_v.0 < ASAP7.vdd_sweep_v.1 && ASAP7.vdd_sweep_v.1 <= ASAP7.vdd_nominal_v
    );
}
