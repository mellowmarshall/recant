#![doc = "Canonical Edition 2028 stacks. RTWO uses an eight-phase electrical tap model. The optical island clocks its four-phase electronic interface."]

use super::{Channel, FullDie3dSpec, Landing};
use crate::full_die::benchmarks::profile;
use crate::island_floorplan::benchmarks::Benchmark;
use crate::spatial_links::{LinkOverride, SpatialLinkRules, SpatialLinkType::*};

fn stack(name: &'static str, width: i64, domains: [&[&str]; 2], lanes: usize) -> FullDie3dSpec {
    let four = domains[0].len() == 4;
    let tiers = std::array::from_fn(|t| {
        let mut design = Benchmark::new(if t == 0 { "T0" } else { "T1" }, 2, domains[t]);
        let mut means = Vec::new();
        for site in &mut design.islands {
            site.width_um = width;
            let (phases, load) = match site.name.as_str() {
                "2lal" => (4, 6.0),
                "s2lal" => (8, 8.0),
                "rtwo" => (8, 10.0),
                "optical" => (4, 5.0),
                _ => unreachable!(),
            };
            site.phase_count = phases;
            means.push(load + t as f64);
        }
        profile(design, &means)
    });
    let w = width as f64;
    let mut links = Vec::new();
    for t in 0..=1_u8 {
        let pad = |tier: u8, i: usize, dx_um, dy_um| Landing {
            tier,
            island: domains[usize::from(tier)][i].into(),
            dx_um,
            dy_um,
        };
        let row = if four { 2 } else { 0 };
        let mut channel = |kind, src, dst, lanes, overrides| {
            links.push(Channel {
                name: format!("t{t}_{kind:?}"),
                kind,
                src,
                dst,
                lanes,
                word_bits: 64,
                overrides,
            });
        };
        channel(
            SyncWire,
            pad(t, 0, w + 44., 70.),
            pad(t, 1, -44., 70.),
            lanes,
            LinkOverride::default(),
        );
        channel(
            SerDes,
            pad(t, row, w + 44., 140.),
            pad(t, row + 1, -44., 140.),
            lanes / 4,
            LinkOverride::default(),
        );
        let i = usize::from(t);
        channel(
            HybridBond,
            pad(t, i, 60., -50.),
            pad(1 - t, i, w - 60., -50.),
            2 * lanes,
            LinkOverride {
                bump_pitch_um: Some(4.),
                koz_um: Some(8.),
                ..Default::default()
            },
        );
        let src = pad(t, 0, 80., 245.);
        let dst = pad(t, row + 1, w - 80., if four { -45. } else { 245. });
        channel(
            OpticalWdm,
            src,
            dst,
            lanes / 2,
            LinkOverride {
                detour_y_um: (!four).then_some(470.),
                ..Default::default()
            },
        );
    }
    FullDie3dSpec {
        name: name.into(),
        tiers,
        rules: SpatialLinkRules {
            die_width_um: 480. + 2. * w,
            die_height_um: if four { 880. } else { 520. },
            ..Default::default()
        },
        links,
    }
}

/// Two islands per tier with complementary electrical interfaces.
pub fn ed2028_hetero_3d_2island() -> FullDie3dSpec {
    stack(
        "ed2028_hetero_3d_2island",
        200,
        [&["2lal", "s2lal"], &["rtwo", "optical"]],
        8,
    )
}

/// Four FFT domains per tier with reversed upper-stage order.
pub fn ed2028_fft_3d_4island() -> FullDie3dSpec {
    stack(
        "ed2028_fft_3d_4island",
        240,
        [
            &["2lal", "s2lal", "rtwo", "optical"],
            &["optical", "rtwo", "s2lal", "2lal"],
        ],
        12,
    )
}

/// Four domains per tier with a wider compute spine and 32-bump stacks.
pub fn ed2028_ai_spine_3d_4island() -> FullDie3dSpec {
    stack(
        "ed2028_ai_spine_3d_4island",
        280,
        [
            &["s2lal", "rtwo", "2lal", "optical"],
            &["rtwo", "s2lal", "optical", "2lal"],
        ],
        16,
    )
}

/// Stable order for batch signoff.
pub fn canonical() -> [FullDie3dSpec; 3] {
    [
        ed2028_hetero_3d_2island(),
        ed2028_fft_3d_4island(),
        ed2028_ai_spine_3d_4island(),
    ]
}
