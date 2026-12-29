from pathlib import Path
import re
import shutil
import subprocess

from circuit import index, primitives
from search import decode


def literal(pin):
    return f"{index(pin)} {str(pin < 0).lower()}"


def gate(g):
    controls = " ".join(map(literal, g.pins[:-1]))
    return f".{g.op} {controls} {g.pins[-1]}"


def source(result, which):
    genome = decode(result[which])
    kind, n = result["kind"], result["n"]
    c = genome.compile(kind, n)
    tag = f"{kind}{n}{which}"
    spare = c.wires - c.inputs
    prefix = f"0#{spare} ++ " if spare else ""
    mac = kind == "mac"

    def state(value):
        return f"({prefix}({value}) ++ y ++ x)" if mac else f"({prefix}({value}) ++ x)"

    lines = [
        "import Reversible",
        "open Reversible",
        "set_option maxRecDepth 10000",
        "set_option maxHeartbeats 8000000",
        "",
    ]
    args = f"(x y{' a' if mac else ''} : BitVec {n})"
    names = []
    for j, row in enumerate(genome.rows):
        name = f"{tag}r{j}"
        names.append(name)
        ops = primitives(row)
        gates = ",\n  ".join(map(gate, ops))
        lines.extend([f"def {name} : List Gate := [", f"  {gates}]", ""])
        if mac:
            before = state("a")
            after = state(f"a + (if y.getLsbD {j} then x <<< {j} else 0#{n})")
        else:
            before = state("y")
            positive = (
                "x"
                if kind == "relu"
                else f"(if x.getLsbD {n - 2} then {2 ** (n - 2) - 1}#{n} else x)"
            )
            spec = f"(if x.getLsbD {n - 1} then 0#{n} else {positive})"
            lines.extend(
                [
                    f"theorem {tag}_spec : ∀ x : BitVec {n}, {kind} x = {spec} := by",
                    "  decide +kernel",
                    "",
                ]
            )
            after = state(f"y ^^^ {spec}")
        defs = [name, "evalCircuit", "evalGate"]
        defs.extend(op for op in ("cx", "ccx") if any(g.op.lower() == op for g in ops))
        lines.extend(
            [
                f"theorem {name}_eval {args} :",
                f"    evalCircuit {name} {before} = {after} := by",
                f"  simp only [{', '.join(defs)}]",
                "  circuit_bits",
                "",
            ]
        )
    if mac:
        pieces = " +\n      ".join(
            f"(if y.getLsbD {i} then BitVec.twoPow {n} {i} else 0#{n})"
            for i in range(n)
        )
        lines.extend(
            [
                f"theorem {tag}_bits : ∀ y : BitVec {n}, y =\n      {pieces} := by",
                "  decide +kernel",
                "",
                f"theorem {tag}_product (x y : BitVec {n}) :",
                f"    x * y = x * ({pieces}) := by",
                f"  exact congrArg (fun v => x * v) ({tag}_bits y)",
                "",
            ]
        )
    output = state("a + x * y" if mac else f"y ^^^ {kind} x")
    lines.extend(
        [
            f"def {tag} := " + " ++ ".join(names),
            f"theorem {tag}_clean {args} :",
            f"    Clean {tag} {before} {output} := by",
            "  apply clean_of_eval",
        ]
    )
    if mac:
        lines.extend(
            [
                f"  rw [{tag}_product]",
                f"  simp only [{tag}, Reversible.append,",
                "    " + ", ".join(name + "_eval" for name in names) + ",",
                "    BitVec.mul_add, selectedProduct, BitVec.add_assoc]",
            ]
        )
    else:
        lines.extend([f"  rw [{tag}_spec]", f"  exact {names[0]}_eval x y"])
    lines.extend(["", f"#print axioms {tag}_clean", ""])
    return "\n".join(lines)


def build(directory, results):
    directory.mkdir(parents=True)
    src = Path(__file__).resolve().parents[2] / "formal/reversible_discovery"
    for name in (
        "Reversible.lean",
        "Transformer.lean",
        "lean-toolchain",
        "lakefile.toml",
    ):
        shutil.copyfile(src / name, directory / name)
    modules = []
    for result in results:
        for which in result["designs"]:
            tag = f"{result['kind']}{result['n']}{which}"
            (directory / (tag + ".lean")).write_text(source(result, which))
            modules.append(tag)
    with (directory / "lakefile.toml").open("a") as f:
        for tag in modules:
            f.write(f'\n[[lean_lib]]\nname = "{tag}"\n')
    reports = {}
    for tag in modules:
        job = subprocess.run(
            ["lake", "build", tag],
            cwd=directory,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
        (directory / (tag + ".log")).write_text(job.stdout)
        job.check_returncode()
        check = re.search(rf"'{tag}_clean' depends on axioms: \[([^\]]*)\]", job.stdout)
        if not check or set(check[1].split(", ")) - {
            "propext",
            "Classical.choice",
            "Quot.sound",
        }:
            raise ValueError(tag)
        reports[tag] = check[1]
        print(tag, reports[tag], flush=True)
    return reports
