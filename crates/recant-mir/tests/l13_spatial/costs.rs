use super::*;

fn four_links() -> SpatialProgram {
    let mut p = pair();
    for r in &mut p.topology.regions {
        r.clock_period_ps = 100;
    }
    p.topology.channels.clear();
    p.regions.clear();
    let mut sender = trace(A, vec![]);
    let mut receiver = trace(B, vec![]);
    for (i, link) in LinkKind::ALL.into_iter().enumerate() {
        let id = ChannelId(i as u32);
        let mut ch = channel(id, A, B, link);
        ch.name = format!("lane-{i}");
        p.topology.channels.push(ch);
        sender.ops.push(send(id, i));
        receiver.ops.push(recv(id, i));
    }
    p.regions.extend([sender, receiver]);
    p
}

#[test]
fn canonical_keys_and_four_link_projection() {
    let mut p = four_links();
    let report = cost::report(&p).unwrap();
    let keys = ["wire", "hybrid_bond", "serdes", "wdm"];
    assert_eq!(report.links.len(), 4);
    for (i, row) in report.links.iter().enumerate() {
        assert_eq!(row.link.name(), keys[i]);
        assert_eq!(LinkKind::parse(keys[i]), Some(row.link));
        assert_eq!(row.words, 1);
        assert_eq!(row.conversions_per_word, [0, 0, 2, 1][i]);
        assert_eq!(row.pj_per_word, [0.32, 0.16, 20.0, 4.0][i]);
        assert_eq!(row.total_pj, row.pj_per_word);
        assert_eq!(row.flight_ps, [20, 10, 200, 100][i]);
        assert_eq!(row.serialization_ps, [0, 0, 320, 40][i]);
        assert_eq!(row.latency_ps, [20, 10, 520, 140][i]);
        assert_eq!(row.total_latency_ps, u128::from(row.latency_ps));
        assert_eq!(row.bandwidth_gbps, [320.0, 320.0, 100.0, 320.0][i]);
    }
    assert_eq!(LinkKind::parse("unknown"), None);
    assert_eq!(report.total_pj, 24.48);
    assert_eq!(report.total_latency_ps, 690);
    assert_eq!(report.total_words, 4);
    assert_eq!(report.total_conversions, 3);
    assert_eq!(report, cost::report(&p.invert().unwrap()).unwrap());
    p.topology.channels.reverse();
    assert_eq!(report, cost::report(&p).unwrap());
}

#[test]
fn optical_boundaries_are_priced_at_each_electrical_endpoint() {
    for (src, dst, count, pj) in [
        (OpticalMzi, OpticalMzi, 0, 0.8),
        (OpticalMzi, PisaT, 1, 4.0),
        (Adiabatic2Lal, OpticalMzi, 1, 4.0),
        (PisaT, Adiabatic2Lal, 2, 7.2),
    ] {
        let mut p = pair();
        p.topology.regions[0].arch = src;
        p.topology.regions[1].arch = dst;
        p.regions[0].ops.push(send(AB, 1));
        p.regions[1].ops.push(Commit { channel: AB });
        p.regions[1].allows_horizon = true;
        let report = cost::report(&p).unwrap();
        let row = &report.links[0];
        assert_eq!(row.conversions_per_word, count);
        assert_eq!(row.pj_per_word, pj);
        assert_eq!(report.total_pj, 2.0 * pj);
        assert_eq!(report.total_conversions, 2 * u128::from(count));
        assert_eq!(report.total_latency_ps, 280);
    }
}

#[test]
fn partial_wavelength_bundle_and_slow_peer_limit_bandwidth() {
    let mut p = pair();
    p.topology.channels[0].word_bits = 9;
    p.topology.regions[1].clock_period_ps = 300;
    let report = cost::report(&p).unwrap();
    let row = &report.links[0];
    assert_eq!(row.serialization_ps, 20);
    assert_eq!(row.bandwidth_gbps, 30.0);
    assert_eq!(row.pj_per_word, 1.125);
    p.regions.iter_mut().for_each(|r| r.ops.clear());
    let unused = cost::report(&p).unwrap();
    assert_eq!(unused.total_words, 0);
    assert_eq!(unused.total_pj, 0.0);
    assert_eq!(unused.total_latency_ps, 0);
    assert_eq!(unused.links[0].words, 0);
}

#[test]
fn hostile_labels_stay_in_one_cell_and_one_json_string() {
    let mut p = pair();
    p.topology.channels[0].name = "λ|\\`\r\n\t\u{1}\"<&>[a]*".into();
    let report = cost::report(&p).unwrap();
    let json = report.to_json();
    let md = report.to_markdown();
    assert!(json.contains(r#""name":"λ|\\`\r\n\t\u0001\"\u003c\u0026\u003e[a]*""#));
    assert!(md.contains(r#"λ\|\\\`    "&lt;&amp;&gt;\[a\]\*"#), "{md}");
    assert_eq!(md.lines().filter(|line| line.starts_with('|')).count(), 3);
    for text in [&json, &md] {
        assert!(text.contains("[I] UNCALIBRATED"));
    }
    assert_eq!(json, report.to_json());
    assert_eq!(md, report.to_markdown());
    assert!(json.contains(cost::SCHEMA));
}

#[test]
fn nonfinite_and_negative_zero_are_never_emitted_as_numbers() {
    let mut report = cost::report(&pair()).unwrap();
    report.links[0].pj_per_word = -0.0;
    report.links[0].total_pj = f64::INFINITY;
    report.links[0].bandwidth_gbps = f64::NEG_INFINITY;
    report.total_pj = f64::NAN;
    let json = report.to_json();
    assert!(json.contains(r#""pj_per_word":0,"#));
    assert_eq!(json.matches(":null").count(), 3);
    for text in [json, report.to_markdown()] {
        for invalid in ["-0", "NaN", "inf"] {
            assert!(!text.contains(invalid), "{text}");
        }
    }
}
