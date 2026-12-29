from __future__ import annotations

from typing import Any


def dead_cards(evidence_map: dict[str, list[str]]) -> list[dict[str, Any]]:
    return [
        {
            "card_id": "DEAD-001",
            "kind": "DEAD",
            "domain": "magnetics",
            "tags": ["fair-rite-67", "rm6", "ungapped"],
            "title": "Ungapped Fair-Rite 67 RM6 coil at 1 MHz",
            "summary": "Core-loss dominated ungapped Fair-Rite 67 RM6 coil stalls at Q=74.52 at 1 MHz.",
            "measured": {
                "q_1mhz": 74.52,
                "core": "Fair-Rite 67 RM6",
                "gapped": False,
                "freq_mhz": 1.0,
                "match_rules": [
                    {
                        "name": "ungapped_fair_rite_67",
                        "all": [
                            {"field": ["core", "ferrite"], "contains": "fair-rite-67"},
                            {"field": ["gapped"], "eq": False},
                        ],
                    }
                ],
            },
            "root_cause": "High ungapped core loss dominates coil resistance at 1 MHz (Q=74.52).",
            "reopen_condition": "Air-gapped core or lower-loss ferrite material (such as Ferroxcube 3F4) verified at 1 MHz.",
            "evidence_ids": evidence_map.get("DEAD-001", []),
            "consensus": "Measured core-loss bound in Engine 2 magnetics audit",
            "validity_bounds": "Ungapped Fair-Rite 67 RM6 geometry at 1 MHz",
        },
        {
            "card_id": "DEAD-002",
            "kind": "DEAD",
            "domain": "magnetics",
            "tags": [
                "fasthenry2",
                "filament-mesh",
                "5x5",
                "ground-plane",
                "g1",
                "skin-depth",
            ],
            "title": "Fixed 5x5 FastHenry2 mesh and 1-filament 10 um Cu G1 at 250 MHz-1 GHz",
            "summary": "Fixed 5x5 mesh overestimates Q by 17-27%; 1-filament 10 um Cu G1 adds +2.2-3.1% Q bias.",
            "measured": {
                "mesh": "5x5",
                "q_overestimate_pct_range": [17.0, 27.0],
                "g1_filaments": 1,
                "g1_thickness_um": 10.0,
                "g1_q_bias_pct_range": [2.2, 3.1],
                "freq_mhz_range": [250, 1000],
                "match_rules": [
                    {
                        "name": "fixed_5x5_mesh_hf",
                        "all": [
                            {"field": ["mesh", "filament_mesh"], "eq": "5x5"},
                            {"field": ["freq_mhz"], "gte": 250},
                        ],
                    },
                    {
                        "name": "single_filament_g1_hf",
                        "all": [
                            {"field": ["g1_filaments"], "eq": 1},
                            {"field": ["freq_mhz"], "gte": 250},
                        ],
                    },
                ],
            },
            "root_cause": "Coarse fixed discretization under-resolves skin and proximity currents at 250 MHz-1 GHz.",
            "reopen_condition": "Graded filament mesh <= 1.5 skin depths and >= 5 vertical G1 filaments verified on actual design optima.",
            "evidence_ids": evidence_map.get("DEAD-002", []),
            "consensus": "EM mesh convergence audit",
            "validity_bounds": "250 MHz-1 GHz FastHenry2 copper conductor and G1 ground-plane extraction",
        },
        {
            "card_id": "DEAD-003",
            "kind": "DEAD",
            "domain": "thermal",
            "tags": [
                "thermal-fem",
                "3d-cube",
                "temperature-clamp",
                "220c",
                "t-runaway",
            ],
            "title": "220 C temperature clamp in 3D thermal FEM",
            "summary": "Clamping temperature at 220 C masked 1,145-1,602 K thermal runaways with fake residual 0.",
            "measured": {
                "clamp_c": 220,
                "runaway_k_range": [1145, 1602],
                "reported_residual": 0.0,
                "match_rules": [
                    {
                        "name": "thermal_clamp_220c",
                        "all": [{"field": ["temp_clamp_c", "clamp_c"], "lte": 220}],
                    }
                ],
            },
            "root_cause": "Post-step clamping hides positive electro-thermal leakage feedback and fakes Newton convergence.",
            "reopen_condition": "Never reopen temperature clamping; always fail closed at T_RUNAWAY.",
            "evidence_ids": evidence_map.get("DEAD-003", []),
            "consensus": "Thermal FEM audit",
            "validity_bounds": "All 3D electro-thermal FEM solves",
        },
        {
            "card_id": "DEAD-004",
            "kind": "DEAD",
            "domain": "layout",
            "tags": ["dualgate", "55/0", "co.7", "drm-7.7", "drm-7.13", "0.28um"],
            "title": "Dualgate 55/0 on GF180 3.3 V 0.28 um FETs and <150 nm CO.7 spacing",
            "summary": "Violates GF180MCU foundry DRM 7.7 (Dualgate 55/0 on 3.3 V) and DRM 7.13 (CO.7 < 150 nm).",
            "measured": {
                "vdd_v": 3.3,
                "l_um": 0.28,
                "co7_min_nm": 150,
                "drm_rules": ["7.7", "7.13"],
                "match_rules": [
                    {
                        "name": "dualgate_3p3v",
                        "all": [
                            {"field": ["dualgate"], "eq": True},
                            {"field": ["vdd", "vdd_v"], "lte": 3.6},
                        ],
                    },
                    {
                        "name": "co7_under_150nm",
                        "all": [{"field": ["co7_nm"], "lt": 150}],
                    },
                ],
            },
            "root_cause": "Dualgate layer 55/0 is reserved for HV 5 V/6 V thick-oxide FETs; CO.7 requires >=150 nm contact-to-gate spacing.",
            "reopen_condition": "Only for 5 V/6 V HV devices with drawn L >= 0.50 um; never below 150 nm CO.7 spacing.",
            "evidence_ids": evidence_map.get("DEAD-004", []),
            "consensus": "Official GF180MCU KLayout DRC and foundry DRM 7.7 / 7.13",
            "validity_bounds": "GF180MCU 3.3 V standard-oxide layouts",
        },
        {
            "card_id": "DEAD-005",
            "kind": "DEAD",
            "domain": "reversible-logic",
            "tags": ["relu", "clamp", "xor-mask", "residual-word", "toffoli"],
            "title": "Residual-word XOR mask (x ^= y') for reversible ReLU and Clamp",
            "summary": "Incurs +119% ReLU and +81.6% Clamp energy penalty vs direct 7-Toffoli ReLU and 14-Toffoli Clamp.",
            "measured": {
                "relu_energy_penalty_pct": 119.0,
                "clamp_energy_penalty_pct": 81.6,
                "direct_relu_toffoli": 7,
                "direct_clamp_toffoli": 14,
                "match_rules": [
                    {
                        "name": "residual_xor_mask",
                        "all": [
                            {"field": ["mask_mode", "xor_mask"], "contains": "residual"}
                        ],
                    }
                ],
            },
            "root_cause": "Extra residual-word XOR toggles switch more capacitive nodes than direct (x, y) -> (x, y ^ f(x)).",
            "reopen_condition": "Downstream consumer mathematically eliminates the original input wire with lower total circuit energy.",
            "evidence_ids": evidence_map.get("DEAD-005", []),
            "consensus": "Track 1 reversible synthesis benchmark",
            "validity_bounds": "Reversible ReLU and Clamp primitives compared against direct out-of-place XOR target",
        },
        {
            "card_id": "DEAD-006",
            "kind": "DEAD",
            "domain": "simulation",
            "tags": [
                "lut",
                "cached-pulse",
                "8-row",
                "25ohm",
                "resistor-identity",
                "power-balance",
            ],
            "title": "Single-cell 8-row cached pulse LUT and 25 ohm resistor identity as multi-gate proof",
            "summary": "Cached single-cell LUTs and 25 ohm port resistor identities omit multi-gate coupling and real MOS loss.",
            "measured": {
                "lut_rows": 8,
                "port_resistor_ohm": 25.0,
                "match_rules": [
                    {
                        "name": "cached_8row_lut",
                        "all": [
                            {"field": ["lut_rows"], "eq": 8},
                            {"field": ["cached_pulse"], "eq": True},
                        ],
                    },
                    {
                        "name": "port_resistor_25ohm",
                        "all": [{"field": ["port_resistor_ohm"], "eq": 25}],
                    },
                ],
            },
            "root_cause": "Single-cell cached lookup cannot capture inter-stage charge sharing, rail droop, or actual channel energy balance.",
            "reopen_condition": "Never reopen as multi-gate hardware proof; require continuous unfolded multi-gate ngspice and independent E_supplied - E_feeder - E_mos - dE_stored balance.",
            "evidence_ids": evidence_map.get("DEAD-006", []),
            "consensus": "Hostile audit and Engine 1/3 verification gate",
            "validity_bounds": "All multi-gate adiabatic hardware claims",
        },
        {
            "card_id": "DEAD-007",
            "kind": "DEAD",
            "domain": "virtual-lab",
            "tags": ["edge-launch", "slow-ramp", "1us-edge", "5us-edge"],
            "title": "Slow edge-launch supply ramps >= 1 us on GF180 Virtual Lab autonomous twin",
            "summary": (
                "Edge-launched ramps >= 1 us fail autonomous lock: edge_1000ns_TT slips 6 times "
                "and edge_long_TT (5 us) fails with 12 slips and 23 word errors. Does not apply to oneshot launches."
            ),
            "measured": {
                "launch_mode": "edge",
                "fail_ramp_s_min": 1e-6,
                "edge_1000ns_slips": 6,
                "edge_long_5us_slips": 12,
                "edge_long_5us_word_errors": 23,
                "passing_edge_ramp_ns_max": 300,
                "match_rules": [
                    {
                        "name": "slow_edge_launch_ramp",
                        "all": [
                            {"field": ["launch", "launch_mode"], "eq": "edge"},
                            {"field": ["ramp_s"], "gte": 1e-6},
                        ],
                    }
                ],
            },
            "root_cause": "Slow VDD edge rise without oneshot kick lets the 4-phase tank slip instead of locking quadrature.",
            "reopen_condition": "Verified pre-launch phase park plus driven star circuit proven across corners in live ngspice.",
            "evidence_ids": evidence_map.get("DEAD-007", []),
            "consensus": "Engine 4 Virtual Lab transient sweep (edge launch only; oneshot excluded)",
            "validity_bounds": "GF180 autonomous twin with launch=edge and ramp_s >= 1e-6 s",
        },
        {
            "card_id": "DEAD-008",
            "kind": "DEAD",
            "domain": "layout",
            "tags": [
                "phase-balance",
                "unrotated",
                "byte-identical-gds",
                "false-asta",
                "mim-trim",
            ],
            "title": "False A-STA signoff on byte-identical GDS files and unrotated unbalanced arrays",
            "summary": (
                "False A-STA signoff on byte-identical GDS files hid unrotated single-copy "
                "phase imbalance (42% static imbalance saturating 5-bit MIM_TRIM)."
            ),
            "measured": {
                "static_imbalance_pct": 42.0,
                "mim_trim_bits": 5,
                "byte_identical_gds_signoff": True,
                "match_rules": [
                    {
                        "name": "unrotated_no_trim",
                        "all": [
                            {"field": ["rotated"], "eq": False},
                            {"field": ["mim_trim"], "eq": False},
                        ],
                    }
                ],
            },
            "root_cause": "Byte-identical GDS files produced false A-STA signoff without distinct rotated/trimmed physical phase layouts.",
            "reopen_condition": "Distinct verified phase-rotated GDS layouts with real PEX and MIM_TRIM headroom inside lock margin.",
            "evidence_ids": evidence_map.get("DEAD-008", []),
            "consensus": "A-STA signoff audit on byte-identical GDS files",
            "validity_bounds": "4-phase resonant clock arrays on GF180MCU 5LM",
        },
        {
            "card_id": "DEAD-009",
            "kind": "DEAD",
            "domain": "simulation",
            "tags": ["r4lal-2w", "reverse-spice", "uncompute", "terminal-scratch"],
            "title": "Reverse R4LAL-2W SPICE without driving terminal scratch outputs to 0",
            "summary": "Unconstrained reverse runs fail 4/8 bits and collapse to 1.47% recovery (28-111 pJ loss).",
            "measured": {
                "wrong_bits": "4/8",
                "recovery_pct": 1.47,
                "loss_pj_range": [28.0, 111.0],
                "match_rules": [
                    {
                        "name": "reverse_undriven_scratch",
                        "all": [
                            {"field": ["direction"], "eq": "reverse"},
                            {"field": ["drive_scratch_zero"], "eq": False},
                        ],
                    }
                ],
            },
            "root_cause": "Undriven terminal scratch nodes inject non-adiabatic crowbar paths during reverse clock phases.",
            "reopen_condition": "Drive all terminal scratch outputs explicitly to 0 in the reverse SPICE testbench.",
            "evidence_ids": evidence_map.get("DEAD-009", []),
            "consensus": "Engine 3 reverse ngspice verification",
            "validity_bounds": "Reverse-direction R4LAL-2W transistor decks",
        },
    ]
