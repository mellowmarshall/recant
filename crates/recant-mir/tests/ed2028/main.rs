//! Edition 2028 source, ring and spatial parity.

mod fixtures;
mod parity;
mod rejection;

use parity::{Counts, FIXTURES, compile, exercise};
use recant_mir::spatial::{ChannelId, LinkKind, RegionId, cost};
use recant_mir::spatial_ast::StateSlot;
use recant_mir::target::TargetArch::*;

#[test]
fn all_vectors_and_all_policy_pairs() {
    for (name, src, inputs) in FIXTURES {
        let (_, counts) = exercise(src, inputs);
        let success = if name == "pipeline_2stage" { 42 } else { 41 };
        let guards = if name == "pipeline_2stage" { 8 } else { 0 };
        let horizon = name == "commit_horizon";
        assert_eq!(
            counts,
            Counts {
                inputs: success + guards / 4,
                forward: success * 4,
                reversed: if horizon { 0 } else { success * 16 },
                refused: if horizon { success * 16 } else { 0 },
                guards,
            },
            "{name}"
        );
        println!("{name} {counts:?}");
    }
}

#[test]
fn source_order_layout_and_four_declared_fabrics() {
    let (lowered, _) = compile(FIXTURES[1].1);
    assert_eq!(lowered, compile(FIXTURES[1].1).0);
    assert_eq!(
        lowered.call_order,
        [
            "Sensor::emit",
            "Filter::transform",
            "Sink::reflect",
            "Sensor::finish",
            "Filter::record"
        ]
    );
    assert_eq!(lowered.region_names["Filter"], RegionId(1));
    assert_eq!(lowered.channel_names["feedback"], ChannelId(2));
    assert_eq!(
        lowered.state_layout[&("Filter".into(), "value".into())],
        StateSlot {
            region: RegionId(1),
            reg: 1,
            flat: 3
        }
    );
    assert_eq!(lowered.channel_layout[&ChannelId(2)].buffer, 21..24);
    assert_eq!(lowered.flat_words, 28);
    let p = &lowered.program;
    for (i, ch) in p.topology.channels.iter().enumerate() {
        assert_eq!(ch.link, LinkKind::ALL[i]);
        assert_eq!(ch.capacity, i + 1);
        assert_eq!(ch.word_bits, 32);
    }
    let report = cost::report(p).unwrap();
    assert_eq!(report.total_words, 4);
    assert_eq!(report.total_conversions, 4);
    assert_eq!(report.total_latency_ps, 690);
    for (i, row) in report.links.iter().enumerate() {
        assert_eq!(row.link, LinkKind::ALL[i]);
        assert_eq!(row.words, 1);
        assert_eq!(row.bandwidth_gbps, 32.0);
        assert_eq!(row.total_pj, [0.32, 0.16, 20., 7.2][i]);
    }
    assert!(report.to_json().contains("[I] UNCALIBRATED"));
    assert!(report.to_markdown().contains("[I] UNCALIBRATED"));
}

#[test]
fn targets_clocks_and_defaults() {
    for (target, arch, period) in [
        ("", PisaT, 1000),
        (" at pisa", PisaT, 1000),
        (" at 2lal", Adiabatic2Lal, 200),
        (" at s2lal", Adiabatic2Lal, 300),
        (" at rtwo", Adiabatic2Lal, 100),
        (" at optical", OpticalMzi, 40),
        (" at native", NativeHost, 1000),
    ] {
        let (lowered, _) = compile(
            &FIXTURES[3]
                .1
                .replace("region Source", &format!("region Source{target}")),
        );
        let topology = &lowered.program.topology;
        assert_eq!(
            (
                topology.regions[0].arch,
                topology.regions[0].clock_period_ps
            ),
            (arch, period)
        );
        assert_eq!(topology.channels[0].link, LinkKind::SyncWire);
    }
    let (fft, _) = compile(FIXTURES[2].1);
    let ch = &fft.program.topology.channels[0];
    assert_eq!((ch.word_bits, ch.link), (32, LinkKind::OpticalWdm));
    assert_eq!(
        cost::report(&fft.program).unwrap().links[0].conversions_per_word,
        1
    );
}

#[test]
fn uniform_fabric_price_and_clock_or_serializer_ceiling() {
    let (mut lowered, _) = compile(FIXTURES[0].1);
    for (link, energy, latency, gbps) in [
        (LinkKind::SyncWire, 0.64, 40, 160.0),
        (LinkKind::HybridBond, 0.32, 20, 160.0),
        (LinkKind::SerDes, 40.0, 1040, 100.0),
        (LinkKind::OpticalWdm, 8.0, 280, 160.0),
    ] {
        lowered.program.topology.channels[0].link = link;
        let report = cost::report(&lowered.program).unwrap();
        assert_eq!(report.total_words, 2);
        assert_eq!(report.total_pj, energy);
        assert_eq!(report.total_latency_ps, latency);
        assert_eq!(report.links[0].bandwidth_gbps, gbps);
        assert_eq!(
            report,
            cost::report(&lowered.program.invert().unwrap()).unwrap()
        );
    }
}
