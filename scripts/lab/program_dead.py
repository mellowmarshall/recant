from __future__ import annotations

import json
from pathlib import Path
from typing import Any

CATALOG = Path(__file__).resolve().parents[2] / "crates" / "recant-lab" / "catalog"


def dead_cards(evidence_map: dict[str, list[str]]) -> list[dict[str, Any]]:
    cards = json.loads((CATALOG / "dead.json").read_text(encoding="utf-8"))
    for card in cards:
        card["evidence_ids"] = evidence_map.get(card["card_id"], [])
    return cards
