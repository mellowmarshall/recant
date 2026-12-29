import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from r4lal import deck, toolchain


def vectors(kind):
    if kind == "mac":
        return [(a, b, (a + 2 * b) % 4) for a in range(4) for b in range(4)]
    return [
        (a, 0 if i % 2 == 0 else 0x5A)
        for i, a in enumerate(
            (0, 1, 2, 21, 42, 62, 63, 64, 65, 85, 126, 127, 128, 129, 192, 255)
        )
    ]


def transient(binary, pdk, circuit, folder, words):
    folder.mkdir(parents=True)
    net, *_ = deck(pdk, circuit, words)
    (folder / "dut.cir").write_text(net)
    log = folder / "ngspice.log"
    with log.open("w") as stream:
        subprocess.run(
            [binary, "-n", "-b", "dut.cir"],
            cwd=folder,
            stdout=stream,
            stderr=subprocess.STDOUT,
            check=True,
            timeout=360,
        )
    report = log.read_text().lower()
    if "aborted" in report or "error:" in report or "ngspice-45.2 done" not in report:
        raise ValueError(log)
    print(folder.parent.name, words, folder.name, flush=True)


def simulate(tools: Path, root: Path, circuits):
    binary, pdk = toolchain(tools)
    with ThreadPoolExecutor(2) as pool:
        jobs = [
            pool.submit(transient, binary, pdk, c, root / label / str(i), words)
            for i in range(16)
            for label, c in circuits.items()
            for words in [vectors(c.kind)[i]]
        ]
        for job in jobs:
            job.result()
