use super::*;

#[test]
fn swept_points() {
    let d = |m: &str| crate::devices::Device {
        model: m.into(),
        l: 2e-8,
        nfin: 1,
    };
    let s = Setup {
        pair: crate::devices::Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        },
        temp: 25.0,
        gate_cap: 1e-16,
        fanout: Fanout::Buffer,
        family: Family::S2lal,
    };
    let (lo, hi) = (0.5, 0.7);
    assert!(swept(
        &s,
        Cell::Inverter,
        Fanout::Buffer,
        lo,
        FUNCTIONAL_RAMP
    ));
    assert!(!swept(&s, Cell::Inverter, Fanout::Buffer, hi, RAMPS[0]));
    assert!(!swept(&s, Cell::Buffer, Fanout::Own, hi, RAMPS[0]));
    assert!(swept(&s, Cell::And, Fanout::Own, hi, RAMPS[0]));
    assert!(!swept(&s, Cell::And, Fanout::Own, lo, RAMPS[0]));
    assert!(!swept(&s, Cell::Or, Fanout::Own, hi, RAMPS[0]));
    assert!(swept(&s, Cell::Or, Fanout::Buffer, lo, RAMPS[0]));
    assert!(swept(&s, Cell::Cswap, Fanout::Buffer, 0.6, FUNCTIONAL_RAMP));
    assert!(!swept(&s, Cell::Cswap, Fanout::Buffer, 0.6, RAMPS[0]));
    assert!(!swept(&s, Cell::Cswap, Fanout::Own, 0.6, FUNCTIONAL_RAMP));
}
