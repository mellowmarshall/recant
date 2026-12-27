# recant-opt: R-MIR optimization: GF(2) linear regions, and an e-graph over update operands

recant-opt has two optimization passes over R-MIR. The first (issue #150,
slice 1 of #25) finds the linear regions of a module (straight-line code
that is an affine map over GF(2) on the words it touches), resynthesizes
each one into in-place steps with no ancilla, and keeps a rewrite only
when the cost drops. The second (issue #152, slice 2 of #25) saturates the
operand of each update with rewrite rules in an e-graph, extracts the
cheapest operand, and keeps it by the same rule (The e-graph). Every
rewrite either pass makes of the real programs (`spec/lang` examples and
lifted kernels) is proved at test time by the `rewrite` certificate
(`recant_smt::rewrite_cert`), and every rule is proved by the `rule`
certificate (`recant_smt::rule_cert`). On any other file, `recant ...
--opt` proves each kept rewrite only when the pinned Z3 is there; without
it, the only check is sampling, which proves nothing (Integration).
This file is the crate's documentation (the crate root includes it).

**Measured energy (#25).** `crates/recant-cli/tests/cli/opt_energy*.rs`
run both passes, with the CLI's certified acceptance, on every Stdlib v0
kernel and 21 lifted kernels. They price each kernel's real runs before
and after at the calibrated stage2-10MHz set (and the UNCALIBRATED 1 MHz
one) by `recant_energy::estimate` and the core model's ledger. Rewrites
fire on 9 of the 12 stdlib kernels; `fft_bfly_q15`, `chacha20_block` and
`bitonic8` are left as they are. The core energy at 10 MHz, η 0.977,
clocked (low end) is 3,024.11 → 2,979.97 nJ (−1.46 %) summed over the
stdlib kernels' run lines (2,983.23 before #1049 certified `pid_struct`'s
rewrite of a `main` block with memory, a module that parks), and 1,054.87 → 989.27 nJ (−6.22 %) over the
lifted kernels' runs. No kernel's energy rises at any point; the
kernels whose runs reach a rewrite drop at every point.
`opt_certs_z3.rs` proves each kept rewrite live in Z3 (the PR of #25
has the tables).

| Module | Role |
|---|---|
| `gf2` | Bit vectors and bit matrices over GF(2); 32 × 32 word maps (rotations) |
| `linear` | The linear reading: which expressions and instructions are affine, and which maps they are |
| `onebit` | Words that depend on one bit: the lifter's selects and bit tests, read under an entry contract |
| `region` | The linear regions of a procedure, each with its map on its slots |
| `synth` | Resynthesis: by slots (rotations allowed), and Patel–Markov–Hayes for word-aligned maps |
| `serial` | The step form under an entry contract: rotations and masked steps of one slot through a clean slot |
| `emit` | Steps as R-MIR instructions; renaming the values the rest of the block reads |
| `cost` | The cost measure: R-MIR word operations and PISA-T instructions |
| `sample` | The check at acceptance: old and new code on the interpreter, from sampled words |
| `pass` | Candidates, the acceptance rule, and the linear pass over a module |
| `pattern` | The rule language: patterns, side conditions, their text |
| `rules` | The e-graph's rewrite rules, each stated once |
| `egraph` | The e-graph: classes, congruence, and what is known of each class's word |
| `saturate` | Matching the rules, and saturation within its bounds |
| `extract` | The cheapest operand of a class, by the backend's selection |
| `updates` | The e-graph pass over every update's operand |
| `pipeline` | The passes of `--opt`, in order; modules that burn or park when the park-flag check passes, each candidate with the same flags at every barrier (#1049) |
| `ancilla` | Clean-ancilla regions: a variable from a known 0 back to it through updates or pure `call`/`uncall` pairs |
| `call_ancilla` | Pure in-place procedure summaries and clean-ancilla `call`/`uncall` pair analysis (#26, slice 2) |
| `park_opt` | Break-even idle-register `park`/`wake` and `parkz`/`wakez` pass over `main` blocks and pure callees (#26, slice 3) |
| `pebble` | Pass 2 (#26, opt-in): per ancilla (update chain or `call`/`uncall` pair), keep the uncompute or burn it, plus break-even parking (`pebble_with_park`), never worse than all-recant or all-burn; `pebble::calibrated` prices it from the CALIBRATED stage-2 set (#1000) |
| `sched` | Pass 3, slice 1 (#879, #27, opt-in): intra-block reversible R-MIR DAG scheduler (`sched::dag`, `sched::beam`) maximizing Invariant-9 dual-issue pairs and spreading heavy sub-islands |

## Barrier-local and target-aware optimization

`park_safe::optimize_park_safe(&module)` runs the e-graph, GF(2) and fold
passes inside pure segments. Each flag, call, uncall, memory operation or
potentially asserting update ends a segment. A slot must be provably live
on every incoming edge to be read or written, including as scratch. The
report counts changed segments and preserved barriers. A failed check
returns the original module with `refused` set.

`target_opt::optimize_for_target(&module, arch, &config)` returns the
optimized module and its metrics. PISA-T keeps the backend selection and
two-count acceptance rule. The other profiles sum static prices across
each block of each procedure once. They use MIR instruction and switch
weights plus the cost of evaluating nested expressions. The native profile
counts scalar operations with the model's latency surcharge. The adiabatic
profile charges for carry logic and the optical profile also charges for
shift and swap routing.

`target_opt::compare_target_optimizations(&module, &config)` evaluates
`TargetArch::ALL` in order. The lowest optimized score wins ties by that
order. Scores are heuristic model units. Use the relative savings column
to compare improvements within each profile. Reports provide `to_json()`
(schema 1.0.0) and `to_markdown()`.

Each target checks well-formedness and compares forward and backward
interpreter results, including memory, park flags, I/O and stores at stops.
A reverse burn must reach the same horizon. These are bounded samples.
Set `TargetOptConfig.samples` to the program's flat input stores for
workload-specific coverage. The default uses eight deterministic stores.
Exhausting the step limit returns an error.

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

## Under an entry contract (issue #336)

From every entry, a lifted program is not affine where it selects: the
lifter writes `b ? x : y` as `y ^ b * (x ^ y)` in Bennett form (compute,
copy out, uncompute), and with its ancillas free, `b` and `x ^ y` are
free words, so the product is a 32 × 32 multiply. Under the lifter's own
start store (each input below `2^width`, `out` and every ancilla 0),
`b` is one bit and `x ^ y` the polynomial, and the step is affine.

`pipeline::optimize_under(m, zero)` runs the e-graph pass as always, then
the linear pass with `zero[s]`, the bits of variable `s` known to be 0
when `main` starts (`region::find_under`). In `main`'s entry block a slot
still at its head value reads those bits as 0 (`linear::Form::input_under`),
the map keeps them in place (the identity, which is any value of a bit
that is 0), the sampled check clears them in every start
(`sample::agrees_under`), and the reading takes the **one-bit forms**
(`onebit`): any operator on words that are constants or depend on one
parity `s` of the inputs is the function of one bit
`f0 ^ (s ? f0 ^ f1 : 0)`, computed by R-MIR's evaluator, so it is exact
on every word; `e < 2^j` is read as `(e >> j) == 0`. This takes the
select, the bit tests `!(x & 2^k == 0)` and `!!x`, `(0 - b) & k`, the
sign extension `0 - (x >> 31)`, and the signed byte test
`(x ^ 128) < 128` when `x < 256`.

The rewrites are right on the starts that meet the contract only, so the
`rewrite` certificate (every entry) cannot prove them; `recant ... --opt`
never runs this. recant-core-model's `tests/lifted.rs` proves the
optimized lifted program with the `lift` certificate, whose start store
is the lifter's, in the opt-in test
`the_optimized_crc32_step_is_proved_by_its_lift_certificate` (needs Z3;
`tier2_crc32_optimized_on_core_against_baseline_a` asserts and prints the
figures): the whole byte update of
`kernels::crc32_byte` is one region, rewritten in the step form (#338;
by slots it was one update of `out`, 288 PISA-T against 61).

**From every entry, the one-bit forms are not read yet**, though each is
exact: they lengthen regions of other real programs (`ops_signed`'s sign
extension, among others), whose regions and candidates recant-smt's
tests pin and certify. Reading them from every entry waits on those
tests (the follow-up of #336).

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
  tried, up to `synth::MAX_SWAP` (16) changed slots: the swaps of all
  pairs cost about t²/2 orders, so a wider region with no order is left
  to the other methods. A word map is written as shifted, masked
  copies, one per diagonal (`emit::term`): a rotation by `k` is
  `(x << k) ^ (x >> (32 - k))`, two PISA-T instructions (`SLLX`,
  `SRLX`) where the `|` form needs five.
- **Patel–Markov–Hayes** (`synth::pmh`, word-aligned regions): the word
  matrix is synthesized into `x_t ^= x_c` steps (K. N. Patel,
  I. L. Markov, J. P. Hayes, "Optimal synthesis of linear reversible
  circuits", QIC 8(3), 2008: the lower-triangular pass with sections of
  about `log2(n) / 2` columns, then the same on the transpose), then its
  constants. Steps on one slot that follow each other merge into one
  `^=`.

- **The step form** (`serial`, issue #338; under an entry contract only).
  When one slot `x` changes and the contract leaves a slot that is 0 and
  unchanged (a clean temporary), the map on `x` is factored as
  `x' = T (x ⊕ Σ F_j x_j) ⊕ c` with `T = (X_k R_r)^n R_q`: `n` times a
  rotation left by `r`, then the masked step `X_k`, `x ^= k * bit 31 of
  x` (`k`'s bit 31 is 0, so the control bit is unchanged), written
  `t ^= x >> 31; x ^= (0 - t) & k; t ^= x >> 31` through the clean `t`.
  `T` is `x`'s own block, or, when the contract makes `x` 0 at the start,
  an invertible block of another slot. It is found by exact linear
  algebra on 32 × 32 matrices: the rank distance `d = min_q rank(T ⊕
  R_q)` is a lower bound on the steps (each changes the rank by at most
  one), and the form takes the fewest, `d`; the last step's masks are
  those that lower the rank by one (at most `2^d`, `d` ≤ `serial::MAX_STEPS`), and
  for each and each `r`, `d` steps are peeled off; the form fits when a
  rotation is left. One mask and one rotation for all steps: a map whose
  steps need two masks is refused. The folds `F_j` go before `T`
  (`T⁻¹ B_j`) or after it (`B_j`), whichever the estimate says is
  cheaper; a column the contract makes 0 is chosen freely (`byte & 255`
  is written `byte`). When a second clean slot is there, the mask is
  **held** in it for the form, loaded and unloaded once, and each step
  reads a register; both variants are candidates. Each candidate's
  instructions are read back with the region's own reading under the
  contract (`region::meaning_under`) and kept only when they give the
  region's map exactly. Without a contract no slot is clean, so the
  form gives nothing to `recant ... --opt`.

A bit-level PMH (one step per bit of the 32n-bit map) is not built: each
of its steps would be a masked, shifted `^=` of one bit, where a word step
moves 32 bits at once.

## Cost and acceptance

The cost of a module (`cost::Cost`) is two counts: the R-MIR word
operations (updates and swaps, in every procedure), and the PISA-T
instructions the backend emits for the whole program (`main`, each
procedure and each inverted procedure it reaches). For each region the
pass builds each candidate, drops it unless the rewritten module is
well formed (`wf`), and compiles the rest. It keeps the one with the
fewest PISA-T instructions (then R-MIR operations; a tie, the first
built) among those where neither count rises and one falls
(`Cost::improves`) and the region's old and new instructions give the
same words on the R-MIR interpreter from `sample::SAMPLES` sampled starts
per slot (`sample::agrees`); if there is none, the region stays. The
candidates are sampled in that order, cheapest first, and the first that
passes, improves and the caller's check takes (the `rewrite` certificate
under `recant ... --opt`, asked only for those) is kept (`pass::pick`,
#340): the same one as sampling them all, with no interpreter runs on the
costlier ones. Every well-formed candidate is compiled before it is
sampled, a wrong one too. The sampled check proves nothing (the
certificates do, for the real programs); it stops `--opt` from keeping
code that a fault in the reading or the synthesis made wrong in a file no
certificate has seen. Regions are rewritten from the last to the first,
so the indices of the others stay.

**Costing by block (#185).** A candidate changes one procedure, so
each pass costs it against the module it rewrites (`cost::Costed`):
only the blocks of that procedure's targets (forward and inverted, or
`main`) whose code may change are emitted again, and the other blocks'
and targets' instruction counts are kept (`recant_backend::size`). That
count is the whole compile's: a block's code depends only on its own
R-MIR block, the other ends of its labels, the labels' shape, the layout
and the far labels, and the backend's `size` module replays each far
fixpoint pass, recounts a change of a target's far labels locally (that
target's far fixpoint run again), and takes the whole compile wherever
the shape, the layout, the calls or a call offset could change (its
docs, `size::Whole`). The test `costing` in recant-smt compares the two
on every candidate of the real programs (Tier 2) and of the suite (an
audit). The candidate's well-formedness is checked on its changed blocks
only (`Costed::check`, `recant_mir::wf::Kept`, #189), with the whole
check's verdict and result; the same test compares the two.

Energy for the adiabatic target is not a cost here. The passes of `--opt`
read no stage-2 set (#23), so no energy figure, CALIBRATED or not, is a
target. Pass 2 (`pebble`, opt-in) is priced in energy: `pebble::calibrated`
derives its weights from the CALIBRATED `stage2-10MHz` set (#1000).

## Certificates

`recant_smt::rewrite_cert::rewrite` proves, for each block a rewrite
changes, that the new block makes the same calls with the same words,
leaves by the same label and passes the same words, from every entry
(recant-smt's README, The rewrite certificate). It reads the words with
recant-smt's own encoding, never with this crate's linear reading. The
tests (`crates/recant-smt/tests/certs/rewrite.rs`) certify every
candidate the pass makes on the real programs, kept or not, and every
optimized program against its original; the optimized programs keep their
`backend-sim`, `backend-back-sim` and `invert-sim` certificates. The
e-graph pass has the same tests (`egraph_certs.rs`): each of its
candidates, and each program of both passes, is proved, and those
programs keep the same three certificates.

## The e-graph (slice 2, issue #152)

The e-graph pass (`updates`) takes each update `x op= e` whose operand is
not a value alone, puts `e` in an e-graph (`egraph`), saturates it with
the rules (`saturate`, `rules`), extracts the cheapest operand
(`extract`), and keeps it when the module's cost drops.

**Rules.** Each rule is written once, as text, in the language of
`pattern`: an expression as R-MIR prints it, with `?x` for any
expression, `$a` for any constant, `ctz(k)` and shifts by constant
expressions in the right side; and its side conditions. A condition is a
constant expression that must not be 0, or `disjoint(?x, ?y)` (the two
words never set one bit). `rules::TEXT` has the commutative
operators; units, zeros and shifts out of range; one subexpression read
twice (`x ^ x`, `x - x`, `x + x`, absorption); products and shifts by
constants (`x * 2^k` to `x << k`, shifts of shifts, masks moved through
shifts); constants gathered; distribution and its converse (a shared
operand read once: `(x & z) ^ (y & z)` to `(x ^ y) & z`); De Morgan,
bitwise and logical; compares and `!` (`x == 0` to `!x`, `!(x == 0)` to
`!!x`); and `|`, `^`, `+` of disjoint words. The same text is read by the
e-graph and by the `rule` certificate's test, which proves every rule
with Z3 and refutes it with each of its conditions left out. Constant
folding is not a rule: a class whose word is known gets that literal,
computed by `recant_mir::eval`.

**What is known of a class.** Its word (folding), its zero bits, and its
guard: the word is 0 unless one class's word is in a set (`(g == k)`
gives `{k}`, and `^ | + -` of words guarded by one class join the sets).
Two classes are disjoint when every bit is a zero bit of one of them, or
when their guards on one class have sets that do not meet. The guards
read the lifter's `select` chains, `(c == 0) * a | (c == 1) * b | ...`:
at most one term is not 0, so the `|` chain is a `^` or `+` chain, which
the backend selects with no nested temporaries. Two different words in
one class are a conflict (a wrong rule); the pass then keeps nothing from
that e-graph.

**Bounds.** At most `saturate::MAX_ITERS` rounds; no new match is
applied once the e-graph has `saturate::MAX_NODES` nodes; a round finds
at most `saturate::MAX_MATCHES` matches, and saturation stops after a
round that reached it (so no list of matches grows without bound). The
matches of a round are found first and applied after, in the order of
the rules and classes, so the result does not depend on hashing.

**Extraction.** Each class gets the cheapest term of its nodes, each
built from its operands' cheapest terms; a term's cost is the backend's
own selection of it into a register that holds 0 (`cost::update`, as the
backend selects: uncomputed temporaries up to the registers, else kept
to the end). The root is chosen by the cost of the update itself, and
only when it is cheaper than `e`. When the root's word leaves `x` as it
is (`x += 0`, `x rotl= 32`), the update is removed instead.

**Acceptance and reversibility.** The new operand is built from `e`'s own
classes, so it reads only values `e` reads; the pass refuses one that
reads `x` (core R-CHK) and one whose module is not well formed (`wf`). A
candidate is kept only when it gives the same words as the update on
the interpreter from the sampled starts (`sample`), when neither the
R-MIR nor the PISA-T count rises and one falls (`Cost::improves`), and
when the caller's check takes it.

**Order** (`pipeline`). The e-graph pass runs first: it turns some
nonlinear operands into linear ones (`x * 4` to `x << 2`, a disjoint `|`
to `^`), so the linear pass sees more. On the real programs, this order
gives slightly fewer PISA-T instructions than the linear pass first, and
the e-graph pass run again after both keeps nothing (issue #152's
results).

**Results.** `crates/recant-smt/tests/certs/egraph.rs` prints, per real
program, the operands saturated, the rewrites kept, and the R-MIR and
PISA-T counts before, after the e-graph pass and after both passes; its
totals are constants of `support.rs`. Before #367 and #608 stepped
variable shifts and funnel shifts outside in-place loops, the largest
gains were `ops_shift8`, `ops_signed` and `ops_narrow` (`select` chains
nesting a temporary at every `|`, flattened to `+` or `^`); on the
current corpus `q16::wrap_angle`, `quant::rounding_divide_by_pot`,
`ops_unsigned`, `ops_signed` and `expressions.rc` lead.

## Integration: `recant ... --opt`

The passes run in `recant mir`, `recant build` and `recant run` only with
`--opt` (`crates/recant-cli`), in the order of `pipeline`: the e-graph
pass, then the linear pass; `recant check` has no code to rewrite.
They are not the default because:

1. A rewrite of a new file is certified only when the pinned Z3 is
   there. With it (`RECANT_TOOLS`, its SHA-256 and version checked),
   `--opt` proves each rewrite it keeps with the `rewrite` certificate and
   refuses one that does not prove (`recant_cli::certify`). Without it,
   the rewrites have only the sampled check, and a warning on stderr says
   that they are not certified. The CLI does not need Z3 to run.
2. The default output of `recant build` is the program that the backend,
   lowering and inverter certificates are about, for every example.

## Tests

The tests are in `crates/recant-smt/tests/certs`, which has the real
programs: the examples of `spec/lang/examples` (among them
`linear_layer.rc`, the Serpent cipher's linear transformation and an
exclusive-or swap) and every function of the lifter's fixture. Without
the solver: `optimized.rs` (the linear pass, and the programs of each
pass and of both run as the originals on the interpreter and on
`recant-emu`), `egraph.rs` (the e-graph pass's table, and every saturated
class against the interpreter) and `rules.rs` (each rule on the
interpreter). With it: `rewrite.rs`, `egraph_certs.rs` and `rules.rs`
(each rule proved, and refuted with each condition left out).
`crates/recant-cli/tests` runs every run line with `--opt` on both
engines. `tests/reading.rs` checks the linear reading against
`recant_mir::eval` on the cases no real program reaches: an `|` whose
operands share a bit only through a constant, shifts by 32 or more,
rotations by 0, 32 and more, and operators on constants.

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
5. **The e-graph's extraction** takes, class by class, the cheapest term
   of its nodes by the backend's selection, which is not a sum over nodes
   (an uncomputed temporary makes nesting cost more). It is not always the
   cheapest term in the class.
6. **The e-graph's bounds.** A few operands of the real programs stop at
   a bound before saturation (in `ops_narrow`, `ops_unsigned`,
   `refused_wide`, `q16::wrap_angle` and
   `quant::saturating_rounding_doubling_high_mul`; the test's table
   counts them); what was found by then is still extracted.
7. **Long select chains stay.** A `select` chain of 32 terms (an
   in-place loop's variable shift or funnel shift, and before #367 and
   #608 the funnel shifts of `ops_funnel`, `ops_unsigned`, `ops_signed`)
   is saturated, and its `+` and `^` forms are in the root class, but
   none is kept, because the backend's count for them is higher than for
   the old form. The old `|` chain nests more temporaries than the
   registers hold, so the backend selects it with every temporary kept
   to the end, each node computed once. The flat chain fits in the
   registers, so the backend uncomputes each temporary after its use,
   which computes each term's operands again. The old form's cost can be
   computed; it is lower. A shorter chain (an 8-bit in-place shift, or
   `ops_shift8` before #367, 8 terms) fits in the registers in both
   forms, and the flat one is much cheaper.
8. **The e-graph's facts** (zero bits, guards) are code, not rules: the
   test checks them against the interpreter on every saturated operand of
   the real programs, and each kept rewrite is certified, but no solver
   proves the analysis itself.
9. **Operands only.** The e-graph rewrites one update's operand at a
   time. It does not rewrite a condition, a rotation's amount modulo 32,
   or two updates together; it removes an update only when the operand's
   word leaves the target as it is (`expressions.rc` has three such
   updates, for the tests).
10. **The step form's reach.** It takes one changed slot, one mask and
    one rotation for every step, and the control in bit 31 after the
    rotation. crc32's byte update fits (`T = (X_0x6DB88320 R_31)^8`, the
    only solution; `kernels::crc32_byte` under the lifter's contract goes
    from 288 PISA-T by slots to 61, recant-core-model's
    `tier2_crc32_optimized_on_core_against_baseline_a`); a map whose
    steps need different masks, or two changed slots, does not. The
    clean slots are those still at their head values in `main`'s entry
    block (the contract's rule), so a region after another write of the
    temporary gets no step form, though the temporary is 0 again there.

## Pass 3, slice 1: intra-block reversible DAG scheduling (`sched`, issue #879)

`sched::schedule` (and `sched::schedule_with`) is an opt-in intra-block
scheduler over each basic block's barrier-free segments (stopping at
`Instr::Flag`, `Instr::Call`, and `If`/`Loop` block boundaries). `sched::dag`
builds the exact data-dependence DAG preserving RAW, WAR, WAW on every store
slot, total ordering among `Instr::Mem` accesses, and full barriers at `Flag`
and `Call`, so every topological schedule preserves SSA linearity (`wf::check`)
and exact forward and backward bijection semantics with no value renaming.
`sched::beam` runs a deterministic beam scheduler maximizing greedy adjacent
Invariant-9 dual-issue pairs (`W_A ∩ (R_B ∪ W_B) = ∅ ∧ W_B ∩ (R_A ∪ W_A) = ∅`,
matching `recant-core-model::bundle`) and spreading heavy functional
sub-islands (`Mul`, `Mem`, `Add`, `Shift`; UNCALIBRATED `[I]` weights: no
`#23` gate criterion covers them). Every transformed module is guarded by `Dag::verify_order`,
`wf::check`, `park::check`, and forward and backward sampled interpreter
agreement (`sample`). Pass 3 is opt-in and does not alter `pipeline::optimize`.

## Extended target optimization and benchmark

`target_opt::optimize_for_target_extended` tries a bounded expansion of
single-block leaves, cancels independent inverse operations and recognizes
three-XOR exchanges before target extraction. The default pipeline stays
unchanged. The inliner visits original calls once, copies at most 16
instructions per leaf and spends at most 256 instruction slots per module.
An empty call costs one slot. It retains calls with permuted store tuples,
control flow, nested calls, erasure or I/O horizons. The inverse of a leaf
comes from MIR inversion. Both passes check SSA and charge safety. An
unproven parked access leaves the standalone passes unchanged and the
target API returns a park conflict.

Run `cargo run -p recant-opt --example opt_bench -- --json` or use
`--markdown`. The example supplies lowered cases to
`opt_bench_report::run_opt_bench_suite`. Instruction and swap counts cover
all static bodies including retained procedures. PISA-T prices use backend
size with the existing R-MIR fallback. RTWO is an uncalibrated eight-phase
S2LAL estimate. At fixed period the evaluation window halves relative to
four phases, so the ramp model uses RC/T of 80 instead of 40 parts per
thousand. Optical crossings cost 2 with zero active depth. Prices are
comparable within a profile.

Each row requires exact forward and backward interpreter comparisons and
passing L1–L5 and L8 verdicts on the original and optimized programs.
L6 and L7 are lowered before MIR. L8 uses paired stores varying one input
word, including the initial output accumulator `y0r` for the FFT. Its
input samples are public because the static audit finds a branch dependency
for secret `x0r`. The null and division probes separately check both stop
reasons and full stopped stores in each direction. These finite checks
cover the supplied inputs.

## Edition 2028 spatial rewrites

`spatial_rewrite::rewrite_spatial_program` takes a finite spatial MIR DAG
and a `SpatialOptConfig`. Supply the concrete input in `initial` or use
the zero state. Run the returned `placement.optimized` from the returned
`initial`. The original guards must succeed before rewriting. Recheck
new inputs against the original program because a widened link no longer
enforces the individual lane widths.

The first pass folds adjacent adds and rotations and cancels register XORs
and swaps within a trace. Every channel operation is a barrier. A relay
can disappear only if it has exactly two incident FIFOs, both empty, and
its entire register file starts and ends at zero. Each receive must be
immediately followed by a send of that register. The output FIFO keeps
its ID so a downstream commit still reports the original channel.

On SerDes, WDM and hybrid bonds, the optimizer tries complete groups of
two 16-bit or four 8-bit transfers. The first lane occupies the least
significant bits. The inverse codec restores the lanes without additional
registers. A symbolic test checks every bit for all 2³² possible frames.
Packing requires a strict improvement on the link and across the batch,
including the codec and the placement search. The current MIR cost model
charges by bit, so link energy ties preclude packing under `MinEnergy`.
Under `MinEdp`, removing flights can pay for packing when adjacent codecs
cancel. The optimizer considers streams in declaration order and reruns
exact placement and FIFO sizing for candidates that improve the link.

The execution proof compares preserved registers, queues, logical streams
and commit receipts, then checks all sixteen schedule pairs for restoration
or refusal at the same horizon. The `spatial_rewrite` example writes JSON
and Markdown reports for both objectives and FIFO modes. Their energy and
delay estimates are **[I] UNCALIBRATED**.
