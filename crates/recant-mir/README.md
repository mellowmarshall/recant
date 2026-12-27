# R-MIR: the Recant reversible IR, slice 1

R-MIR (issue #113, part of #10) is the intermediate form between the Recant
syntax (`crates/recant-syntax`) and every later pass and backend. Slice 1
covers exactly the v0 constructs of `spec/core/core.bend` and
`spec/lang/README.md` slice 1. This file is the crate's documentation (the
crate root includes it).

| Module | Role |
|---|---|
| `ir` | The data structures |
| `lower` | Lowering from the recant-syntax AST |
| [`spatial_ast`] | Edition 2028 regions and typed channels from the checked AST |
| [`spatial`] | Bounded FIFO execution, inversion, scheduling and analytical link costs |
| `wf`, `regions` | The well-formedness check |
| `charge` | Value lifetimes and charge states (live, clean) |
| `park` | The park-flag check: no run stops with `SParked` (#350) |
| `cost` | Each procedure's worst-case event counts, inferred with no run (#390) |
| `invert` | The inverse of an instruction, a block, a procedure, a program |
| `eval`, `interp` | The interpreter, forward and backward, with core.bend's semantics |
| `print`, `parse` | The textual form, and its reader |

## The form

R-MIR is a reversible SSA form after Mogensen's RSSA ("RSSA: A Reversible
SSA Form", PSI 2015, LNCS 9609). As in RSSA:

- **Blocks** have an *entry point* (the head) and an *exit point* (the
  tail). A head is `begin(values)` (the procedure's entry), `L(values) <-`
  (an unconditional entry from label `L`), or `L1 L2 (values) <- if|loop c`
  (a conditional entry: control came from `L1` exactly when the assertion
  `c` is true). A tail is `end(values)`, `-> L(values)`, or
  `if|loop c -> L1 L2 (values)` (a conditional jump: to `L1` when `c` is
  true, else to `L2`). Each label occurs in exactly one tail and one head.
- **Values** are defined once and consumed once. A head defines its
  values, a tail consumes them. An update `x' := x op e` consumes `x` and
  defines `x'`; `e` only reads values, and must not read `x`. A swap
  `(a', b') := swap(a, b)` and a call `results := call p(args)` consume and
  define in the same way.
- **Inversion is local.** The inverse of a block swaps its head and tail
  and runs the inverted instructions in reverse order; an instruction's
  inverse swaps the values it consumes and defines, and inverts its operator
  (`+=` and `-=`, `rotl=` and `rotr=`; `^=` and swap are their own inverses)
  or its call direction (`call` and `uncall`). No other step is needed: a
  conditional entry becomes a conditional jump on the same condition, and
  the reverse.

Recant's paired conditions are RSSA's conditional entries and exits:

| Core | Forward R-MIR | Inverse (the same links, head and tail swapped) |
|---|---|---|
| `if c then t else f fi d` | `if c -> Lt Lf` before the arms; join `Lt' Lf' <- if d` | `if d -> Lt' Lf'`; join `Lt Lf <- if c` |
| `from a do b loop r until c` | top `Lin Lback <- loop a`; `b`; `loop c -> Lout Lr`; `r` runs from `Lr` and ends `-> Lback` | top `Lout Lr <- loop c`; `inv b`; `loop a -> Lin Lback`; `inv r` from `Lback` to `-> Lr` |

The loop top's assertion is core.bend's `first` flag: true exactly when
control came from the entry label, false on each return by the back edge.
The inverse column is core.bend's `inv`: `if d then inv(t) else inv(f) fi c`
and `from c do inv(b) loop inv(r) until a`.

Differences from RSSA, chosen for Recant:

1. **The store is the state.** Every link, call argument list and result
   list passes one value per store variable, in store order, as core.bend's
   procedures take the whole store. A value therefore lives inside one
   block, which makes lifetimes explicit and local (`charge`).
2. **Structured regions.** A fork is tagged `if` or `loop`, and the check
   (`regions`) requires the control flow of structured `if`s and loops.
   RSSA does not need this to be reversible; Recant needs it for core.bend's
   fuel and loop budget, which count loop nesting and loop iterations.
3. **Expressions are trees** over values and literals, as core `Exp`.
   RSSA's operands are simple; splitting an expression into steps needs
   clean temporaries, which is a backend matter (#30). One node has no
   core `Exp` form: a **lane** `udiv64.lo(a0, a1, b0, b1)` (#2087) is one
   32-bit lane (`lo` or `hi`) of a 64-bit operation on the lane pairs
   `a1:a0` and `b1:b0`: `udiv64`, `urem64`, `sdiv64`, `srem64` or the high
   64 bits of the 128-bit product, `umulhi64` and `smulhi64`
   (`recant_ast::ast::Lane::word`). A zero divisor, and `sdiv64` or
   `srem64` of the signed minimum by -1, stop with `SAssert`, as the 32-bit
   `/`, `%`, `/$` and `%$` do. The interpreter and native code compute it
   in one 64-bit operation; the SMT encoding reads it as `bvudiv`,
   `bvurem`, `bvsdiv`, `bvsrem` or the high half of a 128-bit `bvmul` on
   the joined words; PISA-T unrolls a 64-step restoring division, or
   selects the 16-bit digit product tree of the high half.
4. **One value list per fork.** Both labels of a fork pass the same values;
   RSSA writes a list for each label.

## Well-formedness

`wf::check` accepts a module when every procedure has one `begin` and one
`end`; each label has one jump and one landing, and no fork links straight
to a fork; every link and call passes one value per store variable and
every call names a procedure of the table; each value is defined once
(SSA); in each block each value is consumed exactly once and every tail
passes exactly the live values; expressions read live values only, and no
update reads its own source; and the control flow is structured: the two
arms of an `if` fork meet at one join, each on its own label; a loop is
`top; b; exit; r; back` with exactly one exit; every block is reached.
Then every cycle passes a loop exit on its false label, which spends one
unit of iteration budget, so every run ends. The interpreter runs only checked modules (`wf::Checked`).

A candidate that changes some blocks of one procedure of a checked module
is checked on those blocks only (`wf::Kept::recheck`, #189), with the
verdict and the `wf::Checked` of `wf::check`: when the store's width, the
table's size and the procedure's number of blocks are kept, and each
changed block keeps its links' kinds, labels and regions, the label maps
and the structure are the module's, each unchanged block keeps its own
rules, and the changed blocks are checked alone and against the values
the other blocks define (from the kept lifetimes). Any other candidate is
checked whole, with the reason (`wf::Whole`). The module docs
(`wf/local.rs`) state the facts the local check relies on.

## Charge

Slice 1 has two charge states. A value is *live* from its definition to its
one consumer, and *clean* after it: its word moved into the consumer's
result. `charge::Lifetime` gives each value's block, definition and last
use. A park flag is a property of the word a value holds, carried by the
interpreter's store (`interp::Cell`), not a charge state.

## Memory, park and burn (#315)

`Instr::Mem` is `x' := x <=> mem e` (core `SExch`, PISA-T `EXCH`) or
`x' := x ^= mem e` (`SMxor`, `MXOR`): it consumes `x`, defines `x'`, and
`e`, the address, must not read `x` (R-CHK). The data memory is the run's,
words `[0, msize)`, shared by every activation. `Instr::Flag` is `park`,
`parkz`, `wake`, `wakez`, `burn`, and `unburn`, the inverse of `burn`,
which stops with `SHorizon` (the lowering never writes it, the inversion
does, and the text form reads it so an inverted module reads back). Each consumes
`x` and defines `x'` with the same word (0 after `burn`) and its new flag.
The inverse of a memory instruction is itself with the values swapped;
`park` and `wake` invert each other in the same mode.

The interpreter's store (`interp::State`) is the variables, each a word
and a park flag (`interp::Cell`), and the data memory. Every statement
checks in core.bend's order: `SCheck`, then a read or write of a parked
value or a wrong flag (`SParked`; also an `if` condition or assertion and
a loop assertion or condition), then a nonzero NullZero word (`SNull`),
then an address at or past `msize` (`SMem`). `interp::run` takes and gives
the flat word list of a run line (the variables, then the memory) with
every variable live; `interp::run_state` takes and gives the whole store.
`interp::run_before_stop` also gives, on a stop, `main`'s store before
the step it stopped at (before `main`'s call, for a stop in a callee),
the variables that step may have written (none, as a step stops before
any effect, but a call: its callee's static footprint) and those it
reads or writes (`interp::Before`, #332). The backend's memory test
compares a compiled program's machine at a stop with it. It reads the
store from the live values assuming each block head lists the store in
order, as the lowering writes it.

The order differs from PISA-T's with two faults at once (spec/core/README.md):
aliasing with a parked operand cannot happen here (a checked module has no
aliasing), and the inverse of a burn on a parked variable is `SHorizon`
here, as in core.bend, where PISA-T's backward `BURN` traps `TPark` first
(`tests/memory.rs`). The backend has no rule for these instructions yet
(`recant_backend::Error::Unsupported`), and the SMT certificates do not
encode them; the examples that use them are in spec/lang/examples/memory.

## The park-flag check (#350)

`park::check` rules out every `SParked` stop before a run (slice 1 of
the charge check, #11, law 1's charge states). It walks each procedure
as the interpreter runs it and gives each value a flag (live, parked,
parked NullZero), with core.bend's run-time rules made static (R-PARK,
R-EXCH, R-MXOR, R-BURN, design point 5 of spec/core/README.md). The
module documentation (`src/park.rs`) states the rules; in short:

- every read or write needs a live value; `park` needs it live, `wake`
  parked in the same mode; only park and wake change a flag;
- the arms of an `if` must leave the same flags; a loop's top must have
  the same flags on a return as on entry;
- each procedure has a summary for `call` and one for `uncall` (its
  backward walk): the flag it needs of each variable at its start (none
  for a variable it never looks at) and the one it ends with (fixed, or
  the start flag kept). A call checks the summary of its direction. The
  summaries are a fixed point over the table, from the identity, so
  recursion is checked too. The backward walks are checked as well (a
  procedure's inverse can stop where its forward walk is clean, when
  procedures uncall each other);
- `main` starts and ends with every variable live (a run line's store has
  no flags); another procedure may end with a parked variable.

Each violation is a `Fault` with a code of family `R-CHG` in
recant-syntax's code table (spec/lang/DIAGNOSTICS.md); a lowered program
maps it to its source through the lowering's `SourceMap`
(`park::diagnostics`), and a lifted one, with no source, prints the
procedure and the R-MIR site. The check lives here, not on the syntax
tree, because lifted programs (crates/recant-lift) reach R-MIR without
one. `SNull` depends on the words and stays a run-time stop. Three
examples of spec/lang/examples/memory (`park_cross.rc`, `park_stops.rc`,
`parked_bounds.rc`) are written to stop with `SParked`: the check
refuses them, each with its code, and the interpreter, the backend and
the certificates still run them as stops through the library.

## Semantics

`interp::run` runs `main` forward, or backward (the inverse program, as
core.bend's `exec` on `inv(main)` with the same procedure table), with fuel
`k` and iteration budget `it`, on 32-bit words. It gives what core.bend's
`exec(ps, k, c, it, True, ROk{store})` gives, stops included (the module
documentation of `interp` lists the rules and the order of stops). A
backward run meets each block's tail as its head and runs the inverted
instructions in reverse order, so backward running and running the inverse
program are one definition (`invert`).

## Tests

- `tests/programs.rs`: every `// run:` line of `spec/lang/examples` (read
  with `recant_syntax::runs`, the one source of the results) runs forward to
  its result and, when it finishes, backward to its start; the inverse of
  the inverse is the original; the inverse of a lowered module is checked;
  the printed form reads back to the same module; every value is live,
  then clean. The same properties hold on 400 generated programs
  (`tests/support/mod.rs`, a deterministic generator), where backward
  running also equals running the inverse program. Deep recursion stops
  with `SFuel` at fuel 200000 without exhausting the stack.
- `tests/park.rs`: the park-flag check accepts every example but the
  three written to stop with `SParked` (each refused with its codes),
  and every run line of an accepted one runs without `SParked`, forward
  and backward. Each fixture of `tests/park` gets exactly the
  diagnostics its comments name (a statement line whose comment starts
  with a code), one fixture or more per code, and the accepted fixtures
  run their run lines. On every accepted program the backward walks find
  no fault and the settled summaries are a fixed point; generated
  programs whose summaries do not settle are refused. 3000 generated
  programs with paired parks, 1500 with random parks and 400 with none
  (`tests/support/mod.rs`): no run
  of an accepted one stops with `SParked`, forward from two random
  stores and backward from those and from the forward result.
- `tests/malformed.rs`: lowered examples with one mistake each (a value
  defined twice, consumed twice or never, an update that reads its own
  source, a link of the wrong width, a call of a missing procedure, label
  errors, a fork linked to a fork, a back edge from outside a loop's return
  part, `if` arms crossed, a loop with no exit or two, an unreached block):
  the check names each one.
- `tests/recheck.rs`: the incremental check (`wf::Kept::recheck`) gives the
  whole check's verdict and result on every single-block change of the
  examples and of 60 generated programs (each value slot set to another
  value, each value renamed, each instruction removed, each link one value
  short); and the local path and each reason for the whole one are taken
  where they should be.
- `tests/differential.rs` (ignored by default: it needs Bend 2): 2000
  generated programs and the examples run on R-MIR and on core.bend's `exec`
  in Bend (`recant_syntax::corebend`), forward, backward after forward, and
  backward from another store; the outcomes, stop reasons included, must be
  equal. Run it with
  `cargo test -p recant-mir --test differential -- --ignored --nocapture`.

## Open design points

The owner did not decide these. The choices below can be reversed.

1. **RSSA, structured.** R-MIR is RSSA with `if`/`loop` tags on forks and a
   structure check, rather than a structured IR with nested regions. The
   tags cost nothing in RSSA's local inversion, and a backend (#30) can lay
   out the blocks as PISA-T's paired `BNZ`/`CBNZ` branches directly.
2. **Whole-store links.** Every link passes all store variables. A later
   slice with procedure parameters can pass fewer.
3. **Swap is an instruction**, not three exclusive-ors (core.bend's derived
   form): it is PISA-T's `SWAP`. The two give the same words.
4. **A store of the wrong width** stops with `SCheck` at once. core.bend
   stops with `SCheck` only at the first read or write of a missing
   variable; R-MIR fixes the width per module.
5. **The spec note.** The form is documented here; a `spec/mir` note can
   take this text when other crates use R-MIR.
6. **The RSSA source.** Mogensen's paper is closed access (Springer; no open
   copy was found). The form follows its published description (entry and
   exit points with conditions, single assignment, single use, local
   inversion, call and uncall) and the Janus-to-RSSA literature.
7. **The Bend driver is library code.** `recant_syntax::runs` and
   `recant_syntax::corebend` moved out of recant-syntax's `tests/bend.rs`,
   so both crates' real-tool tests share the run-line reader, the Bend
   location rule and the outcome reader. `corebend` starts processes and
   names a host path; a feature or a test-support crate could hide it.
8. **Semantic mutations need Bend.** The tests that run without Bend kill
   mutations that break reversibility or the stated results; mutations that
   change fuel or budget rules consistently in both directions are killed by
   the differential test only. A recorded table of core.bend outcomes would
   let ordinary test runs kill them too.
