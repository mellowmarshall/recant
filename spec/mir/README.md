# R-MIR

R-MIR is Recant's reversible intermediate form (issue #113, part of #10):
a reversible SSA form after Mogensen's RSSA. Basic blocks have paired
entry and exit links (an `if`'s entry condition and exit assertion, a
loop's entry assertion and exit condition are RSSA's conditional exits and
entries), every value is defined once and consumed once, and inversion is
local to each block and instruction. Every pass and backend works on it.

The one description of the form, its well-formedness rules, its inversion
and the semantics of its interpreter (core.bend's `exec`: fuel, iteration
budget and stops) is the documentation of `crates/recant-mir`: its
README.md, which is the crate's root documentation, and the module docs of
each source file. Read it with `cargo doc -p recant-mir --open`.
