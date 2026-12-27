use recant_energy::spatial_yield::{
    fabric::{
        Domain::{self, *},
        Fabric::{self, *},
        Model, Prices,
    },
    pvt::{Corner, Space},
    workloads::Workload,
    *,
};

mod analysis;
mod reports;

fn plan(samples: usize) -> YieldConfig {
    YieldConfig {
        samples,
        ..YieldConfig::default()
    }
}

fn fir() -> Workload {
    canonical_workloads().unwrap().remove(1)
}

fn close(x: f64, y: f64) {
    assert!((x - y).abs() <= 1e-12 * x.abs().max(y.abs()), "{x} != {y}");
}

#[test]
fn boundary_conservation_all_media_and_directions() {
    let p = Corner::default();
    let mut w = fir();
    for src in [Lal2, S2Lal, Rtwo, Optical] {
        for dst in [Lal2, S2Lal, Rtwo, Optical] {
            w.islands[0].domain = src;
            w.islands[1].domain = dst;
            let model = Model::new(&w, Prices::default()).unwrap();
            let n = match (src, dst) {
                (Optical, Optical) => 2,
                (Optical, _) | (_, Optical) => 1,
                _ => 0,
            };
            for f in Fabric::ALL {
                let cost = model.link(0, f, p).unwrap();
                let expected = if f == OpticalWdm { 2 - n } else { n };
                assert_eq!(cost.conversions_per_word, expected);
                close(cost.conversion_pj, 128.0 * 0.04 * f64::from(expected));
                close(cost.conversion_ps, 4.0 * 50.0 * f64::from(expected));
                close(cost.energy_pj() - cost.transport_pj, cost.conversion_pj);
                close(
                    cost.delay_ps() - cost.flight_ps - cost.serialization_ps,
                    cost.conversion_ps,
                );
            }
            if n == 2 {
                let optical = model.link(0, OpticalWdm, p).unwrap();
                let bond = model.link(0, HybridBond, p).unwrap();
                assert_eq!(
                    (optical.conversions_per_word, bond.conversions_per_word),
                    (0, 2)
                );
                assert!(bond.transport_pj < optical.transport_pj);
                assert!(bond.energy_pj() > optical.energy_pj());
                assert_eq!(bond.conversion_ps, 400.0);
            }
        }
    }
}

#[test]
fn clock_voltage_process_and_thermal_laws() {
    let w = fir();
    let model = Model::new(&w, Prices::default()).unwrap();
    let tt = Corner::default();
    let compute = |p| model.evaluate(p).unwrap().uniform[0].compute;
    let base = compute(tt);
    let hot = Corner {
        temp_c: 125.0,
        ..tt
    };
    let fast = Corner {
        process_sigma: 3.0,
        ..tt
    };
    let high = Corner {
        vdd_scale: 1.1,
        ..tt
    };
    assert!(compute(hot).energy_pj() > base.energy_pj());
    close(compute(hot).leakage_pj, 30.0 * base.leakage_pj);
    close(compute(fast).leakage_pj, 2.6 * base.leakage_pj);
    assert!(
        compute(Corner {
            eta_clock: 0.99,
            ..tt
        })
        .dynamic_pj
            < base.dynamic_pj
    );
    assert!(compute(high).dynamic_pj > base.dynamic_pj);
    let wire = |p| model.link(0, SyncWire, p).unwrap();
    close(wire(high).energy_pj() / wire(tt).energy_pj(), 1.21);
    close(wire(fast).energy_pj() / wire(tt).energy_pj(), 1.06);
    assert!(wire(hot).flight_ps > wire(tt).flight_ps);
    let wdm = |p| model.link(0, OpticalWdm, p).unwrap();
    assert_eq!(wdm(tt).heater_pj, 0.0);
    close(
        wdm(hot).heater_pj,
        0.2 * (wdm(tt).flight_ps + wdm(tt).serialization_ps) * 1e-3,
    );
    assert!(wdm(hot).energy_pj() > wdm(tt).energy_pj());
    let drift = Corner {
        optical_loss_db: 3.0,
        ..tt
    };
    close(
        wdm(drift).transport_pj / wdm(tt).transport_pj,
        10_f64.powf(0.3) * 1.06,
    );
    assert_eq!(wire(tt), wire(drift));
}

#[test]
fn serialization_bump_and_fifo_costs() {
    let mut w = fir();
    let tt = Corner::default();
    let drift = Corner {
        link_parasitic_scale: 1.25,
        ..tt
    };
    let model = Model::new(&w, Prices::default()).unwrap();
    let bond = model.link(0, HybridBond, tt).unwrap();
    close(bond.transport_pj, 128.0 * (0.005 + 0.006 * 0.32));
    let ser = model.link(0, SerDes, tt).unwrap();
    close(ser.serialization_ps, 1280.0);
    close(
        model.link(0, OpticalWdm, tt).unwrap().serialization_ps,
        160.0,
    );
    close(
        model.link(0, SerDes, drift).unwrap().transport_pj,
        1.25 * ser.transport_pj,
    );
    assert!(model.link(0, HybridBond, drift).unwrap().transport_pj > bond.transport_pj);
    w.channels[0].capacity = 3;
    let packed = Model::new(&w, Prices::default())
        .unwrap()
        .link(0, SerDes, tt)
        .unwrap();
    close(2.0 * packed.flight_ps, ser.flight_ps);
    assert_eq!(packed.energy_pj(), ser.energy_pj());
}

#[test]
fn physical_correlation_and_frozen_innovations() {
    let mut space = Space::default();
    let base = space.draw([0.5; 6]).unwrap();
    let mut u = [0.5; 6];
    u[0] = 1.0;
    let fast = space.draw(u).unwrap();
    close(fast.temp_c - base.temp_c, 5.0);
    assert!(fast.eta_clock < base.eta_clock);
    assert!(fast.optical_loss_db > base.optical_loss_db);
    assert!(fast.link_parasitic_scale > base.link_parasitic_scale);
    space.lo.process_sigma = 0.0;
    space.hi.process_sigma = 0.0;
    assert_eq!(space.draw(u).unwrap(), base);
    u[1] = 1.0;
    assert!(space.draw(u).unwrap().temp_c > base.temp_c);
    for bad in [f64::NAN, -0.01, 1.01] {
        assert!(space.draw([bad; 6]).is_err());
    }
}

#[test]
fn stage_and_traffic_accounting_matches_locked_batches() {
    let original = recant_energy::pvt_yield::canonical_workloads().unwrap();
    let mut domains = Vec::<Domain>::new();
    for ((w, o), (stages, bits)) in canonical_workloads().unwrap().iter().zip(original).zip([
        (3, 512),
        (2, 256),
        (4, 192),
        (4, 1088),
        (4, 320),
    ]) {
        assert_eq!(w.name, o.name);
        assert_eq!(w.islands.len(), stages);
        assert_eq!(
            w.islands.iter().map(|i| i.cycles).sum::<u64>(),
            o.system.batch_cycles
        );
        close(
            w.islands.iter().map(|i| i.steps).sum(),
            o.system.batch_steps,
        );
        assert_eq!(
            w.channels
                .iter()
                .map(|c| c.words * u32::from(c.word_bits))
                .sum::<u32>(),
            bits
        );
        for i in &w.islands {
            if !domains.contains(&i.domain) {
                domains.push(i.domain);
            }
        }
    }
    assert_eq!(domains, [Lal2, S2Lal, Rtwo, Optical]);
}

#[test]
fn refuse_nonfinite_inputs_and_overflow() {
    let mut w = fir();
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
        let mut bad = w.clone();
        bad.channels[0].length_mm = x;
        assert!(Model::new(&bad, Prices::default()).is_err());
        bad = w.clone();
        bad.islands[0].steps = x;
        assert!(Model::new(&bad, Prices::default()).is_err());
        for i in 0..8 {
            let mut p = Prices::default();
            let fields = [
                &mut p.wire_pj_per_bit_mm,
                &mut p.bump_pj_per_bit,
                &mut p.serdes_pj_per_bit,
                &mut p.conversion_pj_per_bit,
                &mut p.conversion_ps,
                &mut p.launch_pj_per_bit,
                &mut p.mesh_pj_per_step,
                &mut p.wall_plug,
            ];
            *fields[i] = x;
            assert!(Model::new(&w, p).is_err());
        }
        for i in 0..6 {
            let mut values = Corner::default().values();
            values[i] = if x == -1.0 { -10.0 } else { x };
            assert!(Corner::from_values(values).validate().is_err());
        }
    }
    w.channels[0].length_mm = f64::MAX;
    let model = Model::new(&w, Prices::default()).unwrap();
    assert!(model.evaluate(Corner::default()).is_err());
    assert!(model.link(0, SyncWire, Corner::default()).is_err());
    assert!(model.link(2, HybridBond, Corner::default()).is_err());
}

#[test]
fn refuse_bad_graph_and_sampling_plan() {
    for case in 0..10 {
        let mut w = fir();
        match case {
            0 => w.channels.clear(),
            1 => w.islands.truncate(1),
            2 => w.channels[0].src = 2,
            3 => w.channels[0].dst = 2,
            4 => w.channels[0].dst = 0,
            5 => w.channels[0].capacity = 0,
            6 => w.channels[0].words = 0,
            7 => w.channels[0].word_bits = 0,
            8 => w.channels[0].word_bits = 65,
            _ => w.islands[0].cycles = 0,
        }
        assert!(analyze_yield(w, plan(16)).is_err(), "{case}");
    }
    for n in [0, 1, 15, 65537, usize::MAX] {
        assert!(analyze_yield(fir(), plan(n)).is_err());
    }
    for i in 0..6 {
        let mut c = plan(16);
        let mut lo = c.space.lo.values();
        let mut hi = c.space.hi.values();
        std::mem::swap(&mut lo[i], &mut hi[i]);
        c.space = Space {
            lo: Corner::from_values(lo),
            hi: Corner::from_values(hi),
        };
        assert!(analyze_yield(fir(), c).is_err());
    }
}
