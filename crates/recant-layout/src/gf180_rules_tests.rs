use super::*;

#[test]
fn embedded_gf180_rules_enforce_co7_and_3p3v_oxide() {
    let r = Gf180Rules::gf180mcu_5lm_9k();
    assert_eq!(r.dbu, Dbu { num: 5, den: 1 });
    assert_eq!(r.co_poly_space, 30);
    assert_eq!(r.implant_enc, 46);
    assert_eq!(r.cpp, 160);
    assert!(r.cpp >= r.poly_w + r.contact_w + 2 * r.co_poly_space);
    assert!((r.r_sq_m5 - 0.040).abs() < 1e-9);
    assert!(!GF180MCU.contains("layer.dualgate"));
}

#[test]
fn parser_fails_closed_on_zero_dbu_co7_violation_bad_floats_and_oversized_input() {
    assert!(parse_gf180(&GF180MCU.replace("dbu = 5", "dbu = 0")).is_err());
    assert!(parse_gf180(&GF180MCU.replace("cpp = 800", "cpp = 560")).is_err());
    assert!(parse_gf180(&GF180MCU.replace("co_poly_space = 150", "co_poly_space = 100")).is_err());
    assert!(
        parse_gf180(&GF180MCU.replace("contact_poly_enc = 70", "contact_poly_enc = 5")).is_err()
    );
    assert!(
        parse_gf180(&GF180MCU.replace("contact_comp_enc = 70", "contact_comp_enc = 5")).is_err()
    );
    assert!(parse_gf180(&GF180MCU.replace("implant_enc = 230", "implant_enc = 160")).is_err());
    assert!(parse_gf180(&GF180MCU.replace("layer.poly2 = 30/0", "layer.poly2 = 55/0")).is_err());
    assert!(
        parse_gf180(
            &GF180MCU.replace("co_poly_space = 150", "co_poly_space = 5000000000000000000")
        )
        .is_err()
    );
    assert!(parse_gf180(&GF180MCU.replace("r_sq_m5 = 0.040", "r_sq_m5 = NaN")).is_err());
    assert!(parse_gf180(&GF180MCU.replace("r_sq_m5 = 0.040", "r_sq_m5 = -0.04")).is_err());
    assert!(parse_gf180(&GF180MCU.replace("r_sq_m5 = 0.040", "r_sq_m5 = inf")).is_err());
    assert!(parse_gf180(&GF180MCU.replace("dbu = 5", "dbu = 5.00000000000000000001")).is_err());
    let huge = "#".repeat(MAX_RULES_BYTES + 1);
    assert!(parse_gf180(&huge).is_err());
    let r = Gf180Rules::gf180mcu_5lm_9k();
    assert!(r.du(f64::NAN).is_err());
}
