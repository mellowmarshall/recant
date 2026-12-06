use super::Kernel;
use super::python_expr::runtime;
use super::python_layout::{load, records, store, validate};
use super::python_proc::{indent, procedure};

pub(super) fn generate(k: &Kernel) -> String {
    let mut out = String::from(
        "from __future__ import annotations\nfrom dataclasses import dataclass as _recant_dataclass, field as _recant_field\nfrom enum import IntEnum as _recant_IntEnum\n\nclass RecantStop(_recant_IntEnum):\n    SAssert = 1\n    SMem = 2\n    SHorizon = 3\n    SParked = 4\n    SNull = 5\n    SCheck = 6\n\nclass RecantError(Exception):\n    def __init__(self, stop: RecantStop):\n        self.stop = stop\n        super().__init__(stop.name)\n",
    );
    out += &records(k);
    out += runtime();
    for (id, p) in &k.funcs {
        out += &procedure(*id, p, k);
    }
    for (direction, id) in [("forward", k.entry), ("backward", k.entry + 1)] {
        out += &format!(
            "\ndef {}_{direction}(state: {}) -> None:\n",
            k.prefix,
            k.state()
        );
        let mut body = validate(&k.layout.globals, "state", k, 0);
        body += &format!(
            "_recant_length(state.recant_slots, {})\n_recant_length(state.recant_flags, {})\n",
            k.slots.max(1),
            k.words.len().max(1)
        );
        let words = k.words.iter().map(load).collect::<Vec<_>>().join(", ");
        let memory = k.memory.iter().map(load).collect::<Vec<_>>().join(", ");
        body += &format!(
            "w = [{words}]\nm = [{memory}]\ng = list(state.recant_flags)\nif any(f not in (0, 1, 2) for f in g):\n    raise RecantError(RecantStop.SCheck)\nrc = {}(w, g, m)\nif rc != 0:\n    raise RecantError(RecantStop(rc))\n",
            k.function(id)
        );
        for (i, cell) in k.words.iter().enumerate() {
            body += &store(cell, "w", i, k);
        }
        for (i, cell) in k.memory.iter().enumerate() {
            body += &store(cell, "m", i, k);
        }
        body += "state.recant_flags = g\n";
        out += &indent(&body, 1);
    }
    out
}
