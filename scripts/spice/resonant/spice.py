import hashlib
import os
import re
import subprocess
import tempfile
from pathlib import Path

import numpy as np


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class Spice:
    def __init__(self, root, process, corner="TT"):
        self.root = Path(root).resolve()
        if any(c.isspace() for c in str(self.root)):
            raise ValueError("SPICE workspace path must be free of whitespace")
        self.process = process
        self.corner = corner
        section, self.temp = {
            "TT": ("typical", 27),
            "SS": ("ss", -40),
            "FF": ("ff", 125),
        }[corner]
        if process != "gf180" and corner != "TT":
            raise ValueError("non-typical tables require GF180")
        self.binary = self.root / "ngspice"
        version = subprocess.check_output([self.binary, "--version"], text=True)
        if "ngspice-45.2 " not in version:
            raise ValueError("requires ngspice 45.2")
        if process == "gf180":
            pins = {
                "design.ngspice": "8d9721a5bf8f079d3fddbd03339af9a0c84d4feb06db8e06465fbd02c7500508",
                "sm141064.ngspice": "73fc67d38747d95ce03f3c2ba5f0a25c98f56a293363a9df4c971a3a28a3dcda",
            }
            self.header = f""".include {self.root}/design.ngspice
.param sw_stat_global=0 sw_stat_mismatch=0
.lib {self.root}/sm141064.ngspice {section}"""
            self.init = ""
        elif process == "asap7":
            pins = {
                "asap7_tt_osdi.lib": "7ab775f2f3ad75cca3b2a70e2e44f3c29d85b239ed602175cbe6652e6d6fb70d",
                "bsimcmg.osdi": "ff11b553b291fa4e2483dd3adaa559b54daf70451d3afeb4f6effbfad77db527",
            }
            self.header = f".include {self.root}/asap7_tt_osdi.lib"
            self.init = f"pre_osdi {self.root}/bsimcmg.osdi"
        else:
            raise ValueError(process)
        for file, expected in pins.items():
            if digest(self.root / file) != expected:
                raise ValueError(f"model checksum mismatch for {file}")

    def run(self, circuit, actions, temp=None):
        deck = f"""* resonant {self.process}
{self.header}
.temp {self.temp if temp is None else temp}
.option klu method=trap maxord=2 gmin=1e-14 reltol=8e-5 abstol=1e-13
{circuit}
.control
{self.init}
set noaskquit
set num_threads=1
set filetype=binary
{actions}
quit
.endc
.end
"""
        with tempfile.TemporaryDirectory(dir=self.root) as directory:
            path = Path(directory)
            (path / "run.cir").write_text(deck)
            result = subprocess.run(
                [self.binary, "-n", "-b", "run.cir"],
                cwd=path,
                timeout=1800,
                env=dict(os.environ, OMP_NUM_THREADS="1", OMP_THREAD_LIMIT="1"),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
            )
            if (
                result.returncode
                or not (path / "out.raw").exists()
                or re.search(
                    r"(?i)error:|aborted|singular matrix|no such vector|failed|too small",
                    result.stdout,
                )
            ):
                raise RuntimeError(result.stdout[-1800:])
            return list(plots((path / "out.raw").read_bytes()))


def plots(raw):
    offset = 0
    while offset < len(raw):
        end = raw.index(b"Binary:\n", offset)
        header = raw[offset:end].decode()
        if "Flags: real" not in header:
            raise ValueError("expected real binary output")
        count = int(re.search(r"No. Points:\s*(\d+)", header)[1])
        names = [
            line.split()[1].lower()
            for line in header.split("Variables:\n")[-1].splitlines()
        ]
        if not count or not names or len(set(names)) != len(names):
            raise ValueError("missing or ambiguous SPICE vector")
        size = count * len(names)
        data = np.frombuffer(raw, np.float64, size, end + 8).reshape(count, len(names))
        if not np.isfinite(data).all():
            raise ValueError("nonfinite SPICE data")
        yield dict(zip(names, data.T))
        offset = end + 8 + size * 8
