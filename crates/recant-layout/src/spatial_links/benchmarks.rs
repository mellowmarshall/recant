#![doc = "Canonical Edition 2028 multi-tier 4-link spatial interconnect benchmarks."]

use super::{
    IslandRegion, KeepoutBox, LinkOverride, SpatialDieSpec, SpatialLinkRules, SpatialLinkSpec,
    SpatialLinkType, TierCoord,
};

/// Two-tier 3D stacked Edition 2028 benchmark exercising all four interconnect fabrics
/// (`SyncWire`, 3D `HybridBond`, `SerDes`, and `OpticalWdm`) with active islands and a
/// verified orthogonal waveguide crossing.
pub fn edition_2028_3d_stack() -> SpatialDieSpec {
    SpatialDieSpec {
        name: "edition_2028_3d_stack".into(),
        rules: SpatialLinkRules::default(),
        islands: vec![
            IslandRegion {
                name: "t0_front".into(),
                bounds: KeepoutBox::new(0, 80.0, 100.0, 320.0, 320.0),
            },
            IslandRegion {
                name: "t0_core".into(),
                bounds: KeepoutBox::new(0, 480.0, 100.0, 740.0, 320.0),
            },
            IslandRegion {
                name: "t0_io".into(),
                bounds: KeepoutBox::new(0, 880.0, 100.0, 1120.0, 320.0),
            },
            IslandRegion {
                name: "t1_sram_west".into(),
                bounds: KeepoutBox::new(1, 80.0, 100.0, 320.0, 320.0),
            },
            IslandRegion {
                name: "t1_sram_east".into(),
                bounds: KeepoutBox::new(1, 480.0, 100.0, 740.0, 320.0),
            },
            IslandRegion {
                name: "t1_ctrl".into(),
                bounds: KeepoutBox::new(1, 880.0, 100.0, 1120.0, 320.0),
            },
        ],
        links: vec![
            SpatialLinkSpec {
                name: "wire_t0_bus".into(),
                kind: SpatialLinkType::SyncWire,
                src: TierCoord::new(0, 320.0, 210.0),
                dst: TierCoord::new(0, 480.0, 210.0),
                lanes: 16,
                word_bits: 64,
                overrides: LinkOverride::default(),
            },
            SpatialLinkSpec {
                name: "wire_t1_ctrl".into(),
                kind: SpatialLinkType::SyncWire,
                src: TierCoord::new(1, 740.0, 210.0),
                dst: TierCoord::new(1, 880.0, 250.0),
                lanes: 8,
                word_bits: 32,
                overrides: LinkOverride::default(),
            },
            SpatialLinkSpec {
                name: "hb_t0_t1_west".into(),
                kind: SpatialLinkType::HybridBond,
                src: TierCoord::new(0, 200.0, 460.0),
                dst: TierCoord::new(1, 200.0, 460.0),
                lanes: 16,
                word_bits: 64,
                overrides: LinkOverride {
                    bump_pitch_um: Some(4.0),
                    tsv_diameter_um: Some(1.0),
                    koz_um: Some(10.0),
                    ..LinkOverride::default()
                },
            },
            SpatialLinkSpec {
                name: "hb_t0_t1_east".into(),
                kind: SpatialLinkType::HybridBond,
                src: TierCoord::new(0, 610.0, 460.0),
                dst: TierCoord::new(1, 610.0, 460.0),
                lanes: 64,
                word_bits: 64,
                overrides: LinkOverride {
                    bump_pitch_um: Some(3.0),
                    tsv_diameter_um: Some(1.0),
                    koz_um: Some(8.0),
                    ..LinkOverride::default()
                },
            },
            SpatialLinkSpec {
                name: "serdes_t0_east".into(),
                kind: SpatialLinkType::SerDes,
                src: TierCoord::new(0, 740.0, 180.0),
                dst: TierCoord::new(0, 880.0, 240.0),
                lanes: 4,
                word_bits: 64,
                overrides: LinkOverride::default(),
            },
            SpatialLinkSpec {
                name: "wdm_t0_backbone".into(),
                kind: SpatialLinkType::OpticalWdm,
                src: TierCoord::new(0, 100.0, 680.0),
                dst: TierCoord::new(0, 1100.0, 680.0),
                lanes: 8,
                word_bits: 64,
                overrides: LinkOverride::default(),
            },
            SpatialLinkSpec {
                name: "wdm_t0_cross".into(),
                kind: SpatialLinkType::OpticalWdm,
                src: TierCoord::new(0, 400.0, 560.0),
                dst: TierCoord::new(0, 820.0, 820.0),
                lanes: 4,
                word_bits: 64,
                overrides: LinkOverride::default(),
            },
        ],
    }
}

/// Minimal four-link 2-tier fixture with one link of each Edition 2028 fabric.
pub fn four_link_minimal() -> SpatialDieSpec {
    SpatialDieSpec {
        name: "four_link_minimal".into(),
        rules: SpatialLinkRules::default(),
        islands: vec![
            IslandRegion {
                name: "base_logic".into(),
                bounds: KeepoutBox::new(0, 60.0, 60.0, 260.0, 240.0),
            },
            IslandRegion {
                name: "top_mem".into(),
                bounds: KeepoutBox::new(1, 60.0, 60.0, 260.0, 240.0),
            },
        ],
        links: vec![
            SpatialLinkSpec {
                name: "sync_0".into(),
                kind: SpatialLinkType::SyncWire,
                src: TierCoord::new(0, 300.0, 150.0),
                dst: TierCoord::new(0, 450.0, 150.0),
                lanes: 8,
                word_bits: 32,
                overrides: LinkOverride::default(),
            },
            SpatialLinkSpec {
                name: "hb_0".into(),
                kind: SpatialLinkType::HybridBond,
                src: TierCoord::new(0, 160.0, 400.0),
                dst: TierCoord::new(1, 160.0, 400.0),
                lanes: 9,
                word_bits: 32,
                overrides: LinkOverride {
                    bump_pitch_um: Some(3.0),
                    tsv_diameter_um: Some(1.0),
                    koz_um: Some(6.0),
                    ..LinkOverride::default()
                },
            },
            SpatialLinkSpec {
                name: "serdes_0".into(),
                kind: SpatialLinkType::SerDes,
                src: TierCoord::new(0, 600.0, 140.0),
                dst: TierCoord::new(0, 900.0, 200.0),
                lanes: 2,
                word_bits: 64,
                overrides: LinkOverride::default(),
            },
            SpatialLinkSpec {
                name: "wdm_0".into(),
                kind: SpatialLinkType::OpticalWdm,
                src: TierCoord::new(0, 120.0, 650.0),
                dst: TierCoord::new(0, 920.0, 750.0),
                lanes: 4,
                word_bits: 64,
                overrides: LinkOverride::default(),
            },
        ],
    }
}
