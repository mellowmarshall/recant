import json
from pathlib import Path

from oracle import distribution, load_oracle
from search import decode
from verify import certify


def evaluate(program_path):
    path = Path(program_path).resolve()
    program = json.loads(path.read_text())
    kind, n = program["kind"], program["n"]
    if kind not in {"mac", "relu", "clamp"} or type(n) is not int or not 2 <= n <= 8:
        raise ValueError("invalid kernel")
    genome = decode(program["best"])
    c = genome.compile(kind, n)
    certify(c, genome.rows)
    oracle = load_oracle(path.with_name("oracle.json"))
    metrics = oracle.score(c, distribution(kind, n))
    return {
        "combined_score": -metrics["J_fj"],
        **{k: v for k, v in metrics.items() if isinstance(v, (float, int))},
    }
