//! Parsers on extracts of the real ASAP7 files (see the provenance comment at
//! the top of each file in `tests/data`). Expected values are read from those
//! files by eye.

use recant_spice::{compare, liberty, pex};

const LIB: &str = include_str!("../data/invx1_lvt_tt.lib");
const PEX: &str = include_str!("../data/invx1_lvt_pex.sp");

#[test]
fn liberty_tables_and_leakage() {
    let cell = liberty::cell(LIB, "INVx1_ASAP7_75t_L").expect("cell");
    assert_eq!(
        cell.cell_rise.index_1,
        [5.0, 10.0, 20.0, 40.0, 80.0, 160.0, 320.0]
    );
    assert_eq!(
        cell.cell_rise.index_2,
        [0.72, 1.44, 2.88, 5.76, 11.52, 23.04, 46.08]
    );
    assert_eq!(cell.cell_rise.values.len(), 7);
    assert!(cell.cell_rise.values.iter().all(|r| r.len() == 7));
    assert_eq!(cell.cell_rise.values[2][2], 17.6479);
    assert_eq!(cell.cell_fall.values[2][2], 15.1757);
    assert_eq!(cell.rise_transition.values[0][0], 7.71621);
    assert_eq!(cell.fall_transition.values[6][6], 318.045);
    let when = |w: &str| {
        cell.leakage
            .iter()
            .find(|l| l.when.as_deref() == Some(w) && l.value != 0.0)
            .map(|l| l.value)
    };
    assert_eq!(when("(A * !Y)"), Some(485.748));
    assert_eq!(when("(!A * Y)"), Some(520.424));
    let vdd: Vec<f64> = cell
        .leakage
        .iter()
        .filter(|l| l.pg_pin.as_deref() == Some("VDD"))
        .map(|l| l.value)
        .collect();
    assert_eq!(vdd, [485.748, 520.424, 503.086]);
    assert_eq!(cell.driver_rise.as_deref(), Some("PreDriver20.5:rise"));
    assert_eq!(cell.driver_fall.as_deref(), Some("PreDriver20.5:fall"));
}

#[test]
fn liberty_driver_waveform() {
    let w = liberty::driver_waveform(LIB, "PreDriver20.5:fall").expect("waveform");
    assert_eq!(w.index_1, [5.0, 10.0, 20.0, 40.0, 80.0, 160.0, 320.0]);
    assert_eq!(w.index_2.len(), 17);
    assert_eq!(
        (w.index_2[0], w.index_2[14], w.index_2[16]),
        (0.0, 0.9, 1.0)
    );
    // the 20 ps row: 10% at 2.5 ps, 90% at 22.5 ps, so 10-90% is the table slew
    assert_eq!(
        (w.values[2][2], w.values[2][14], w.values[2][16]),
        (2.5, 22.5, 26.625)
    );
    assert!(liberty::driver_waveform(LIB, "PreDriver20.5:rise").is_some());
    assert!(liberty::driver_waveform(LIB, "nonexistent").is_none());
}

#[test]
fn liberty_conditions() {
    let c = compare::conditions(LIB).expect("conditions");
    assert_eq!(
        (c.vdd, c.temp, c.delay, c.slew_lo, c.slew_hi),
        (0.7, 25.0, 0.5, 0.1, 0.9)
    );
}

#[test]
fn pex_cell_for_osdi() {
    let s = pex::extract(PEX, "INVx1_ASAP7_75t_L").expect("cell");
    let devices: Vec<&str> = s.lines().filter(|l| l.starts_with('N')).collect();
    assert_eq!(
        devices,
        [
            "N0 N_M0_d N_M0_g VSS VSS nmos_lvt L=2e-08 nfin=3",
            "N1 N_M1_d N_M1_g VDD VDD pmos_lvt L=2e-08 nfin=3"
        ]
    );
    assert_eq!(s.matches(".subckt ").count(), 3);
    assert_eq!(s.matches(".ends").count(), 3);
    assert!(!s.contains('$') && !s.contains('%') && !s.contains("\n+"));
    assert!(s.contains(
        "x_PM_INVx1_ASAP7_75t_L_A vss A N_M0_g N_M1_g N_A_9 N_A_3 PM_INVx1_ASAP7_75t_L_A"
    ));
    assert!(s.contains("c2 3 vss 0.0887847f"));
}
