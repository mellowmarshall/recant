from __future__ import annotations

from typing import Any

try:
    from scripts.lab import program_dead
except ImportError:
    import program_dead


def _engine3_card(
    e3_evidence: list[str], e3_live: dict[str, Any] | None
) -> dict[str, Any]:
    live = dict(e3_live) if isinstance(e3_live, dict) else {}
    has_recovery = (
        bool(e3_evidence)
        and int(live.get("live_decks", 0) or 0) >= 1
        and live.get("min_recovery_pct") is not None
        and live.get("max_recovery_pct") is not None
    )
    if has_recovery:
        sha = str(live.get("commit", "")).strip()
        sha_note = f" (on-disk commit {sha})" if sha else ""
        decks = int(live["live_decks"])
        lo = live["min_recovery_pct"]
        hi = live["max_recovery_pct"]
        meas_part = (
            f"; measures.txt {live['measures_decks_passed']} exact-match"
            if live.get("measures_decks_passed")
            else ""
        )
        return {
            "card_id": "HYP-002",
            "kind": "HYP",
            "domain": "simulation",
            "tags": ["r4lal-2w", "adder2", "transistor-cells", "bsim4"],
            "title": f"Engine 3 GF180MCU R4LAL-2W real transistor cells{sha_note}",
            "summary": (
                f"On-disk artifacts{sha_note} measure {decks} live ngspice decks "
                f"({lo}%-{hi}% recovery{meas_part}). Held as HYP until freeze signoff "
                "artifact for the final commit is present on disk."
            ),
            "measured": live,
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": e3_evidence,
            "consensus": f"On-disk measurements attested{sha_note}; freeze artifact pending on disk",
            "validity_bounds": "GF180MCU R4LAL-2W transistor decks with driven terminal scratch zeroing in reverse",
        }
    if e3_evidence:
        return {
            "card_id": "HYP-002",
            "kind": "HYP",
            "domain": "simulation",
            "tags": ["r4lal-2w", "transistor-cells", "unmeasured"],
            "title": "Engine 3 GF180MCU R4LAL-2W real transistor cells (no recovery measurements)",
            "summary": "Engine 3 local files found without parsed recovery measurements.",
            "measured": live,
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": e3_evidence,
            "consensus": "No parsed recovery measurements on disk",
            "validity_bounds": "Requires parsed ngspice recovery measurements before promotion",
        }
    return {
        "card_id": "HYP-002",
        "kind": "HYP",
        "domain": "simulation",
        "tags": ["r4lal-2w", "transistor-cells", "no-local-artifacts"],
        "title": "Engine 3 GF180MCU R4LAL-2W real transistor cells (no local artifacts)",
        "summary": "Engine 3 GF180MCU R4LAL-2W transistor verification: no local artifacts collected on this host.",
        "measured": {},
        "root_cause": "",
        "reopen_condition": "",
        "evidence_ids": [],
        "consensus": "No local artifacts collected",
        "validity_bounds": "Requires on-disk ngspice measures and recovery evidence before promotion",
    }


def build_program_cards(
    evidence_map: dict[str, list[str]],
    live_metrics: dict[str, Any] | None = None,
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    live = live_metrics or {}
    e1_measured: dict[str, Any] = {
        "commit": "a0c67a35",
        "branch": "feat/fast-resonant-pss-sim",
        "linux_warm_50k_speedup": 5.585,
        "m5_warm_50k_speedup": 6.267,
        "core_err_50k_pct": 0.0064,
        "linux_mac_row_warm_speedup_range": [3.388, 3.67],
        "linux_mac_row_cold_speedup_range": [1.471, 1.65],
        "m5_mac_row_warm_speedup": 2.827,
        "m5_mac_row_cold_speedup": 1.186,
        "mac_row_core_err_pct": 0.239,
        "mac_row_err_mv": 0.81,
        "bit_errors": 0,
        "lut_fault_injections_caught": "12/12",
    }
    if isinstance(live.get("e1"), dict):
        e1_measured.update(live["e1"])

    e3_evidence = evidence_map.get("ENGINE-3", [])
    e3_card = _engine3_card(e3_evidence, live.get("e3"))
    e3_id = e3_card["card_id"]

    cards: list[dict[str, Any]] = [
        {
            "card_id": "WIN-001",
            "kind": "WIN",
            "domain": "simulation",
            "tags": ["pss", "resonant", "50k", "mac-row", "freeze-cleared"],
            "title": "Sim Engine 1 fast resonant PSS solver passes triple-family consensus",
            "summary": (
                "5.585x Linux and 6.267x M5 warm grouped 50k speedup (+0.0064% core error); "
                "extracted 3-PE MAC row hits 3.388-3.67x warm / 1.471-1.65x cold on Linux "
                "and 2.827x warm / 1.186x cold on M5 (+0.239% core error, 0.81 mV); "
                "0 bit errors; 12/12 LUT fault injections caught."
            ),
            "measured": e1_measured,
            "root_cause": "Grouped periodic steady-state solver matches ngspice 45.2 KLU with independent ledger closure.",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("WIN-001", []),
            "consensus": "Freeze-cleared triple-family: Astra + Neon CONCUR_WITH_MINOR, Opus 5.6 PASS_WITH_MINOR (0 P0 / 0 P1)",
            "validity_bounds": "gf180 and asap7 resonant PSS orbits verified against ngspice 45.2 KLU; commit a0c67a35",
        },
        e3_card,
        *program_dead.dead_cards(evidence_map),
        {
            "card_id": "HYP-001",
            "kind": "HYP",
            "domain": "layout",
            "tags": [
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
            "evidence_ids": evidence_map.get("HYP-001", []),
            "consensus": "Open hypothesis (unreviewed)",
            "validity_bounds": "Multi-phase resonant arrays requiring tight post-PEX phase capacitance balance",
        },
        {
            "card_id": "HYP-003",
            "kind": "HYP",
            "domain": "magnetics",
            "tags": ["ferroxcube-3f4", "htree", "shielding", "glass", "round3-rebuild"],
            "title": "Engine 2 magnetics and Ferroxcube 3F4 validation (Round-3 rebuild in flight)",
            "summary": (
                "Opus R2 BLOCK with Round-3 rebuild in flight (not yet freeze-cleared). "
                "Interim figures: Ferroxcube 3F4 RM6S/I 0.20% and RM8/I 0.26%, 16.53x H-tree shielding gain, "
                "Q_glass=55.06 vs Q_si=6.52 at 500 MHz, 213.9/374.1/680.8 uH GF180 coil band (Q<500, SRF>=4.20 MHz)."
            ),
            "measured": {
                "review_state": "Opus R2 BLOCK; Round-3 rebuild in flight",
                "rm6s_i_err_pct": 0.20,
                "rm8_i_err_pct": 0.26,
                "htree_shielding_gain_x": 16.53,
                "q_glass_500mhz": 55.06,
                "q_si_500mhz": 6.52,
                "gf180_coil_band_uh": [213.9, 374.1, 680.8],
                "q_upper_bound": 500,
                "srf_min_mhz": 4.20,
            },
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-003", []),
            "consensus": "Blocked at Opus R2 (Round-3 rebuild in flight)",
            "validity_bounds": "Pending Round-3 resolution; 3F4 ferrite at 1 MHz band and glass vs Si at 500 MHz",
        },
        {
            "card_id": "HYP-004",
            "kind": "HYP",
            "domain": "virtual-lab",
            "tags": ["dir-crossbar", "calibration", "unreviewed", "running"],
            "title": "Engine 4 Virtual Lab digital twin (running, unreviewed)",
            "summary": (
                "Running and unreviewed (not freeze-cleared). Edge-launch 20-300 ns ramps and all 6 calibrations "
                "(including 3 DIR crossbar calibrations) pass; cal_std_SS measures 311.675 fJ/MAC core-port energy "
                "(ports_core_fJ, within -4% of Track 8A) vs 557.62 fJ/MAC total battery energy (E_bat_fJ). "
                "Autonomous dir_SS currently fails (5 slips, 3 word errors)."
            ),
            "measured": {
                "review_state": "Running, unreviewed",
                "passing_edge_ramp_ns_range": [20, 300],
                "calibrations_passed": "6/6",
                "dir_crossbar_cal_passed": "3/3",
                "cal_std_ss_ports_core_fj": 311.675,
                "cal_std_ss_battery_fj": 557.623,
                "track8a_core_port_delta_pct": -4.0,
                "dir_ss_status": "FAIL (5 slips, 3 word errors)",
            },
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-004", []),
            "consensus": "Running, unreviewed",
            "validity_bounds": "Edge launch 20-300 ns passes; oneshot 5 us passes baseline; autonomous dir_SS fails",
        },
        {
            "card_id": "HYP-005",
            "kind": "HYP",
            "domain": "reversible-logic",
            "tags": ["route-b", "cuccaro", "relu", "clamp", "discovery", "in-review"],
            "title": "Track 1 Route B gate-level discovery (31a459db, Round-2 Neon + Opus review)",
            "summary": (
                "Commit 31a459db in Round-2 Neon + Opus review (not yet freeze-cleared). "
                "Tests open-ended reversible synthesis against 253-gate Cuccaro 8-bit MAC, "
                "7-Toffoli ReLU, and 14-Toffoli Clamp baselines."
            ),
            "measured": {
                "commit": "31a459db",
                "review_state": "Round-2 Neon + Opus review",
                "cuccaro_8bit_mac_gates": 253,
                "relu_toffoli": 7,
                "clamp_toffoli": 14,
            },
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-005", []),
            "consensus": "In Round-2 Neon + Opus review",
            "validity_bounds": "Gate-level reversible netlists evaluated on real transistor energy models",
        },
        {
            "card_id": "HYP-006",
            "kind": "HYP",
            "domain": "reversible-logic",
            "tags": ["finite-tile", "polynomial-packing", "photonic", "multiplier"],
            "title": "Track 3 finite-tile (4x4, 8x8) low-condition-number polynomial packings",
            "summary": "Evaluate 4x4 and 8x8 finite-tile low-condition-number polynomial packings for photonic and reversible multipliers.",
            "measured": {"tile_sizes": ["4x4", "8x8"]},
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-006", []),
            "consensus": "Open hypothesis (unreviewed)",
            "validity_bounds": "Finite 4x4 and 8x8 multiplier tiles with bounded numerical condition number",
        },
        {
            "card_id": "HYP-007",
            "kind": "HYP",
            "domain": "layout",
            "tags": ["klayout", "r4lal-2w", "rust", "physical-layout"],
            "title": "KLayout-verified GF180 R4LAL-2W Rust physical layout port",
            "summary": "Port verified GF180 R4LAL-2W cells to Rust layout generation with official KLayout DRC and LVS signoff.",
            "measured": {},
            "root_cause": "",
            "reopen_condition": "",
            "evidence_ids": evidence_map.get("HYP-007", []),
            "consensus": "Follow-up PR after Engine 3 Option A",
            "validity_bounds": "GF180MCU 5LM 9K/11K under unmodified official KLayout DRC and LVS",
        },
    ]

    edges: list[dict[str, Any]] = [
        {
            "src_id": "DEAD-005",
            "dst_id": "HYP-005",
            "relation": "FEEDS_INTO",
            "notes": "Rejects residual XOR mask in Track 1 Route B discovery",
        },
        {
            "src_id": "DEAD-008",
            "dst_id": "HYP-001",
            "relation": "FEEDS_INTO",
            "notes": "False A-STA signoff and 42% static imbalance motivate QP cap equalization",
        },
        {
            "src_id": e3_id,
            "dst_id": "HYP-007",
            "relation": "FEEDS_INTO",
            "notes": "Engine 3 R4LAL-2W transistor cells feed Rust KLayout layout port",
        },
        {
            "src_id": "DEAD-004",
            "dst_id": "HYP-007",
            "relation": "FEEDS_INTO",
            "notes": "GF180 DRM 7.7 and CO.7 rules constrain KLayout port",
        },
    ]
    for card in cards:
        cid = card["card_id"]
        if card["kind"] == "WIN":
            for eid in card["evidence_ids"]:
                edges.append(
                    {
                        "src_id": cid,
                        "dst_id": eid,
                        "relation": "VERIFIED_BY",
                        "notes": "Freeze-cleared artifact evidence",
                    }
                )
        elif card["kind"] == "DEAD":
            for eid in card["evidence_ids"]:
                edges.append(
                    {
                        "src_id": cid,
                        "dst_id": eid,
                        "relation": "REFUTED_BY",
                        "notes": "Observed failure evidence",
                    }
                )
        else:
            for eid in card["evidence_ids"]:
                edges.append(
                    {
                        "src_id": eid,
                        "dst_id": cid,
                        "relation": "FEEDS_INTO",
                        "notes": "Live evidence feeding open hypothesis",
                    }
                )
    return cards, edges
