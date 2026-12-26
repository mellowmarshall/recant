use super::*;
use crate::devices::Device;

#[test]
fn bench_body() {
    let d = |m: &str| Device {
        model: m.into(),
        l: 2e-8,
        nfin: 1,
    };
    let s = Setup {
        pair: Pair {
            nmos: d("nmos_lvt"),
            pmos: d("pmos_lvt"),
        },
        temp: 25.0,
        gate_cap: 1e-16,
        fanout: Fanout::Buffer,
        family: Family::S2lal,
    };
    let t = Timing::new(0.7, 1e-10);
    let d = deck(&s, Cell::And, &t, false, false);
    let (b, n) = (&d.text, &d.netlist);
    assert_eq!(n.transistors(), 30);
    for line in [
        "Vph7 ph7 0 PWL(",
        "Va1h a1h 0 PWL(",
        "Vb0c b0c 0 PWL(",
        "Cq1h q1h 0 3",
    ] {
        assert!(b.contains(line), "{line}");
    }
    assert!(b.contains(".nodeset v(q0h)=0 v(q0c)=0.7 v(q1h)=0 v(q1c)=0.7\n"));
    let v = vectors(Cell::And, n);
    assert!(v.contains(&"i(vph3)".to_string()) && v.contains(&"v(q1h_x)".to_string()));
    let m = deck(&s, Cell::Buffer, &t, true, false).netlist;
    let vm = vectors(Cell::Buffer, &m);
    let own = deck(&s.with_fanout(Fanout::Own), Cell::And, &t, false, true);
    assert!(own.text.contains("Cq1h q1h 0 4") && own.pattern.len() == 8);
    assert!(vm.contains(&"i(vm11b)".to_string()));
    assert!((tmax(&t) - 2.5e-12).abs() < 1e-24);
    let sine = t.with_shape(Shape::FlatTopSine);
    assert!((tmax(&sine) - SINE_TMAX).abs() < 1e-24);
    let harm = t.with_shape(Shape::Harmonic(crate::harmonic::Bank::ideal(9)));
    for w in [&t, &sine, &harm] {
        assert_eq!(tmax_suffix(stored_tmax(w), tmax(w)), "");
        assert_ne!(tmax_suffix(stored_tmax(w), 0.5 * tmax(w)), "");
    }
    assert_ne!(tmax_suffix(0.0, 0.0), "");
    assert_ne!(tmax_suffix(f64::INFINITY, 1e-12), "");
    assert_ne!(tmax_suffix(stored_tmax(&t), f64::NAN), "");
    assert_eq!(flat_suffix(&t), "");
    assert_eq!(
        flat_suffix(&Timing {
            flat: 0.5 * t.ramp,
            ..t
        }),
        " flat 5e-11"
    );
}
