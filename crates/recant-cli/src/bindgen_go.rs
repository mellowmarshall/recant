use super::Kernel;
use super::go_expr::runtime;
use super::go_layout::{load, records, store};
use super::go_proc::procedure;

pub(super) fn generate(k: &Kernel) -> String {
    let mut out = format!("package {}\n\ntype Stop int\n\nconst (\n", k.prefix);
    for (code, label) in [
        "Ok", "SAssert", "SMem", "SHorizon", "SParked", "SNull", "SCheck",
    ]
    .iter()
    .enumerate()
    {
        out += &format!("Stop{label} Stop = {code}\n");
    }
    out += ")\nfunc (s Stop) Ok() bool { return s == StopOk }\nfunc (s Stop) Error() string {\nswitch s {\n";
    for label in [
        "Ok", "SAssert", "SMem", "SHorizon", "SParked", "SNull", "SCheck",
    ] {
        out += &format!("case Stop{label}: return \"{label}\"\n");
    }
    out += "default: return \"SCheck\"\n}\n}\n";
    out += &records(k);
    out += runtime();
    for (id, p) in &k.funcs {
        out += &procedure(*id, p, k);
    }
    for (direction, id) in [("Forward", k.entry), ("Backward", k.entry + 1)] {
        out += &format!(
            "func {direction}(s *State) Stop {{\nif s == nil {{ return StopSCheck }}\ng := s.RecantFlags\nfor _, flag := range g {{ if flag > 2 {{ return StopSCheck }} }}\nvar w [{}]uint32\nvar m [{}]uint32\n",
            k.words.len().max(1),
            k.memory.len().max(1)
        );
        for (i, cell) in k.words.iter().enumerate() {
            out += &format!("w[{i}] = {}\n", load(cell, k));
        }
        for (i, cell) in k.memory.iter().enumerate() {
            out += &format!("m[{i}] = {}\n", load(cell, k));
        }
        out += &format!(
            "status := recantP{id}(w[:], g[:], m[:])\nif status != StopOk {{ return status }}\n"
        );
        for (i, cell) in k.words.iter().enumerate() {
            out += &store(cell, "w", i, k);
        }
        for (i, cell) in k.memory.iter().enumerate() {
            out += &store(cell, "m", i, k);
        }
        out += "s.RecantFlags = g\nreturn StopOk\n}\n";
    }
    out
}
