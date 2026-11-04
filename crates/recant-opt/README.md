# recant-opt: R-MIR optimization, slice 1: GF(2) linear regions

recant-opt (issue #150, slice 1 of #25) is the first optimization pass over
R-MIR. It finds the linear regions of a module (straight-line code that is
an affine map over GF(2) on the words it touches), resynthesizes each one
into in-place steps with no ancilla, and keeps a rewrite only when the cost
drops. Every rewrite the pass makes of the real programs (`spec/lang`
examples and lifted kernels) is proved at test time by the `rewrite`
certificate (`recant_smt::rewrite_cert`). On any other file, `recant ...
--opt` proves each kept rewrite only when the pinned Z3 is there; without
it, the only check is sampling, which proves nothing (Integration).
This file is the crate's documentation (the crate root includes it).

| Module | Role |
|---|---|
| `gf2` | Bit vectors and bit matrices over GF(2); 32 × 32 word maps (rotations) |
| `linear` | The linear reading: which expressions and instructions are affine, and which maps they are |
| `region` | The linear regions of a procedure, each with its map on its slots |
| `synth` | Resynthesis: by slots (rotations allowed), and Patel–Markov–Hayes for word-aligned maps |
| `emit` | Steps as R-MIR instructions; renaming the values the rest of the block reads |
| `cost` | The cost measure: R-MIR word operations and PISA-T instructions |
| `sample` | The check at acceptance: old and new code on the interpreter, from sampled words |
| `pass` | Candidates, the acceptance rule, and the pass over a module |

## Regions

A *linear region* is a maximal run of a block's instructions that the
linear reading takes (the table in `linear`'s documentation):

- `x ^= e`, where `e` is built from values, literals, `^`, shifts by
  constants, `&` with a constant, `|` with a constant, and `|` of two
  operands that can never both set one bit (then `|` is `^`; the lifter
  writes rotations as `(x << k) | (x >> (32 - k))`);
- `x rotl= k` and `x rotr= k` with `k` constant;
- swaps.

Any other instruction (`+=`, `-=`, a call, a rotation by a value, or an
operand with `+ - * == <` or `!` on a value) ends a region. Operators on
constants alone fold to a constant (`recant_mir::eval`).

Each value of a block lives in one store variable (the block's head
defines one per variable, an update's result takes its source's variable,
a swap's `dst.0` takes `src.0`'s variable). The region's *slots* are the
variables it reads or writes. Its meaning is an affine map `y = M x ⊕ c`
on the slots' bits (32 per slot), where `x` holds the words at the
region's start and `y` those at its end. The map is *word-aligned* when
every 32 × 32 block of `M` is 0 or the identity; then it is an `n × n`
matrix over GF(2) on whole words. A block whose tail passes a variable's
value out of its place is left alone (the backend refuses it too).

## Resynthesis

The new code never uses an ancilla: each step changes one slot in place,
or swaps two.

- **By slots** (`synth::by_slots`, any region). Each slot whose word
  changes is written once: `x ^= e`, with `e` an affine expression of the
  other slots' words, and possibly one constant rotation of `x` before or
  after. After a set `S` of slots is written, the state is `z = Z x ⊕ c_Z`
  (`Z` has `M`'s rows for `S` and the identity elsewhere), so a slot `i`
  can be written next when `M_i Z⁻¹` takes `z_i` through a rotation. The
  order is the cheapest by exact dynamic programming over the sets `S`
  (up to `synth::MAX_EXACT` changed slots, greedy above), on the backend's
  own estimate of each step (`cost::estimate`, which runs
  `recant_backend::select`). When no order exists, one swap first is
  tried. A word map is written as shifted, masked copies, one per
  diagonal (`emit::term`): a rotation by `k` is `(x << k) ^ (x >> (32 -
  k))`, two PISA-T instructions (`SLLX`, `SRLX`) where the `|` form needs
  five.
- **Patel–Markov–Hayes** (`synth::pmh`, word-aligned regions): the word
  matrix is synthesized into `x_t ^= x_c` steps (K. N. Patel,
  I. L. Markov, J. P. Hayes, "Optimal synthesis of linear reversible
  circuits", QIC 8(3), 2008: the lower-triangular pass with sections of
  about `log2(n) / 2` columns, then the same on the transpose), then its
  constants. Steps on one slot that follow each other merge into one
  `^=`.

A bit-level PMH (one step per bit of the 32n-bit map) is not built: each
of its steps would be a masked, shifted `^=` of one bit, where a word step
moves 32 bits at once.

## Cost and acceptance

The cost of a module (`cost::Cost`) is two counts: the R-MIR word
operations (updates and swaps, in every procedure), and the PISA-T
instructions the backend emits for the whole program (`main`, each
procedure and each inverted procedure it reaches). For each region the
pass builds each candidate and drops it unless the rewritten module is
well formed (`wf`) and the region's old and new instructions give the
same words on the R-MIR interpreter from `sample::SAMPLES` sampled starts
per slot (`sample::agrees`). It compiles the rest, and keeps the one with
the fewest PISA-T instructions (then R-MIR operations) among those where
neither count rises and one falls (`Cost::improves`); if there is none,
the region stays. The sampled check proves nothing (the certificates do,
for the real programs); it stops `--opt` from keeping code that a fault
in the reading or the synthesis made wrong in a file no certificate has
seen. Regions are rewritten from the last to the first, so
the indices of the others stay.

Energy for the adiabatic target is not a cost here. Until the simulation
gate (#23) closes, every energy figure is UNCALIBRATED, and none is a
target.

## Certificates

`recant_smt::rewrite_cert::rewrite` proves, for each block a rewrite
changes, that the new block makes the same calls with the same words,
leaves by the same label and passes the same words, from every entry
(recant-smt's README, The rewrite certificate). It reads the words with
recant-smt's own encoding, never with this crate's linear reading. The
tests (`crates/recant-smt/tests/certs/rewrite.rs`) certify every
candidate the pass makes on the real programs, kept or not, and every
optimized program against its original; the optimized programs keep their
`backend-sim`, `backend-back-sim` and `invert-sim` certificates.

## Integration: `recant ... --opt`

The pass runs in `recant mir`, `recant build` and `recant run` only with
`--opt` (`crates/recant-cli`); `recant check` has no code to rewrite.
It is not the default because:

1. A rewrite of a new file is certified only when the pinned Z3 is
   there. With it (`RECANT_TOOLS`, its SHA-256 and version checked),
   `--opt` proves each rewrite it keeps with the `rewrite` certificate and
   refuses one that does not prove (`recant_cli::certify`). Without it,
   the rewrites have only the sampled check, and a warning on stderr says
   that they are not certified. The CLI does not need Z3 to run.
2. The default output of `recant build` is the program that the backend,
   lowering and inverter certificates are about, for every example.

## Tests

The tests are in `crates/recant-smt/tests/certs` (`optimized.rs` without
the solver, `rewrite.rs` with it), which has the real programs: the
examples of `spec/lang/examples` (among them `linear_layer.rc`, the
Serpent cipher's linear transformation and an exclusive-or swap) and every
function of the lifter's fixture. `crates/recant-cli/tests` runs every run
line with `--opt` on both engines. `tests/reading.rs` checks the linear
reading against `recant_mir::eval` on the cases no real program reaches:
an `|` whose operands share a bit only through a constant, shifts by 32
or more, rotations by 0, 32 and more, and operators on constants.

## Open design points

1. **One write per slot** (by slots), plus one rotation. Serpent's linear
   transformation (`linear_layer.rc`, `lt`) writes three slots twice with
   rotations between; its candidate by slots has fewer R-MIR operations
   but more PISA-T instructions (each rotated word of another slot costs
   two shifts), so it is not kept. PMH writes slots many times, but only
   for word-aligned maps.
2. **One swap** before an order; no search over longer permutations.
3. **Contiguous regions.** An instruction outside the linear reading ends
   a region, even when it touches none of the region's slots; moving such
   instructions would join regions.
4. **Static counts.** The PISA-T count is the program's size, not the
   steps of a run.
