from __future__ import annotations

from typing import Any

try:
    from scripts.lab import program_dead
except ImportError:
    import program_dead


def build_program_cards(
    evidence_map: dict[str, list[str]],
    e1_metrics: dict[str, Any] | None = None,
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    e1_measured: dict[str, Any] = {
        "commit": "a0c67a35",
        "branch": "feat/fast-resonant-pss-sim",
        "linux_warm_50k_speedup": 5.59,
        "m5_warm_50k_speedup": 6.27,
        "core_err_50k_pct": 0.006,
        "mac_row_warm_speedup_range": [3.39, 3.67],
        "mac_row_cold_speedup_range": [1.47, 1.65],
        "mac_row_core_err_pct": 0.239,
        "mac_row_err_mv": 0.81,
        "bit_errors": 0,
        "lut_fault_injections_caught": "12/12",
    }
    if e1_metrics:
        e1_measured.update(e1_metrics)

    cards: list[dict[str, Any]] = [
        {
            "card_id": "WIN-001",
            "kind": "WIN",
            "domain": "simulation",
            "tags": ["engine1", "pss", "resonant", "gf180", "asap7", "50k", "mac-row"],
            "title": "Sim Engine 1 fast resonant PSS solver passes triple-family consensus",
            "summary": (
                "5.59x Linux and 6.27x M5 warm grouped 50k speedup (+0.006% core error); "
                "3.39-3.67x warm and 1.47-1.65x cold extracted 3-PE MAC row (+0.239% core error, 0.81 mV); "
                "0 bit errors; 12/12 LUT fault injections caught."
            ),
            "measured": e1_measured,
            "root_cause": "Grouped periodic steady-state solver matches ngspice 45.2 KLU with independent ledger closure.",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("WIN-001", []),
            "consensus": "Triple-family: Astra + Neon CONCUR_WITH_MINOR, Opus 5.6 PASS_WITH_MINOR (0 P0 / 0 P1)",
            "validity_bounds": "gf180 and asap7 resonant PSS orbits verified against ngspice 45.2 KLU; commit a0c67a35",
        },
        {
            "card_id": "WIN-002",
            "kind": "WIN",
            "domain": "simulation",
            "tags": [
                "engine3",
                "gf180",
                "r4lal-2w",
                "ngspice",
                "adder2",
                "transistor-cells",
            ],
            "title": "Engine 3 GF180MCU R4LAL-2W real transistor cells verified fwd and rev",
            "summary": (
                "34/34 forward and reverse truth tables pass with zero ideal switches; "
                "adder2 288-FET achieves 91.62% fwd and 90.52% rev energy recovery across "
                "148 Opus and 104 Astra live ngspice 45.2 decks."
            ),
            "measured": {
                "truth_tables_passed": "34/34",
                "adder2_fets": 288,
                "adder2_fwd_recovery_pct": 91.62,
                "adder2_rev_recovery_pct": 90.52,
                "ideal_switches": 0,
                "opus_ngspice_decks": 148,
                "astra_ngspice_decks": 104,
            },
            "root_cause": "Full BSIM4 GF180MCU transistor decks with explicit reverse scratch zeroing.",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("WIN-002", []),
            "consensus": "Opus (148 decks) + Astra (104 decks) live ngspice 45.2 verification",
            "validity_bounds": "GF180MCU R4LAL-2W transistor decks with driven terminal scratch zeroing in reverse",
        },
        {
            "card_id": "WIN-003",
            "kind": "WIN",
            "domain": "magnetics",
            "tags": [
                "engine2",
                "ferroxcube-3f4",
                "htree",
                "shielding",
                "coil",
                "gf180",
                "glass",
            ],
            "title": "Engine 2 Ferroxcube 3F4 coil validation, H-tree shielding, and GF180 coil band",
            "summary": (
                "Published Ferroxcube 3F4 validation hits 0.20% (RM6S/I) and 0.26% (RM8/I); "
                "16.53x fixed-pitch H-tree shielding gain; Q_glass=55.06 vs Q_si=6.52 at 500 MHz; "
                "213.9/374.1/680.8 uH GF180 coil band keeps Q<500 and SRF>=4.20 MHz."
            ),
            "measured": {
                "rm6s_i_err_pct": 0.20,
                "rm8_i_err_pct": 0.26,
                "htree_shielding_gain_x": 16.53,
                "q_glass_500mhz": 55.06,
                "q_si_500mhz": 6.52,
                "gf180_coil_band_uh": [213.9, 374.1, 680.8],
                "q_upper_bound": 500,
                "srf_min_mhz": 4.20,
            },
            "root_cause": "Calibrated ferrite core loss and graded skin-depth EM extraction match published benchmarks.",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("WIN-003", []),
            "consensus": "Published Ferroxcube 3F4 data + FastHenry2/EM extraction verification",
            "validity_bounds": "3F4 ferrite RM6S/I and RM8/I at 1 MHz band; glass vs silicon at 500 MHz",
        },
        {
            "card_id": "WIN-004",
            "kind": "WIN",
            "domain": "virtual-lab",
            "tags": [
                "engine4",
                "virtual-lab",
                "gf180",
                "startup",
                "dir-crossbar",
                "calibration",
            ],
            "title": "Engine 4 Virtual Lab digital twin passes fast ramps and all 6 calibrations",
            "summary": (
                "20-300 ns supply ramps pass autonomous startup; all 6 calibrations including "
                "3 DIR crossbar runs pass; SS energy 311.7 fJ/MAC matches within -4% of Track 8A."
            ),
            "measured": {
                "passing_ramp_ns_range": [20, 300],
                "calibrations_passed": "6/6",
                "dir_crossbar_passed": "3/3",
                "ss_fj_per_mac": 311.7,
                "track8a_delta_pct": -4.0,
            },
            "root_cause": "Board-plus-package transient twin captures launch pulse, ESD, rail bounce, and steady-state energy.",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("WIN-004", []),
            "consensus": "Live ngspice 45.2 transient suite across TT/SS/FF corners",
            "validity_bounds": "Supply ramp 20-300 ns on GF180 autonomous twin with launch fix enabled",
        },
        *program_dead.dead_cards(evidence_map),
        {
            "card_id": "HYP-001",
            "kind": "HYP",
            "domain": "reversible-logic",
            "tags": [
                "track1",
                "route-b",
                "cuccaro",
                "mac",
                "relu",
                "clamp",
                "discovery",
            ],
            "title": "Track 1 Route B open-ended gate-level discovery vs strong baselines",
            "summary": "Test whether open-ended reversible synthesis beats 253-gate Cuccaro 8-bit MAC, 7-Toffoli ReLU, and 14-Toffoli Clamp.",
            "measured": {
                "cuccaro_8bit_mac_gates": 253,
                "relu_toffoli": 7,
                "clamp_toffoli": 14,
            },
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-001", []),
            "consensus": "Open hypothesis",
            "validity_bounds": "Gate-level reversible netlists evaluated on real transistor energy models",
        },
        {
            "card_id": "HYP-002",
            "kind": "HYP",
            "domain": "layout",
            "tags": [
                "track2",
                "etg",
                "atg",
                "floorplanning",
                "hypergraph",
                "qp",
                "phase-balance",
            ],
            "title": "Track 2 ETG/ATG k-way convex-hull floorplanning and QP cap equalization",
            "summary": "Combine k-way convex-hull perimeter floorplanning with strongly polynomial QP capacitance equalization.",
            "measured": {},
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-002", []),
            "consensus": "Open hypothesis",
            "validity_bounds": "Multi-phase resonant arrays requiring tight post-PEX phase capacitance balance",
        },
        {
            "card_id": "HYP-003",
            "kind": "HYP",
            "domain": "reversible-logic",
            "tags": [
                "track3",
                "finite-tile",
                "polynomial-packing",
                "photonic",
                "multiplier",
            ],
            "title": "Track 3 finite-tile (4x4, 8x8) low-condition-number polynomial packings",
            "summary": "Evaluate 4x4 and 8x8 finite-tile low-condition-number polynomial packings for photonic and reversible multipliers.",
            "measured": {"tile_sizes": ["4x4", "8x8"]},
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-003", []),
            "consensus": "Open hypothesis",
            "validity_bounds": "Finite 4x4 and 8x8 multiplier tiles with bounded numerical condition number",
        },
        {
            "card_id": "HYP-004",
            "kind": "HYP",
            "domain": "layout",
            "tags": [
                "klayout",
                "gf180",
                "r4lal-2w",
                "rust",
                "physical-layout",
                "engine3",
            ],
            "title": "KLayout-verified GF180 R4LAL-2W Rust physical layout port",
            "summary": "Port verified GF180 R4LAL-2W cells to Rust layout generation with official KLayout DRC and LVS signoff.",
            "measured": {},
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-004", []),
            "consensus": "Follow-up PR after Engine 3 Option A",
            "validity_bounds": "GF180MCU 5LM 9K/11K under unmodified official KLayout DRC and LVS",
        },
    ]

    edges: list[dict[str, Any]] = [
        {
            "src_id": "DEAD-005",
            "dst_id": "HYP-001",
            "relation": "FEEDS_INTO",
            "notes": "Rejects residual XOR mask in Track 1 discovery",
        },
        {
            "src_id": "DEAD-008",
            "dst_id": "HYP-002",
            "relation": "FEEDS_INTO",
            "notes": "42% static imbalance motivates QP cap equalization",
        },
        {
            "src_id": "WIN-002",
            "dst_id": "HYP-004",
            "relation": "FEEDS_INTO",
            "notes": "Verified R4LAL-2W transistor cells feed Rust layout port",
        },
        {
            "src_id": "DEAD-004",
            "dst_id": "HYP-004",
            "relation": "FEEDS_INTO",
            "notes": "GF180 DRM 7.7 and CO.7 rules constrain KLayout port",
        },
    ]
    for card in cards:
        cid = card["card_id"]
        rel = "REFUTED_BY" if card["kind"] == "DEAD" else "VERIFIED_BY"
        for eid in card["evidence_ids"]:
            edges.append(
                {
                    "src_id": cid,
                    "dst_id": eid,
                    "relation": rel,
                    "notes": "Ingested artifact evidence",
                }
            )
    return cards, edges
