use super::*;
use sobol::{Sensitivity, estimate, pairs};

#[test]
fn shifted_net_balances_all_twelve_columns() {
    let mut bins = [[false; 256]; 12];
    for (a, b) in pairs().take(256) {
        for (i, x) in a.into_iter().chain(b).enumerate() {
            assert!((0.0..1.0).contains(&x) && x != 0.0 && x != 0.5);
            let slot = &mut bins[i][(x * 256.0) as usize];
            assert!(!*slot);
            *slot = true;
        }
    }
    let (a, b) = pairs().nth(32767).unwrap();
    let reference = [
        1, 21845, 12407, 16641, 16561, 23403, 15395, 32593, 24853, 10691, 17413, 12623,
    ];
    for (i, x) in a.into_iter().chain(b).enumerate() {
        let mask = 0x9e37_79b9u32.wrapping_mul(i as u32 + 1);
        assert_eq!((x * 4294967296.0) as u32 ^ mask, reference[i] << 17);
    }
}

#[test]
fn additive_closed_form_first_and_total() {
    let weights = [1., -2., 3., -4., 5., -6.];
    let s = estimate(32768, |u| {
        7.0 + u.into_iter().zip(weights).map(|(x, k)| x * k).sum::<f64>()
    })
    .unwrap();
    for (r, k) in s.iter().zip(weights) {
        let expected = k * k / 91.0;
        assert!((r.s_i - expected).abs() < 0.0005, "{r:?} vs {expected}");
        assert!((r.s_ti - expected).abs() < 0.0005, "{r:?} vs {expected}");
    }
    assert_eq!(estimate(16, |_| 42.0).unwrap(), [Sensitivity::default(); 6]);
    assert!(estimate(16, |_| f64::NAN).is_err());
    assert!(estimate(0, |_| 1.0).is_err());
}

/// Variances are 1/12, 16/45 and 1/4. The centered interaction has
/// zero first-order effect and appears in both total effects.
#[test]
fn nonlinear_closed_form_and_interactions() {
    let s = estimate(32768, |[x, y, _, _, z, w]| {
        1e-30 * (x + 2.0 * y * y + 6.0 * (z - 0.5) * (w - 0.5))
    })
    .unwrap();
    let first = [15., 64., 0., 0., 0., 0.];
    let total = [15., 64., 0., 0., 45., 45.];
    for (i, r) in s.iter().enumerate() {
        assert!((r.s_i - first[i] / 124.).abs() < 0.001, "{i} {r:?}");
        assert!((r.s_ti - total[i] / 124.).abs() < 0.001, "{i} {r:?}");
    }
}

fn exhaustive(w: &Workload, p: Corner, prices: Prices) -> Evaluation {
    let model = Model::new(w, prices).unwrap();
    let r = model.evaluate(p).unwrap();
    let links: Vec<_> = (0..w.channels.len())
        .map(|i| Fabric::ALL.map(|f| model.link(i, f, p).unwrap()))
        .collect();
    let price = |choices: &[Fabric]| {
        let mut x = Point {
            compute: r.uniform[0].compute,
            link_pj: 0.,
            link_ps: 0.,
        };
        for (&choice, row) in choices.iter().zip(&links) {
            x.link_pj += row[choice as usize].energy_pj();
            x.link_ps += row[choice as usize].delay_ps();
        }
        x
    };
    for f in Fabric::ALL {
        assert_eq!(price(&vec![f; links.len()]), r.uniform[f as usize]);
    }
    assert_eq!(price(&r.energy_mix), r.energy_optimal);
    assert_eq!(price(&r.edp_mix), r.edp_optimal);
    let mut best_e = f64::INFINITY;
    let mut best_edp = f64::INFINITY;
    for mask in 0..4usize.pow(links.len() as u32) {
        let assignment: Vec<_> = (0..links.len())
            .map(|i| Fabric::ALL[(mask >> (2 * i)) & 3])
            .collect();
        let point = price(&assignment);
        best_e = best_e.min(point.energy_pj());
        best_edp = best_edp.min(point.edp_js());
    }
    assert_eq!(best_e, r.energy_optimal.energy_pj());
    assert_eq!(best_edp, r.edp_optimal.edp_js());
    r
}

#[test]
fn exact_mixes_match_exhaustive_product_search() {
    let mut different = false;
    for mut w in canonical_workloads().unwrap() {
        for p in [Corner::default(), Space::default().hi, Space::default().lo] {
            let r = exhaustive(&w, p, Prices::default());
            different |= r.energy_mix != r.edp_mix;
        }
        for (i, c) in w.channels.iter_mut().enumerate() {
            c.length_mm = 0.5 + 10.0 * i as f64;
            c.words = 120_000;
            c.capacity = 1;
        }
        let r = exhaustive(&w, Corner::default(), Prices::default());
        different |= r.energy_mix != r.edp_mix;
    }
    assert!(different);
}

#[test]
fn multiscale_delays_preserve_the_intermediate_edp_minimum() {
    let mut w = fir();
    for (c, (length, words, bits)) in w
        .channels
        .iter_mut()
        .zip([(1e16, 1, 1), (8e7, 100_000, 64)])
    {
        c.length_mm = length;
        c.words = words;
        c.word_bits = bits;
        c.capacity = words;
    }
    let prices = Prices {
        wire_pj_per_bit_mm: 0.0,
        bump_pj_per_bit: 100.0,
        serdes_pj_per_bit: 1e9,
        conversion_pj_per_bit: 0.0,
        conversion_ps: 0.0,
        launch_pj_per_bit: 1.0,
        ..Prices::default()
    };
    let r = exhaustive(&w, Corner::default(), prices);
    assert_eq!(r.energy_mix, [SyncWire, SyncWire]);
    assert_eq!(r.edp_mix, [OpticalWdm, SyncWire]);
}

#[test]
fn near_collinear_switches_keep_the_fastest_fabric() {
    let mut w = fir();
    let c = &mut w.channels[0];
    c.length_mm = 32.0;
    c.words = 1;
    c.word_bits = 1;
    let third = workloads::Channel {
        length_mm: 16.0,
        ..*c
    };
    w.channels.push(third);
    let prices = Prices {
        wire_pj_per_bit_mm: 1e-5,
        bump_pj_per_bit: 0.0005,
        conversion_pj_per_bit: 0.0,
        conversion_ps: 0.0,
        launch_pj_per_bit: 0.00021716023448949682,
        ..Prices::default()
    };
    let p = Corner::default();
    let m = Model::new(&w, prices).unwrap();
    let [wire, bond, wdm] = [SyncWire, HybridBond, OpticalWdm].map(|f| m.link(0, f, p).unwrap());
    let slope = |a: fabric::LinkCost, b: fabric::LinkCost| {
        (b.energy_pj() - a.energy_pj()) / (a.delay_ps() - b.delay_ps())
    };
    assert!(slope(wire, bond) < slope(wire, wdm));
    assert!(slope(bond, wdm) < slope(wire, bond));
    let r = exhaustive(&w, p, prices);
    assert_eq!(r.edp_mix, [OpticalWdm, SyncWire, OpticalWdm]);
}

#[test]
fn conserve_wins_and_replay_both_maxima_for_all_workloads() {
    for r in spatial_yield_suite(plan(128)).unwrap() {
        let model = Model::new(&r.workload, r.config.prices).unwrap();
        let mut totals = [0.0; 2];
        for (i, f) in r.fabrics.iter().enumerate() {
            assert!((0.0..=1.0).contains(&f.mean_link_share));
            for (k, o) in [f.energy_pj, f.edp_js].iter().enumerate() {
                totals[k] += o.win_pct;
                assert!(o.margin_25_pct <= o.margin_10_pct && o.margin_10_pct <= o.win_pct);
                assert!(
                    0.0 < o.p05 && o.p05 < o.p50 && o.p50 < o.p95 && o.p95 <= o.worst_sample.value
                );
                let score = |p| {
                    let v = model.evaluate(p).unwrap();
                    if k == 0 {
                        v.uniform.get(i).unwrap_or(&v.energy_optimal).energy_pj()
                    } else {
                        v.uniform.get(i).unwrap_or(&v.edp_optimal).edp_js()
                    }
                };
                for witness in [o.worst_sample, o.worst_vertex] {
                    assert_eq!(score(witness.corner), witness.value);
                }
                let lo = r.config.space.lo.values();
                let hi = r.config.space.hi.values();
                let max = (0..64)
                    .map(|mask| {
                        score(Corner::from_values(std::array::from_fn(|j| {
                            if mask & (1 << j) == 0 { lo[j] } else { hi[j] }
                        })))
                    })
                    .fold(0.0, f64::max);
                assert_eq!(max, o.worst_vertex.value);
            }
        }
        for sum in totals {
            assert!((sum - 100.0).abs() < 1e-9);
        }
    }
}

#[test]
fn fixed_point_ties_favor_uniform_wire() {
    let tt = Corner::default();
    let cfg = YieldConfig {
        space: Space { lo: tt, hi: tt },
        ..plan(16)
    };
    let report = analyze_yield(fir(), cfg).unwrap();
    for (i, f) in report.fabrics.iter().enumerate() {
        for o in [f.energy_pj, f.edp_js] {
            assert_eq!(o.win_pct, if i == 0 { 100.0 } else { 0.0 });
            assert_eq!((o.margin_10_pct, o.margin_25_pct), (0., 0.));
            assert_eq!(o.p05, o.p95);
            assert_eq!(o.worst_sample, o.worst_vertex);
            assert_eq!(o.worst_sample.corner, tt);
        }
        assert_eq!(f.energy_indices, [Sensitivity::default(); 6]);
        assert_eq!(f.link_share_indices, [Sensitivity::default(); 6]);
    }
}

#[test]
fn uniform_wdm_margins_exclude_the_tied_mix() {
    let mut w = fir();
    for island in &mut w.islands {
        island.domain = Optical;
    }
    for channel in &mut w.channels {
        channel.words = 4096;
        channel.capacity = channel.words;
    }
    let mut config = plan(256);
    config.prices.conversion_pj_per_bit = 0.1;
    let report = analyze_yield(w, config).unwrap();
    let wdm = &report.fabrics[OpticalWdm as usize];
    for o in [wdm.energy_pj, wdm.edp_js] {
        assert_eq!(
            (o.win_pct, o.margin_10_pct, o.margin_25_pct),
            (100., 100., 100.)
        );
    }
}

#[test]
fn independent_draws_recover_margin_counts_and_statistics() {
    let mut w = canonical_workloads().unwrap().remove(2);
    w.islands[2].domain = Optical;
    w.islands[3].domain = Optical;
    w.channels.remove(1);
    for c in &mut w.channels {
        c.words = 100_000;
        c.length_mm = 0.1;
    }
    let config = plan(256);
    let report = analyze_yield(w, config).unwrap();
    let model = Model::new(&report.workload, config.prices).unwrap();
    let draw = |a| model.evaluate(config.space.draw(a).unwrap()).unwrap();
    let f = &report.fabrics[4];
    let energy = estimate(config.samples, |u| draw(u).energy_optimal.energy_pj()).unwrap();
    assert_eq!(energy, f.energy_indices);
    let share = estimate(config.samples, |u| draw(u).energy_optimal.link_share()).unwrap();
    assert_eq!(share, f.link_share_indices);
    for (k, o) in [f.energy_pj, f.edp_js].iter().enumerate() {
        let mut margins = [0; 3];
        let mut values = Vec::new();
        for (a, _) in pairs().take(config.samples) {
            let v = draw(a);
            let cost = if k == 0 {
                Point::energy_pj
            } else {
                Point::edp_js
            };
            let best = v
                .uniform
                .map(cost)
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            let mix = cost(if k == 0 {
                v.energy_optimal
            } else {
                v.edp_optimal
            });
            values.push(mix);
            let saving = 1.0 - mix / best;
            for (hit, ok) in margins
                .iter_mut()
                .zip([saving > 0., saving >= 0.10, saving >= 0.25])
            {
                *hit += usize::from(ok);
            }
        }
        assert_eq!(
            margins.map(|n| 100.0 * n as f64 / 256.0),
            [o.win_pct, o.margin_10_pct, o.margin_25_pct]
        );
        assert!(o.margin_10_pct > o.margin_25_pct && o.margin_25_pct > 0.);
        values.sort_by(f64::total_cmp);
        close(o.mean, values.iter().sum::<f64>() / 256.);
        close(o.p05, 0.25 * values[12] + 0.75 * values[13]);
        close(o.p50, 0.5 * (values[127] + values[128]));
        close(o.p95, 0.75 * values[242] + 0.25 * values[243]);
        assert_eq!(o.worst_sample.value, values[255]);
    }
}
