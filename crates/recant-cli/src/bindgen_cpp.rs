use super::Kernel;
use super::cpp_expr::runtime;
use super::cpp_layout::{load, records, store};
use super::cpp_proc::{procedure, signature};

pub(super) fn generate(k: &Kernel) -> String {
    let guard = format!("{}_RECANT_BINDINGS_HPP", k.prefix.to_ascii_uppercase());
    let mut out = format!(
        "#pragma once\n#ifndef {guard}\n#define {guard}\n#include <array>\n#include <cstddef>\n#include <cstdint>\nnamespace {} {{\nenum class Stop : int {{ Ok = 0, SAssert = 1, SMem = 2, SHorizon = 3, SParked = 4, SNull = 5, SCheck = 6 }};\n[[nodiscard]] constexpr bool ok(Stop status) noexcept {{ return status == Stop::Ok; }}\n",
        k.prefix
    );
    out += &records(k);
    out += "namespace detail {\n";
    out += runtime();
    for (id, _) in &k.funcs {
        out += &format!("{};\n", signature(*id));
    }
    for (id, p) in &k.funcs {
        out += &procedure(*id, p, k);
    }
    out += "}\n";
    for (direction, id) in [("forward", k.entry), ("backward", k.entry + 1)] {
        out += &format!(
            "[[nodiscard]] inline Stop {direction}(State& state) noexcept {{\n::std::array<::std::uint32_t, {}> w = {{}};\n::std::array<::std::uint32_t, {}> m = {{}};\nauto g = state.recant_flags;\nfor (auto flag : g) {{ if (flag > 2) return Stop::SCheck; }}\n",
            k.words.len().max(1),
            k.memory.len().max(1)
        );
        for (i, cell) in k.words.iter().enumerate() {
            out += &format!("w[{i}] = {};\n", load(cell));
        }
        for (i, cell) in k.memory.iter().enumerate() {
            out += &format!("m[{i}] = {};\n", load(cell));
        }
        out += &format!(
            "const Stop status = detail::recant_p{id}(w.data(), g.data(), m.data());\nif (status != Stop::Ok) return status;\n"
        );
        for (i, cell) in k.words.iter().enumerate() {
            out += &store(cell, "w", i);
        }
        for (i, cell) in k.memory.iter().enumerate() {
            out += &store(cell, "m", i);
        }
        out += "state.recant_flags = g;\nreturn Stop::Ok;\n}\n";
    }
    out + "}\n#endif\n"
}
