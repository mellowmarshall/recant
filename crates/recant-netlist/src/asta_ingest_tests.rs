use super::*;

fn valid_sine_payload() -> Engine1CharPayload {
    Engine1CharPayload {
        schema_version: ENGINE1_CHAR_SCHEMA.into(),
        pdk: "gf180".into(),
        node: TechNode::Gf180Mcu5Lm9k,
        corner: ProcessCorner::Tt,
        waveform: ClockWaveform::Sine,
        scope: Engine1Scope::FullCell,
        temp_c: 27.0,
        vdd_v: 1.9,
        f_clk_hz: 1.0e6,
        t_ramp_s: 500.0e-9,
        cells: vec![Engine1CharEntry {
            name: "q2_fredkin".into(),
            r_on_ohm: 32_478.6,
            c_eff_f: 6.9553e-14,
            c_eff_data0_f: 6.9553e-14,
            c_eff_data1_f: 6.9553e-14,
            e_adiab_j: 2.0893e-16,
            e_leak_j: 4.5986e-17,
            e_nonadiab_j: 1.2530e-14,
            phase_err_deg: 0.02,
            spice_ref_err_pct: 0.2,
            ledger_residual_pct: 0.1,
        }],
    }
}

#[test]
fn rust_struct_builder_enforces_phase_err_sine_ramp_and_exact_scope() {
    assert!(lib_from_engine1_payloads(&[valid_sine_payload()]).is_ok());

    for bad_phase in [180.0, -9999.0, f64::NAN] {
        let mut p = valid_sine_payload();
        p.cells[0].phase_err_deg = bad_phase;
        assert!(lib_from_engine1_payloads(&[p]).is_err());
    }

    let mut bad_ramp = valid_sine_payload();
    bad_ramp.t_ramp_s = 250.0e-9;
    assert!(lib_from_engine1_payloads(&[bad_ramp]).is_err());

    let base_json = r#"{"schema_version":"recant.asta_char.v1","pdk":"gf180","corner":"TT","temp_c":27,"vdd_v":1.9,"f_clk_hz":1e6,"t_ramp_s":5e-7,"waveform":"sine","cells":[{"name":"q2_fredkin","r_on_ohm":32478.6,"c_eff_f":6.95e-14,"e_adiab_j":2.1e-16,"e_leak_j":4.6e-17,"e_nonadiab_j":1.25e-14,"phase_err_deg":0.02,"spice_ref_err_pct":0.2,"ledger_residual_pct":0.1}]}"#;
    assert!(parse_engine1_char_json(base_json).is_err());
    let ambig = base_json.replace(
        "\"waveform\":\"sine\",",
        "\"waveform\":\"sine\",\"scope\":\"per phase stage (not full cell)\",",
    );
    assert!(parse_engine1_char_json(&ambig).is_err());
}
