//! Transient deck pin order, source phases, charge probes and limits.

use recant_netlist::adiabatic::AdiabaticFamily;
use recant_netlist::adiabatic_lower::{lower_kernel, lower_netlist, lower_rev_circuit};
use recant_netlist::kernels::{ADDER, MUX4, XOR4};
use recant_netlist::netlist::of_kernel;
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::spice_harness::{SpiceHarnessConfig, emit_adiabatic_spice_harness};

const CONFIG: SpiceHarnessConfig = SpiceHarnessConfig {
    vdd_v: 1.0,
    freq_hz: 1e6,
    cycles: 2,
    t_step_s: 1e-9,
};

#[test]
fn clocks_drive_the_same_stages_as_their_integrated_supplies() {
    for (family, angles) in [
        (AdiabaticFamily::Lal2, vec![0, -90, -180, -270]),
        (
            AdiabaticFamily::S2lal,
            vec![0, -45, -90, -135, -180, -225, -270, -315],
        ),
    ] {
        let (_, net) = lower_kernel(&ADDER, family).unwrap();
        let deck = emit_adiabatic_spice_harness(&net, CONFIG).unwrap();
        assert_eq!(deck, emit_adiabatic_spice_harness(&net, CONFIG).unwrap());
        assert!(deck.starts_with("* Recant"));
        assert!(deck.ends_with(".END\n"));
        assert!(deck.contains(".TRAN 1e-9 2e-6 0 1e-9\n"));
        let count = angles.len();
        assert_eq!(deck.matches("\nVph").count(), count);
        assert_eq!(deck.matches("\n.MEASURE TRAN ").count(), count * 2);
        let names: Vec<_> = (1..=count).map(|i| format!("ph{i}")).collect();
        let phase_angle = |name: &str| -> i32 {
            let line = deck
                .lines()
                .find(|l| l.starts_with(&format!("V{name} {name} 0 SIN(")))
                .unwrap();
            line.trim_end_matches(')')
                .rsplit(' ')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let ph1 = phase_angle("ph1");
        let ph2 = phase_angle("ph2");
        let lag = -(360 / count as i32);
        assert_eq!(ph1, 0);
        assert!(ph2 < ph1 && ph2 - ph1 == lag);
        assert!((ph2 as f64).to_radians().sin() < (ph1 as f64).to_radians().sin());
        for pair in names.windows(2) {
            assert_eq!(phase_angle(&pair[1]) - phase_angle(&pair[0]), lag);
        }
        for (p, angle) in names.iter().zip(angles) {
            assert!(deck.contains(&format!("V{p} {p} 0 SIN(5e-1 5e-1 1e6 0 0 {angle})\n")));
            assert!(deck.contains(&format!(
                ".MEASURE TRAN charge_{p} INTEG PAR('-I(V{p})') FROM=0 TO=2e-6\n"
            )));
            assert!(deck.contains(&format!(
                ".MEASURE TRAN energy_{p} INTEG PAR('-V({p})*I(V{p})') FROM=0 TO=2e-6\n"
            )));
        }
        let pins = deck
            .lines()
            .find_map(|l| l.strip_prefix(".subckt adder4 "))
            .unwrap();
        assert!(pins.starts_with(&format!("{} vdd vss in_0_t in_0_f ", names.join(" "))));
        assert!(deck.contains(&format!("Xdut {} adder4\n", pins.replace(" vss ", " 0 "))));
        let mut instances = deck.lines().filter(|l| l.starts_with("X_s"));
        for stage in &net.stages {
            for (idx, cell) in stage.cells.iter().enumerate() {
                let line = instances.next().unwrap();
                let model = cell.kind.spice_cell_name(family);
                assert!(line.starts_with(&format!("X_s{}_c{idx} ", stage.index)));
                assert!(
                    line.ends_with(&format!(" {} vdd vss {model}", names[stage.index % count]))
                );
                let ports = deck
                    .lines()
                    .find_map(|l| l.strip_prefix(&format!(".subckt {model} ")))
                    .unwrap();
                assert_eq!(
                    line.split_whitespace().count(),
                    ports.split_whitespace().count() + 2
                );
                assert_eq!(deck.matches(&format!(".ends {model}\n")).count(), 1);
            }
        }
        assert!(instances.next().is_none());
    }
}

#[test]
fn input_pairs_are_complementary_and_ancillas_stay_zero() {
    let (_, mut net) = lower_kernel(&XOR4, AdiabaticFamily::S2lal).unwrap();
    net.name = "design\n.END\n.bad".into();
    let deck = emit_adiabatic_spice_harness(&net, CONFIG).unwrap();
    assert_eq!(deck.matches("\n.END\n").count(), 1);
    assert!(deck.contains(".subckt design__END__bad ph1 "));
    assert_eq!(deck.matches("\nVin_").count(), net.inputs.len() * 2);
    for i in 0..8 {
        assert!(deck.contains(&format!("Vin_{i}_t in_{i}_t 0 PULSE(0e0 1e0 ")));
        assert!(deck.contains(&format!("Vin_{i}_f in_{i}_f 0 PULSE(1e0 0e0 ")));
    }
    for i in 8..12 {
        assert!(deck.contains(&format!("Vin_{i}_t in_{i}_t 0 DC 0e0\n")));
        assert!(deck.contains(&format!("Vin_{i}_f in_{i}_f 0 DC 1e0\n")));
    }
    assert_eq!(
        deck.matches("\nV_anc_").count(),
        2 * net.scratch_inputs.len()
    );
    net.metrics.cell_count += 1;
    assert!(emit_adiabatic_spice_harness(&net, CONFIG).is_err());
}

#[test]
fn switch_models_handle_mux_fredkin_swaps_and_cell_name_collisions() {
    let family = AdiabaticFamily::Lal2;
    let (_, graph) = of_kernel(&MUX4).unwrap();
    let net = lower_netlist(&graph, family, "LAL2_MUX2").unwrap();
    let deck = emit_adiabatic_spice_harness(&net, CONFIG).unwrap();
    assert!(deck.contains(".subckt dut_LAL2_MUX2 ph1 "));
    assert!(deck.contains(".subckt lal2_mux2 a ab b bb c cb q0 qb0 clk vdd vss"));
    let circuit = RevCircuit::from_gates(
        vec!["x".into()],
        3,
        vec![],
        0,
        vec![
            RevGate::Not { target: 0 },
            RevGate::Fredkin {
                control: 0,
                a: 1,
                b: 2,
            },
        ],
    )
    .unwrap();
    let net = lower_rev_circuit(&circuit, family, "g").unwrap();
    let deck = emit_adiabatic_spice_harness(&net, CONFIG).unwrap();
    assert!(deck.contains(".subckt lal2_fredkin a ab b bb c cb q0 qb0 q1 qb1 q2 qb2 clk vdd vss"));
    assert!(deck.contains("Vt q0 ab 0\nVf qb0 a 0"));
    assert!(deck.contains("Bsel2 sel2 vss V=((V(a,ab)>0) ? (V(b,bb)>0) : (V(c,cb)>0)) ? 1 : -1"));
}

#[test]
fn invalid_or_unrepresentable_controls_never_emit_a_deck() {
    let (_, net) = lower_kernel(&XOR4, AdiabaticFamily::Lal2).unwrap();
    let reject = |cfg: SpiceHarnessConfig| {
        assert!(cfg.validate().is_err());
        assert!(emit_adiabatic_spice_harness(&net, cfg).is_err());
    };
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        reject(SpiceHarnessConfig {
            vdd_v: bad,
            ..CONFIG
        });
        reject(SpiceHarnessConfig {
            freq_hz: bad,
            ..CONFIG
        });
        reject(SpiceHarnessConfig {
            t_step_s: bad,
            ..CONFIG
        });
    }
    reject(SpiceHarnessConfig {
        cycles: 0,
        ..CONFIG
    });
    reject(SpiceHarnessConfig {
        freq_hz: f64::from_bits(1),
        ..CONFIG
    });
    reject(SpiceHarnessConfig {
        vdd_v: f64::from_bits(1),
        ..CONFIG
    });
    reject(SpiceHarnessConfig {
        freq_hz: 1e-305,
        cycles: u32::MAX,
        ..CONFIG
    });
    let period = CONFIG.freq_hz.recip();
    let boundary = SpiceHarnessConfig {
        cycles: 1,
        t_step_s: period / 8.0,
        ..CONFIG
    };
    assert!(boundary.validate().is_ok());
    assert!(emit_adiabatic_spice_harness(&net, boundary).is_ok());
    for coarse in [
        SpiceHarnessConfig {
            t_step_s: period / 8.0 * 1.01,
            ..CONFIG
        },
        SpiceHarnessConfig {
            t_step_s: period / 4.0,
            ..CONFIG
        },
        SpiceHarnessConfig {
            t_step_s: period,
            ..CONFIG
        },
        SpiceHarnessConfig {
            cycles: 1,
            t_step_s: 2.0 * period,
            ..CONFIG
        },
        SpiceHarnessConfig {
            cycles: 2,
            t_step_s: 1e-5,
            ..CONFIG
        },
    ] {
        reject(coarse);
    }
}
