use super::Kernel;
use super::js_layout::{records, validation};
use super::js_values::{load, store};

pub(super) fn language(lang: &str) -> bool {
    matches!(lang, "ts" | "typescript" | "js" | "javascript")
}

pub(super) fn annotation(ts: bool, ty: &str) -> String {
    if ts { format!(": {ty}") } else { String::new() }
}

pub(super) fn generate(k: &Kernel, ts: bool) -> String {
    let mut out = format!(
        "export const RecantStop = Object.freeze({{ Ok: 0, SAssert: 1, SMem: 2, SHorizon: 3, SParked: 4, SNull: 5, SCheck: 6 }}{});\n",
        if ts { " as const" } else { "" }
    );
    if ts {
        out += "export type RecantStopCode = (typeof RecantStop)[keyof typeof RecantStop];\n";
    }
    out += "export class RecantError extends Error {\n";
    if ts {
        out += "readonly stop: RecantStopCode;\n";
    }
    out += &format!(
        "constructor(stop{}) {{\nsuper(['Ok: success', 'SAssert: assertion failed', 'SMem: invalid array length or address', 'SHorizon: irreversible horizon', 'SParked: invalid parked value', 'SNull: expected zero', 'SCheck: invalid state'][stop]);\nthis.name = \"RecantError\";\nthis.stop = stop;\n}}\n}}\n",
        annotation(ts, "RecantStopCode")
    );
    out += &records(k, ts);
    out += &super::js_layout::runtime(ts);
    out += &super::js_expr::runtime(ts);
    for (id, p) in &k.funcs {
        out += &super::js_proc::procedure(*id, p, k, ts);
    }
    for (direction, id) in [("forward", k.entry), ("backward", k.entry + 1)] {
        out += &format!(
            "export function {}_{direction}(state{}){} {{\n",
            k.prefix,
            annotation(ts, &k.state()),
            annotation(ts, "void")
        );
        out += &validation(&k.layout.globals, "state", k, 0);
        out += &format!(
            "recant_array(state.recant_slots, {}, 2);\nfor (const item of state.recant_slots) recant_number(item, 0, 4294967295);\nrecant_array(state.recant_flags, {}, 6);\nfor (const flag of state.recant_flags) recant_number(flag, 0, 2);\n",
            k.slots.max(1),
            k.words.len().max(1)
        );
        for (bank, cells) in [("w", &k.words), ("m", &k.memory)] {
            out += &format!("const {bank} = new Uint32Array({});\n", cells.len());
            for (i, cell) in cells.iter().enumerate() {
                out += &format!("{bank}[{i}] = {};\n", load(cell));
            }
        }
        out += &format!(
            "const g = new Uint32Array(state.recant_flags);\nconst status = recant_p{id}(w, g, m);\nif (status !== 0) throw new RecantError(status);\n"
        );
        for (bank, cells) in [("w", &k.words), ("m", &k.memory)] {
            for (i, cell) in cells.iter().enumerate() {
                out += &store(cell, bank, i, k);
            }
        }
        out += "state.recant_flags = Array.from(g);\n}\n";
    }
    out
}
