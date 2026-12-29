from __future__ import annotations

import json
from typing import Any

try:
    from scripts.lab import program_dead
except ImportError:
    import program_dead


def load_program() -> dict[str, Any]:
    return json.loads((program_dead.CATALOG / "program.json").read_text(encoding="utf-8"))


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
    program = load_program()
    win, *hypotheses = program["cards"]
    if isinstance(live.get("e1"), dict):
        win["measured"].update(live["e1"])
    for card in program["cards"]:
        card["evidence_ids"] = evidence_map.get(card["card_id"], [])
    cards = [
        win,
        _engine3_card(evidence_map.get("ENGINE-3", []), live.get("e3")),
        *program_dead.dead_cards(evidence_map),
        *hypotheses,
    ]
    edges = program["edges"]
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
