import json
import sqlite3
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3]))
from scripts.lab import retry, schema


def screen(database, params):
    uri = database.resolve(strict=True).as_uri() + "?mode=ro"
    with sqlite3.connect(uri, uri=True) as db:
        rules = {
            card: json.loads(measured)
            for card, measured in db.execute(
                "SELECT card_id,measured_json FROM cards WHERE kind='DEAD'"
            )
        }
        if "DEAD-S09" not in rules:
            raise ValueError("missing DEAD-S09 in lab database")
        failed = {
            key
            for key, verdict in db.execute("SELECT params_hash,verdict FROM runs")
            if verdict in schema.FAILED_VERDICTS
        }
    active = [rule for rule in rules.values() if rule.get("match_rules")]
    for candidate in params:
        blocked = candidate["trough_mv"] <= -150 and not candidate["shifted"]
        for corner, temp in (("TT", 27), ("SS", -40), ("FF", 125)):
            fields = schema.normalize_params(
                dict(candidate, corner=corner, temp_c=temp, pdk="gf180")
            )
            if schema.compute_params_hash(fields) in failed or any(
                retry._match_rules(fields, rule) for rule in active
            ):
                blocked = True
                break
        print(int(blocked))


if __name__ == "__main__":
    screen(Path(sys.argv[1]), json.load(sys.stdin))
