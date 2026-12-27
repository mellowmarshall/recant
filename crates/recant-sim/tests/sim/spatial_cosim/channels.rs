use super::*;
use recant_sim::rtwo_ring::{RtwoConfig, solve_rtwo};
use recant_sim::spatial_cosim::links::Signal;
use recant_sim::wdm_link::{WdmConfig, evaluate_wdm_link};

#[test]
fn each_medium_charges_only_opposite_domain_endpoints() {
    use ClockArch::{OpticalMzi as O, TwoLal as E};
    use LinkKind::*;
    let stack = stacked_3d_hybrid_4island();
    for kind in [SyncWire, HybridBond, SerDes, OpticalWdm] {
        for (src, dst, count) in [(E, E, 0), (O, E, 1), (E, O, 1), (O, O, 2)] {
            let mut t = planar_2lal_pair();
            let link = &mut t.links[0];
            *link = stack.links.iter().find(|l| l.kind == kind).unwrap().clone();
            link.src = 10;
            link.dst = 20;
            if kind == HybridBond {
                t.islands[1].tier = 1;
                t.islands[1].x_um = 0.0;
            }
            t.islands[0].arch = src;
            t.islands[1].arch = dst;
            let n = if kind == OpticalWdm { 2 - count } else { count };
            let p = passing(&t).links[0];
            assert_eq!(p.conversions, n);
            close(p.conversion_w, 32e9 * 0.5e-12 * f64::from(n), 1e-15);
            t.config.conversion_j_per_bit *= 2.0;
            let more = passing(&t).links[0];
            for (i, arch) in [src, dst].into_iter().enumerate() {
                let extra =
                    more.endpoint_w[i] - more.heaters_w[i] - p.endpoint_w[i] + p.heaters_w[i];
                let native = if kind == OpticalWdm { O } else { E };
                close(extra, if arch == native { 0.0 } else { 0.016 }, 1e-14);
            }
        }
    }
}

#[test]
fn elmore_phase_energy_and_copper_temperature() {
    let mut t = planar_2lal_pair();
    t.islands[1].frequency_hz = 1.2e9;
    let p = passing(&t);
    let temps = &p.islands;
    let copper = 1.0 + 0.00393 * ((temps[0].junction_c + temps[1].junction_c) * 0.5 - 25.0);
    let Signal::Synchronous {
        delay_s,
        skew_deg,
        margin_deg,
    } = p.links[0].signal
    else {
        panic!()
    };
    let delay = 35.0 * 248e-15 + 96.0 * copper * 128e-15;
    close(delay_s, delay, 1e-23);
    close(skew_deg, 360.0 * 1.2e9 * delay, 1e-13);
    close(margin_deg, 20.0 - skew_deg, 1e-13);
    close(p.links[0].energy_j_per_bit, 0.25 * 248e-15 * 0.64, 1e-25);
    t.config.ambient_c += 25.0;
    let hot = passing(&t);
    let Signal::Synchronous {
        delay_s: slower, ..
    } = hot.links[0].signal
    else {
        panic!()
    };
    assert!(slower > delay_s);
    let stack = passing(&stacked_3d_hybrid_4island());
    let bond = stack.links[0];
    let Signal::Synchronous { delay_s, .. } = bond.signal else {
        panic!()
    };
    let mean = stack.islands[0]
        .junction_c
        .midpoint(stack.islands[2].junction_c);
    close(
        delay_s,
        35.0 * 47e-15 + 0.21 * (1.0 + 0.00393 * (mean - 25.0)) * 27.5e-15,
        1e-24,
    );
    close(bond.energy_j_per_bit, 0.25 * 47e-15 * 0.64, 1e-25);
}

#[test]
fn rtwo_uses_ohmic_recovery_and_local_copper() {
    let mut t = stacked_3d_hybrid_4island();
    let p = passing(&t);
    let r = &p.islands[2];
    let copper = 1.0 + 0.00393 * (r.junction_c - 25.0);
    let mut line = RtwoConfig::default();
    line.r_per_m *= copper;
    let mode = solve_rtwo(&line).unwrap();
    let inv_q = copper * (1.0 / 200.0 + TAU * 0.00030);
    close(r.q, 1.0 / (inv_q + 1.0 / mode.q_ohmic.unwrap()), 1e-12);
    close(r.eta, mode.eta_ohmic * (-TAU * inv_q).exp(), 1e-14);
    close(r.clock_w, 0.64 * (1.0 - r.eta), 1e-14);
    t.config.ambient_c = 55.0;
    let hot = passing(&t);
    for (a, b) in hot.islands.iter().zip(&p.islands) {
        assert!(a.junction_c > b.junction_c && a.leakage_w > b.leakage_w);
        assert!(a.q < b.q && a.eta < b.eta && a.clock_w > b.clock_w);
    }
}

#[test]
fn serdes_nyquist_loss_thermal_noise_and_ber() {
    let mut t = stacked_3d_hybrid_4island();
    let p = passing(&t);
    let Signal::Serial {
        loss_db,
        snr_db,
        margin_db,
    } = p.links[4].signal
    else {
        panic!()
    };
    let rx = p.islands[0].junction_c;
    let copper = 1.0 + 0.00393 * (rx.midpoint(p.islands[1].junction_c) - 25.0);
    close(loss_db, 5.0 * (0.15 * (4.0 * copper).sqrt() + 0.08), 1e-13);
    let noise = 1.380_649e-23 * (rx + 273.15) * 4e9;
    close(snr_db, 10.0 * (1e-3 / noise).log10() - loss_db, 1e-13);
    close(margin_db, snr_db - 17.0, 1e-13);
    close(
        p.links[4].power_w() - p.links[4].conversion_w,
        1.7e-12 * 32e9,
        1e-14,
    );
    t.links[4].words_per_sec *= 2.0;
    let fast = passing(&t);
    let Signal::Serial {
        loss_db: loss,
        snr_db: snr,
        ..
    } = fast.links[4].signal
    else {
        panic!()
    };
    assert!(loss > loss_db && snr < snr_db);
    t.config.min_snr_db = snr_db;
    assert_eq!(
        solve(&t).unwrap().verdict,
        SignoffVerdict::Fail(vec![Violation::SerDesBer(5)])
    );
}

#[test]
fn waveguide_loss_receiver_and_two_local_heaters() {
    let mut t = photonic_wdm_spine();
    t.islands[0].fixed_w = 1.0;
    let p = passing(&t);
    let cfg = WdmConfig {
        num_channels: 4,
        bit_rate_hz: 8e9,
        length_mm: 6.0,
        mux_loss_db: 0.8 + 6.0 * 0.02,
        ..Default::default()
    };
    let expected = evaluate_wdm_link(&cfg).unwrap();
    let Signal::Optical {
        loss_db,
        margin_db,
        ber,
    } = p.links[0].signal
    else {
        panic!()
    };
    close(loss_db, 2.5 + 1.6 + 2.0 + 0.2 + 1.2 + 0.12, 1e-14);
    close(margin_db, expected.receiver.link_margin_db, 1e-13);
    assert_eq!(ber, expected.receiver.ber);
    let heaters = p.links[0].heaters_w;
    assert!(heaters[0] > heaters[1]);
    for (w, node) in heaters.iter().zip(&p.islands) {
        close(
            *w,
            4.0 * 0.012 * 0.08 / 20.0 * (node.junction_c - 25.0),
            1e-15,
        );
    }
    close(p.links[0].power_w(), 0.08 + heaters[0] + heaters[1], 1e-14);
    t.config.ambient_c = 45.0;
    let warm = passing(&t);
    for (i, w) in heaters.iter().enumerate() {
        assert!(warm.links[0].heaters_w[i] > *w);
    }
    t.links[0].crossings += 300;
    let run = solve(&t).unwrap();
    assert_eq!(
        run.verdict,
        SignoffVerdict::Fail(vec![Violation::OpticalBudget(1)])
    );
}

#[test]
fn concurrent_violations_retain_the_equilibrium() {
    let mut t = planar_2lal_pair();
    t.config.min_q = 149.0;
    t.config.max_skew_deg = 1.0;
    t.islands[1].t_max_c = Some(27.0);
    let run = solve(&t).unwrap();
    let SignoffVerdict::Fail(v) = run.verdict else {
        panic!()
    };
    assert_eq!(
        v,
        [
            Violation::ClockQ(10),
            Violation::Junction(20),
            Violation::ClockQ(20),
            Violation::Phase(1)
        ]
    );
    assert!(run.point.is_some());
}
