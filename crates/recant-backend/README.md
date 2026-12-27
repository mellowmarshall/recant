# recant-backend: R-MIR to PISA-T v0.1, slices 1 and 2 and the data memory

The first code generator of Recant (issues #115 and #141, part of #30). It compiles a
checked R-MIR module (`crates/recant-mir`) to PISA-T v0.1 assembly text
(`spec/isa/README.md`) that `recant_emu::asm` accepts, and runs it on the
emulator. Slice 1 covers the v0 constructs: updates with every operator,
swap, `if`/`fi`, `from`/`until` loops, `call`, `uncall` and procedures.
Slice 2 spills what does not fit in registers to data memory. The
memory slice (#329, part of #315) compiles the data memory, park and burn
statements (`x <=> m[e]`, `x ^= m[e]`, `park`, `parkz`, `wake`, `wakez`,
`burn`) with the program's memory size `msize` as a compile parameter
(`compile_mem`; `compile` is `msize` 0).
This file is the crate's documentation (the crate root includes it).

| Module | Role |
|---|---|
| `regs` | The register and frame layout (where each variable lives) |
| `select` | Instruction selection for updates and expressions |
| `spill` | Register assignment of straight-line code, with reversible spilling |
| `scratch` | When a branch-free module takes the condition register as a temporary (#1046) |
| `op` | Straight-line operations and their static inverses |
| `flow` | Block layout, branch/come-from pairs, calls; `flow::mem` the memory and park-flag statements |
| `far` | Long branches: the far forms of the `BNZ` and `CBNZ` pairs |
| `long` | Long calls, and the fixpoint that chooses the far labels and long calls |
| `exec` | Running a compiled program on the emulator, its outcome, and the core stop of each trap (`Compiled::core_stop`) |
| `size` | A compiled program's instruction count by target and block, recounted when one procedure changes (the optimizer's cost, #185) |
| `emitted` | The emitted code of a procedure or a block, and the parts the far fixpoint and the program checks read |
| `worst` | The PISA-T worst case of each target: the R-MIR worst case's rules (`recant_mir::cost`) over each block's code (`BlockCode`) |

## Edition 2028 spatial networks

`spatial::lower_spatial_to_pisa` checks a finite `SpatialProgram` with the
MIR validator, then schedules each region in trace order when it has the
required FIFO token or credit. The selected MIR policy breaks ties.
The default image starts with empty FIFOs. For resident tokens, both run
helpers use `for_input` to specialize the schedule and slot addresses by
input queue length. The same image works for all payloads of those lengths.

`memory()` gives half-open EXCH-RAM ranges in words. Load each region in
register order and each input FIFO from its first slot in head-to-tail
order. Leave the other slots, receipt ranges and machine registers zero.
Only r1 through r3 serve as scratch. A paired `PARKZ` and `WAKEZ` checks
zero destinations and discarded high bits. A violation stops with `TNull`.

`run_lowered_forward` stops at `HALT` and returns the raw machine and MIR
execution, including transfer and commitment logs. Each `Commit` moves one
word to a dedicated receipt in RAM. `run_lowered_roundtrip` refuses such
traces at the spatial horizon. Otherwise it reverses every completed step
and checks the entire entry machine, including park flags and unused slots.

Run `cargo run --locked -p recant-backend --example spatial_pisa -- OUTPUT_DIR`
to write the JSON and Markdown differential reports. Link estimates come
from the MIR cost model and are **`[I] UNCALIBRATED`**.

### Optimized spatial images

`spatial_opt::lower_spatial_to_pisa` uses the same MIR policy and logical
credits. Both lowerings resolve ring positions at compile time. A one-slot
ring always uses its only address. Larger power-of-two rings wrap with a
mask. The optimized image sizes each FIFO to its peak scheduled occupancy.
Two initially empty one-word rings can share an address if the last use of
one precedes the first use of the other. Resident queues and commitment
receipts always have private storage. Call `for_input` before loading an
image by hand, since different initial lengths can change the memory map.

The optimized image holds frequently reused slot addresses in r4 through
r15. It can use r16 through r31 for consecutive local operations, keeping
the shorter of register and direct expansions. Register-only peepholes
stop at memory accesses, guards, pop observations and commit boundaries.
All temporary registers return to zero at HALT.

`spatial_opt::verify` compares both binaries against MIR and checks machine
restoration or commit refusal. Run
`cargo run --locked -p recant-backend --example spatial_pisa_opt -- OUTPUT_DIR`
to generate `spatial_pisa_opt.json` and `spatial_pisa_opt.md`. The
**[I] UNCALIBRATED** energy comparison counts active rail pulses for one
32-bit stage per successful forward or reverse step. It assumes one pulse
per bit for 2LAL and two for S2LAL and excludes clock, leakage, RAM and
link energy.

## Register allocation

The `regs` module documentation gives the layout, the one place that says
where each variable lives (`regs::Layout::home`): the emulator runs
(`exec`) and the backend certificates of recant-smt read it from there.
Every link of R-MIR passes the whole store in store order, so at each
block boundary each variable is in its home; an SSA value lives in the home
of its store position, an update keeps it, a swap is one `SWAP`.

- **Registers only** (`regs::Layout::registers`), slice 1's layout: the
  store variables in r1..rn for the whole program, then the condition
  register, then the expression temporaries up to r29, and r30, r31 for
  the calling convention. `compile` uses it when the variables and every
  statement's temporaries fit.
- **Registers only, no condition register** (`regs::Layout::scratch`,
  #1046), when they do not but nothing in the module names a condition
  register (`scratch`: one block per procedure, only updates and swaps, no
  data memory; and the code it emits has no branch, `CSWAP`, memory or
  flag instruction): the temporaries take r(n + 1)..r29, so 28 variables
  keep r29 as one temporary (RFC 8439 ChaCha20 in 28 registers, #732).
- **Spilled** (`regs::Layout::spilled`), else: the first
  `regs::MAX_RESIDENT` (21) variables in r1..r21, the condition register
  r22, the pool r23..r28, and r29 the address register (fewer variables:
  the same roles from r(n + 1)). The other variables live in the frame,
  data words B + 1 ..= B + n − 21 (B = `msize`, 0 with no memory), in
  store order; the temporary slots follow.
  When `main` makes a procedure call, `main` starts with `ADDI r30, F` and
  ends with `ADDI r30, -F` before its `HALT` (F the frame's words), so the
  stack lies above the frame and holds as many calls as without one; a leaf
  `main` omits both instructions and ends with `HALT` alone (#689). The data
  memory is `regs::DATA_WORDS` + F words.

The choice is deterministic: store order decides which variables stay in
registers, and the frame is laid out once, from the layout. A module with
more than `regs::MAX_VARS` variables (`Error::TooManyVariables`), or whose
frame passes `regs::MAX_FRAME` words (`ADDI r30, F` is a signed 16-bit
immediate; `Error::TooManyTemporaries`) does not compile. Nor does a
well-formed module whose link or call passes the store in another order
than the homes hold it (`Error::OutOfOrder`; the lowering and the
inversion never make one), or a program so long that a procedure's own
exit offset (`ADDI r31, exit - entry`, 16 bits) or a `BRA`/`CBRA` offset
(26 bits) does not fit its field (`Error::TooFar`; `compile` assembles the
program and checks every offset). A `BNZ` or `CBNZ` pair that does not fit
takes the far form (Long branches), and a call whose offsets do not fit
the long form (Long calls).

Every register but the variables' and every data word but the frame's
variable words is 0 between the statements: a temporary is computed into
a zero register, used, and uncomputed by the inverse of its code
(`op::inverse`); a spilled value is back in its word and a temporary slot
is 0 again; the condition register is cleared right after the come-from
that reads it; r30, r31 and the stack are 0 again after each call. The
tests check this at every `HALT` and at every return to the start.

## Spilling

Selection names registers with `spill::V` (a variable by its store
position, the condition register, a temporary by its depth), and
`spill::assign` gives each piece of straight-line code (a statement, or a
condition's code) its PISA-T registers:

- **Direct**, when every variable it names is in a register and its
  temporaries fit (`regs::Layout::temp_regs`: up to r29 in a
  registers-only layout, up to r28 in a spilled one, where r29 is only the
  address register): each name gets the register slice 1 gave it. So code
  that compiled before spilling gives the same instructions.
- **Spilled**, else: the temporaries and the frame's variables share the
  pool. A name gets a pool register when an operation needs it. When the
  pool is full, the name whose next use is furthest goes out first (the
  lowest register on a tie): a variable to its frame word, a temporary to
  the lowest free slot. A variable goes back to its word after its last
  use. Every move is one `EXCH r, [r29]` between a register and a word, one
  of which is 0: nothing is copied or lost. r29 steps between addresses
  with `XORI r29, a ^ b` and is 0 again at the end of the code.

Selection has two modes (`select::Mode`). `Uncompute` is slice 1's: each
temporary is uncomputed right after its use, so at most the expression's
depth is live, but the code doubles with each level of nesting; it is
capped at the temporaries that fit (`regs::Layout::temp_regs`). When that fails, a spilled layout uses `Keep`: every temporary is
kept to the end of the code, then every operation that wrote a temporary
runs inverted, in reverse order. Each node is then computed once and
uncomputed once, and the temporaries past the pool go to the slots. An
in-place loop's 32-term shift sum (and, before #367 and #608, lifted
`ops_funnel`, `ops_unsigned` and `ops_signed`) nests 34 to 36 deep,
which `Uncompute` would make 2^34 times longer.

**Entry zeros** (#782). `compile_mem_under(c, msize, zero)` takes an
entry contract: per variable, the bits that are 0 at `main`'s entry.
Each full-word mask puts its variable in `Compiled::zero`; a forward
dataflow over `main` gives each block the variables still 0 at its start
(`zeros::must_zero`, `Compiled::zeros`). While such a variable stays 0,
its spilled load and store skip the `EXCH` (its register and its frame
word are both 0). The structural check verifies the sets by its own
write rule and runs each statement from its zero set; the simulation
certificates assume the contract at `main`'s entry and discharge each
set where it is used. The emulator refuses a forward store that breaks
the contract (`Compiled::try_load`). A backward run is defined only from
an image store (one a forward run from a store that meets the contract
ends with); from another it may end as `exec::Outcome::Contract` (a clean
end whose store breaks the contract) or `exec::Outcome::Unclean` (a
written contract variable not 0 where its load was skipped leaves its
word in a pool register). The backward form is refused. An empty
contract, or a registers-only layout, compiles as `compile_mem` (empty
`zero` and `zeros`).

**Exit zeros** (#786). Under a contract, a block-local undo tracker
(`cancel`) finds each update of `main` that undoes its frame variable's
last update in the block, which found it 0: a cancel
(`Compiled::cancels`). The variable is 0 again, so the spill allocator
frees its register with no `EXCH`, or keeps it as a zero variable. The
structural check takes a cancel's word from its frame word or its pool
register, and the simulation certificates prove that word is 0.

**Range contract** (#793). A partial mask in the contract
(`zeros::bits`, `Compiled::bits`) bounds a variable at `main`'s entry.
`ranges::facts` matches one loop shape, by variable position:

```text
begin:      f ^= (n == 0); if f -> .. pre   (n < 2^k by the mask)
pre:        rem ^= n                        (i, rem 0 here)
loop:       rem -= 1; x ^= m[i & (2^k-1)]; i += 1; until rem == 0
```

There `i = n - rem < n < 2^k <= msize`, so the access leaves out its
mask: one `MXOR x, [ri]` (`Compiled::unmasked`; an exchange keeps its
mask). The tracker is not
trusted: its facts (`Compiled::facts`: `i + rem == n`, `rem != 0`,
`rem <= n`, `n < 2^k` at the loop head) are claimed and proved by the
simulation certificates. The emulator refuses a store whose masked bits
are not 0. A registers-only layout keeps its contract when an access is
unmasked; with none it compiles as before. `crc32::checksum` at cap 43
under `[!63, MAX, ...]` takes 2,838 PISA-T steps (3,046 plain).

`compile` first tries the registers-only layout. When the variables or a
statement's temporaries do not fit, it emits the spilled layout once to
count the temporary slots, then again with the frame that holds them.

## Instruction selection

The code of every straight-line operation is a lowering rule's template:
`rules::RULES`, the one table of rules, each with its R-MIR meaning. The
backend records the rule instances of each statement and condition code
it emits (`Compiled::steps`, with the asm label `Target::step` where the
code starts); recant-smt proves each rule once and checks every program
against its steps (its README, The structural backend check).

The table in `select` gives every case. In short, following the PISA-T
column of `spec/lang/README.md`: `ADD`/`SUB` for a variable operand,
`ADDI` for a literal that fits, `MAC` for `x += y * z` and `NEG; MAC; NEG`
for `x -= y * z`, `XOR`/`XORI`, `ANDX`/`ORX`/`SLLX`/`SRLX`/`SLTUX` for
`x ^= y & z`, `y | z`, `y << k`, `y >> k`, `y < z`, `ROTL`/`ROTR` for a
literal amount. Sums, differences and exclusive-ors are split into their
parts with no temporary, and so is `x ^= a | b` when no bit can be 1 in
both `a` and `b` (`a | b = a ^ b`; a rotation idiom or a byte swap, #751).
An AND-NOT `x ^= a & (y ^ u32::MAX)` is `XOR x, a; ANDX x, a, y`
(`a & !y = a ^ (a & y)`), with no temporary for `!y`, and
`(u ^ u32::MAX) & (y ^ u32::MAX)` is `u32::MAX ^ u ^ y ^ (u & y)`
(SHA-256's `Ch`, #760).
`!a` is `a <ᵤ 1` (`SLTUX` with a temporary 1),
`a == b` is `!(a ^ b)`, `!!a` and `!(a == b)` are `0 <ᵤ u` (`SLTUX` from
r0). A rotation by a variable amount is the per-bit sequence of
`spec/core/README.md` (nine instructions per amount bit, with a
`BNZ`/`CBNZ` pair around `ROTL x, 2^i`), one rule (`rotlv`, `rotrv`), so
spill moves never come inside it. A 32-bit literal that does not fit an
immediate is built in place: `ROTL x, 16; XORI x, hi; ROTR x, 16` (rule
`xorhi`), then `XORI x, lo`.

## Control flow

The `flow` module documentation states the scheme. Every piece of
control-flow code (the branch pairs and their far forms, the call sites,
the entry and exit code, `main`'s stack start and end) is an instance of a
template of `rules::flows::FLOWS`, the rule table's other part, and the
backend records each instance (`Compiled::flows`) for recant-smt's
structural check. In short:

- The blocks of a procedure are laid out in R-MIR order (the `begin` block
  first), except that canonical lowered `if` diamonds (forward or inverted)
  defer one arm out-of-line to the end of the procedure (`then` when
  `!prefers_negate`, so `else` falls through with `negate = false`; `else`
  when `prefers_negate` — i.e., `a == b` or `!e` other than `!!e` and
  `!(a == b)` — or on a forward `if` whose entry is a nonzero literal
  (`regs::single_trip`) and whose join `prefers_negate` (#2211), so `then`
  falls through with `negate = true`, #692), and
  a loop that runs once (its exit condition or its top's entry assertion
  a nonzero literal, as in recant-lift's one-iteration mark and its
  inverse) defers its return part, whose back edge never completes, so
  its exit label falls through (#743); so does a loop whose exit
  condition is `a == b` with no zero side (`select::is_nonzero_eq`) when
  its exit block follows the return part, so its exit tests `a ^ b`
  (#770), and, in a memory module only (`Layout::stops`), one whose exit
  condition is `v == 0` (`select::is_zero_eq`), so its exit branches on
  `v` directly (#784; words-only modules keep their order). `flow::order`
  holds this layout. A label whose landing block comes
  right after its jumping block falls through and has no instruction;
  every other label is a branch (`BNZ` or `BRA`) and a come-from (`CBRA`
  or `CBNZ`) that share the offset.
- A conditional jump (`if` entry condition, loop exit condition) computes
  `X` (the condition, or its negation when the true label falls through;
  the negation of a literal `k` is the literal `k == 0`, so `!1` is no
  code, #743) into the condition register and branches with `BNZ`. Both
  landings clear the register with the inverse of `X`'s code. When `X`
  is equivalent in nonzero-ness to a single resident store variable (`v`,
  `!!v`, `!(v == 0)`, `!(0 == v)`, or negated `!v`, `v == 0`, `0 == v`),
  the branch and its come-from test that variable's register directly and
  omit the condition compute/clear code (#692; in memory modules too,
  #784, where a parked variable stops the branch with `TPark`). An `X`
  of `!(a == b)` with no zero side (`select::match_branch_ne`, the
  `xor_not` boundary) is computed as `a ^ b`, its two parts in turn
  (`XOR c, a; XOR c, b`, no `SLTUX` and no temporary): it is nonzero
  exactly when `X` holds (#769).
  An `until a == b` exit is laid out to fall through (above), so its `X`
  is `!(a == b)` too.
- A conditional entry (`if` exit assertion, loop entry assertion) is a
  `CBNZ` on the condition register (or directly on a resident variable's
  register, #692, #784), which both predecessors compute
  before they transfer: `X` is nonzero exactly when control comes by the
  label that jumps. When neither predecessor falls through, a `CBRA` stub
  before the `CBNZ` takes the second one.
- A threaded block (#791, `flow::thread`): R-MIR forbids a conditional
  jump straight to a conditional entry, so a loop's back edge (or an empty
  `if` arm) is an empty block between them. In a memory module
  (`Layout::stops`), where both forks branch on a resident register
  directly and neither label is far, that block emits no word and no
  label, and the jump's `BNZ c` names the entry's `CBNZ d` (one
  `cond-pair` flow instance, asm labels `P_sL` of the block's head label
  and `P_tM` of its tail label):

  ```text
  P_sL: BNZ c, P_tM      ; the fork's tail (was: BNZ c, P_tL)
  P_tM: CBNZ d, P_sL     ; the entry's head (was: CBNZ d, P_sM)
  ```

  The `CBRA` and `BRA` of the block are gone: 2 control steps fewer per
  pass. `crc32::checksum` at cap 43: 3,146 -> 3,046 PISA-T (control 214
  -> 114). `crate::size` emits again the blocks next to a block that may
  be threaded when either changes. Words-only modules keep their code:
  `energy.lock` and the stored gcd trace do not change.

For the lowered constructs this gives:

| Construct | Code |
|---|---|
| `if c then t else f fi d` | `X := !c; BNZ X → else`; then-arm: `X := !c` cleared (it is 0), …, `X := d; BRA → join`; else-arm: `CBRA; X := !c` cleared, …, `X := d` (falls through); join: `CBNZ X; X := d` cleared |
| `from a do b loop r until c` | `X := !a` (falls into the top); top: `CBNZ X` (a jump comes from the back edge), `X := !a` cleared; `b`; `X := c; BNZ X → after`; `r`: `X := c` cleared (it is 0), …, `X := !a; BRA → top`; after: `CBRA; X := c` cleared |

The loop top is the `CBNZ` on `!a` of `spec/lang/README.md`; the exit is a
`BNZ` on `c` to the code after the loop, with `r` laid out after the exit.

Each block's own code starts at the asm label `Target::body` (`pI_bK` for
block K of the target's R-MIR code): after its head's code, where BR and
every register but the variables' homes, r30 and r31 are 0. The labels
cost no instruction. They, and the entry, exit and call-site labels
(`Target::entry`, `Target::exit`, `Target::site`, the one statement of
each name), are the cut points of recant-smt's simulation certificates.

## Long branches

`BNZ` and `CBNZ` have 16-bit offsets (`recant_emu::isa::OFF16_BITS`), and
`BRA` and `CBRA` 26-bit ones. In the near form, a label that a
conditional jump takes is a `BNZ` paired with the landing's `CBRA`, and a
label that a conditional entry takes is the jump's `BRA` paired with a
`CBNZ`. A label whose pair does not fit takes a far form (`far`), which
keeps the conditional instruction and its come-from or branch 2
instructions apart and crosses the distance with a `BRA`/`CBRA` pair:

| Far label | Code |
|---|---|
| conditional jump | `n: BNZ X, h`; the other label's `BRA` (or `k: BRA f`); `h: CBRA n`; `s: BRA t` (far); (`f: CBRA k`) |
| conditional entry | (`k: BRA f`); `t: CBRA s` (far); `n: BRA h`; the other label's `CBRA` stub (or `f: CBRA k`); `h: CBNZ X, n` |

The parts in parentheses are there when the other label falls through:
the `k`/`f` pair takes that path past the hop. The landing's `CBRA` (a far
jump) and the jump's `BRA` (a far entry) do not change. Every pair is
still a branch and its come-from with one offset, so the code retraces
exactly both ways. A false assertion still stops on the condition
register: forward on the `CBNZ` (both paths reach it, the far one by
`n`'s `BRA` with BR set), backward on the `BNZ` (the far path comes back
to it by `h`'s branch, the other path falls into it).

`long::fixpoint` chooses the far labels: it emits the program, reads each
near pair's distance from the labels (`recant_emu::asm::labels`), makes
the labels that do not fit far, and emits again until no label is added.
A program whose pairs all fit is emitted once, as before: its code does
not change.

A far label works in any code. A call or return offset (`ADDI r31`) is 16
bits; a call past it takes the long form (Long calls). A procedure's own
exit offset has no long form: a procedure longer than about 32 K
instructions is `Error::TooFar` (Open design point 9).

## Long calls

A near call adds `entry - site` to r31 before its `SWAPBR` and
`exit - site` after it, each with one `ADDI` (Calls and uncall). When
either offset does not fit a signed 16-bit immediate, the call is long
(`long`): `call-up` when the callee lies after the site, `call-down`
before it, in the one template table (`rules::flows::FLOWS`). With `k` a
multiple of the chunk `n` (`rules::flows::CHUNK`, 32767; `k / n` chunks):

```text
    ADDI r31, n                ; k / n times (call-down: -n)
    ADDI r31, entry - site - k ; call-down: + k
site: SWAPBR r31
    ADDI r31, exit - entry     ; the callee's own exit offset
    ADDI r31, entry - site - k
    ADDI r31, n                ; k / n times
```

Going out, r31 is 0 and becomes `entry - site` at the `SWAPBR`, as in
the near call. Coming back, the return `SWAPBR` leaves `site - exit` in
r31, and the code after the site adds `exit - entry`, the rest and the
chunks: `exit - site` in all, so r31 is 0 again. Only r31 changes and
only by `ADDI`, so the code runs backward as exactly, and the link
discipline of R-CALL holds both ways. No other register, no data word and
no new instruction is used; `exit - entry` already fits, because the
callee's exit code needs it. A template line `{k}* ins` is `ins` written
`k / n` times (`FlowInst::piece_with`).

`long::fixpoint` makes a call long, with the fewest chunks whose rest
fits, when its offsets do not fit as it is, together with the far labels
(Long branches), until neither is added. Code only grows, so a distance
and a call's chunks only grow, and this ends. `compile` checks each long
call's rest again. A program whose calls fit is emitted as before, byte
for byte. Its two stretches (to the `SWAPBR`, and after it) are proved of
each placed instance by recant-smt (`backend_link`); the simulation
certificate runs the long call's words too.

## Calls and uncall

`main` starts at program index 0 and ends with the `HALT` labelled
`main_halt`. Each procedure the program can reach is emitted after it, in
the direction it is reached: `pI` runs procedure I forward, `pI_inv` runs
the statically inverted code (`recant_mir::invert::proc`, core.bend's
`inv`: the block order reversed, each block's head and tail swapped, `+=`
and `-=`, `rotl=` and `rotr=`, `call` and `uncall` exchanged). So
`uncall p` is a call of `p_inv`, and `uncall p` inside `p_inv` is a call of
`p`. No procedure is entered by falling through: `main` ends with `HALT`
and every procedure ends with its return `SWAPBR`.

A call site is exactly R-CALL's: `ADDI r31, entry - site; site: SWAPBR
r31; ADDI r31, exit - site`. The entry is `SWAPBR r31`, the exit `ADDI r31,
exit - entry; NEG r31; exit: SWAPBR r31`. A procedure that calls saves its
link in the next stack slot after its entry (`ADDI r30, 1; EXCH r31,
[r30]`) and takes it back before its exit (`EXCH r31, [r30]; ADDI r30,
-1`), so recursion works; `main` is never called and needs no slot. The
data memory has `regs::DATA_WORDS` words; a recursion deeper than that
stops with `TMem`.

## The data memory

`compile_mem(c, msize)` compiles for a core data memory of `msize` words
(core R-MEM: addresses 0 .. `msize`), held in PISA-T data words 0 ..
`msize`. Word `msize`, the frame, its temporary slots and the stack lie at
or above `msize` (`regs::Layout::with_memory`): when `main` calls a
procedure, `main` starts with `ADDI r30, msize + F` and ends with `ADDI
r30, -(msize + F)` whenever that is not 0, so the stack starts past both; a
leaf `main` omits both and ends with `HALT` (#689). No address below `msize` reaches
them. `msize` plus the frame is at most `regs::MAX_BASE` (32767, the
16-bit stack start), else `Error::TooMuchMemory`. A run's flat store
(`recant_mir::interp::run`: the variables, then the memory) is what
`Compiled::load` loads and `Compiled::store` reads.

| Statement | Code (rule) |
|---|---|
| `x <=> m[e]`, `x ^= m[e]`, `e` proven below `msize` (`flow::mem::proven`) | `EXCH x, [ra]`, `MXOR x, [ra]` (`exch`, `mxor`), `ra` computed in a zero temporary and uncomputed after |
| `x <=> m[e]`, `x ^= m[e]`, any other `e` | the guarded access (`exch-guarded`, `mxor-guarded`), `ra` the register of `e` when `e` is a variable, else a temporary computed before and uncomputed after |
| `park x`, `parkz x`, `wake x`, `wakez x` | `PARK x`, `PARKZ x`, `WAKE x`, `WAKEZ x` |
| `burn x` | `BURN x; BURN w`, `w` a zero temporary (Burn below) |

**The bounds guard.** With `t` and `m` zero temporaries (the selection's
next two, `select::Sel::mem`):

```text
    XORI m, msize
    SLTUX t, ra, m      ; t = 1 when ra <u msize
    BNZ t, 4            ; in bounds: over the trap stub
    ADDI t, -1          ; trap stub: t = 0xFFFFFFFF
    EXCH x, [t]         ;   TPark if x is parked, else TMem
    ADDI t, 1
    CBNZ t, 4
    EXCH x, [ra]        ; the access (MXOR for x ^= m[e])
    BNZ t, 4            ; the second trap stub, the same five lines
    ADDI t, -1
    EXCH x, [t]
    ADDI t, 1
    CBNZ t, 4
    SLTUX t, ra, m      ; t = 0 again
    XORI m, msize
```

This is the core README's trap-stub form (`SLTUX t, a, rm`, a branch to a
trap stub when `t` is 0, `SLTUX t, a, rm` again to clear `t`), with what
PISA-T needs around it. PISA-T has no branch on zero, so the `BNZ` on
`t` = 1 jumps over the stub and control falls into it when `t` is 0. The
stub enters with `t` = 0 from either side and makes `t` 0xFFFFFFFF, past
the end of every data memory the backend makes, so its `EXCH` stops in
both directions: first the operand check (`TPark` when `x` is parked, the
core's `SParked` before `SMem`), then `TMem`. A backward run meets the code
in reverse, so the access comes before the first stub; the second stub
is the backward run's check before the access. Every path is a branch and
its come-from with one offset, as the rotation by a variable is
(`rotlv`), and the stub template is the `trap_stub!` macro of `rules`, so
spill moves never come inside. It is 15 instructions with the access.

**When it is left out** (`flow::mem::proven`): when `e` is a literal below
`msize`. Every run then addresses the same word, inside the memory, so
the guard could never stop. Every other address is guarded, however it is
computed (`x <=> m[a & 3]` too). A branch-free guard is not used: the one
proposed on #315 was unsound for addresses near 2^32.

## Park and burn

A park flag is a register's (PISA-T): a variable that is parked or woken
must be in a register. A module that parks or wakes a variable in the
frame is refused (`Error::Unsupported`); a burn of a frame variable
compiles (`BURN` on its pool register, which goes back to its word as 0).

**Parked variables.** In a module that parks or wakes
(`regs::Layout::parks`), each statement's and condition's code names every
variable in a register that it reads or writes (one in the frame is never
parked) on every path through it: PISA-T traps
(`TPark`) only on an instruction that names a parked register, and the
core stops (`SParked`) on any statement or condition that reads or writes
one. Code that would not name a variable on every path (`op::Op::named`:
`x += 0`, `x ^= y << 32`, an address `y >> 40`, and `x rotl= y`, whose
`ROTL x` each clear bit of `y` skips) starts with `XORI v, 0` for it
(`select`, Parked variables). A call names
no variable, as the core's call reads no park flag; the callee's code
traps where the core stops.

**Stop before any effect (#347).** The core's statement that stops does
so before any effect, so the code names each variable it reads before
its first write of another variable (a forward run meets that one first)
and again after its last (a backward run meets that one first):
`x += y + z` is `XORI z, 0; ADD x, y; ADD x, z; XORI y, 0`, and with `z`
parked a forward run traps before `ADD x, y` (backward, with `y` parked,
before `SUB x, z`). The statement's target needs no such check: only an
instruction that names it writes it. A statement of one instance (each
memory, park and burn statement, `x += y`, `x += y * z`) names every
variable at its write, so it gets none; the address of a guarded access
gets them like any operand (`x <=> m[a + (b >> 40)]` checks `b` first and
last). A variable in the frame gets no check: it is never parked, and
its check would cost spill moves too. Putting the instances in another
order is never shorter for two in `Mode::Uncompute` (each end still
misses the other's operands), and only can be for three or more when an
instance that names more sits in the middle; in `Mode::Keep`, computing
every temporary first can name more before the first write (no parking
program of the suite reaches `Mode::Keep`). Checks are one instruction
each. Costs: nothing on the memory examples or a module
that never parks (byte-identical), 2 for a two-operand sum or exclusive
or, 4 for `x -= y * z` (`NEG x` comes before the `MAC`; a temporary
`y * z` would be 5 instructions, not 7, and is left for when a program
needs it).

**Burn.** `burn x` is `BURN x; BURN w` with `w` a zero temporary.
Forward, `BURN w` changes nothing (`w` is 0 before and after). Backward,
it is the first horizon the run meets, so a backward run stops there with
`THorizon`, the core's `SHorizon` for the inverse of `burn`, whatever `x`'s
flag (double-fault (b), Stops). The inverse of `burn` (`Unburn`, in the
statically inverted code of an `uncall` of a procedure that burns) is
refused: no PISA-T instruction stops a forward run with `THorizon`.

## Stops: fuel, budget and assertions

PISA-T has no fuel and no iteration budget. A compiled program is
core.bend's `exec` with unbounded fuel and budget:

- **Finished runs.** A run that finishes in R-MIR (and core.bend) with
  some fuel and budget finishes on the emulator with the same store: the
  emulator takes the same path, and fuel and budget only ever stop a run.
  The one bound is the stack: a run that needs more than
  `regs::DATA_WORDS` − 1 active calls of procedures that call at once
  stops with `TMem` (word 0 is never used).
  Forward it stops with `THalt` at `main_halt`; backward from `main_halt`
  it stops with `TPc` at program index 0 (`exec::Outcome::Done`). Every
  other register, BR and every data word but the frame's variable words
  are 0 at both.
- **`SAssert`.** A false `if` exit assertion or loop entry assertion stops
  the emulator with `TCome` (`exec::Outcome::Assert`), at the same point of
  the run, with the machine as before the step. Forward, the trap is on
  the conditional entry's `CBNZ` on the condition register (a nonzero `X`
  with BR = 0, or a zero `X` with BR set). Backward, it is on the `BNZ` of
  the conditional jump that the inverse program has as its entry (the
  recomputed `X` does not match BR). From the trap, the emulator runs back
  to the start.
- **`SFuel`.** A run that stops for lack of fuel or budget has the outcome
  of the same run with more fuel: it finishes or stops with `SAssert` as
  above, or never ends (a loop that never exits runs into the host's step
  limit; a recursion that never ends stops with `TMem` when the stack
  passes the data memory).
- **`SCheck`** cannot happen on a checked module (core law L3).
- **The memory and park stops**, each the trap `Compiled::core_stop`
  maps it to, in both directions (`tests/memory`). `TMem` is `SMem` only
  on a trap stub's `EXCH`, which `core_stop` finds by its position (each
  guarded rule instance's stub lines, `Compiled::stubs`), never by the
  address; any other `TMem` is the stack past its end:

  | Core stop | Emulator, forward | Emulator, backward |
  |---|---|---|
  | `SMem` | `TMem` on the guard's trap stub (the first stub) | `TMem` on the second stub |
  | `SParked` | `TPark` on the first instruction that names the parked register (an `XORI v, 0`, the access, the stub's `EXCH`, a `WAKE` in the other mode) | the same, in the code run backward (`PARK`/`PARKZ` run backward wake) |
  | `SNull` | `TNull` on `PARKZ` or `WAKEZ` of a nonzero register | `TNull` on `WAKEZ` or `PARKZ` run backward |
  | `SHorizon` | none: the inverse of `burn` is refused in forward code | `THorizon` on the burn's `BURN w` |

  The stop is the same, and the machine at it is the core's before the
  stopping statement (Stop before any effect): each variable in a
  register, its word and flag; each in the frame, its frame word, or, for
  one the statement reads or writes, that word 0 and the word in a pool
  register (the code swapped it out); and the program's memory. The
  temporaries and the condition register may differ: they are not the
  core's state, and the back run from the trap retraces them, to the
  start or to a horizon the run passed. A
  recursion past the stack is `TMem` too (Finished runs).
- **Double-fault (b).** The core's inverse of `burn x` stops with
  `SHorizon` without reading `x`'s flag; PISA-T's backward `BURN x`
  checks the flag first (`TPark`). The backend makes the core's stop: the
  backward run meets `BURN w` (never parked) before `BURN x` (Burn). This
  costs one instruction per burn and no erasure (`w` is 0), and keeps the
  stop table exact, which a hardware difference would not.
- **Double-fault (a)** (aliasing and a parked operand) cannot happen in a
  checked module (`wf`).

## Tests

Every emulator run has a hard step limit. The tests print the outcome
counts; they bound them rather than restate them.

- `tests/emulator.rs`, examples: every `// run:` line of
  `spec/lang/examples` (read with `recant_syntax::runs`, the one source of
  the results). R-MIR gives the stated outcome. A line that finishes runs
  on the emulator forward to `HALT` with the stated store, then backward
  from `main_halt` to the start, and `recant_emu::check` checks that the
  back run retraces the run step for step to the exact start machine. A
  line that stops with `SAssert` stops the emulator with
  `Outcome::Assert`, and the back run from the trap retraces to the start.
  A line that stops with `SFuel` is compared as R-MIR runs it at fuel and
  budget 64. The compiled examples also show the stated selection (`MAC`,
  `NEG; MAC; NEG`, `ROTL`, `SLTUX`, the loop top's `CBNZ`, the inverted
  procedure of `uncall`).
- `tests/emulator.rs`, generated programs: the deterministic generator of
  `recant-mir`'s tests (`crates/recant-mir/tests/support/mod.rs`, included
  by path, so there is one generator), 500 programs with two stores each.
  R-MIR runs each store forward and backward at the case's fuel and budget
  plus 12, and a run that stops with `SFuel` again at 64. Each finished
  R-MIR run and each `SAssert` must match the emulator, forward from index
  0 or backward from `main_halt`, as for the examples (same store and back
  to the start; or `Outcome::Assert` and a step-for-step retrace). Each
  program is compiled twice: as lowered, and with the blocks of every
  procedure shuffled (R-MIR block order is layout only), which exercises
  the `BNZ` + `BRA` tails and the `CBRA` stubs.
- `tests/emulator.rs`: literals at the edges of `ADDI` and `XORI`, in
  updates and in uncomputed temporaries, and shifts by 31 and 32; a rotation by a variable amount
  for amounts that set no bit, each bit, all bits and higher bits; both
  directions.
- `tests/emulator.rs`: the generated programs again with 30 unused
  variables in front, so every variable they use lives in the frame (200
  programs, two stores each, both directions; loops, calls, recursion and
  `uncall`); the unused ones hold nonzero words that must come back.
- `spec/lang/examples/spill_call.rc`: thirty variables across nested
  calls, so main's callee saves its link on the stack above the frame; its
  run lines hold on the emulator like every example's, and it has backend
  certificates (crates/recant-smt).
- `tests/memory`: in every emulator run, no `EXCH` or `MXOR` runs with
  an address at or past `msize` but a spill move (r29), the call stack
  (r30) or a trap stub's `EXCH` (by position); at each `SMem` and
  `SParked` stop every data word but the frame's, and at `SMem` every
  variable register, is as before the statement. At every stop, each
  variable holds the R-MIR state before the stopping statement
  (`recant_mir::interp::run_before_stop`, #332): in a register, its word
  and park flag; spilled, its frame word, or, when the statement reads
  or writes it, that word 0 and the word in a register that is no
  variable's home (its code swapped the word out), as #334's simulation
  certificates state it. A statement that stops checks its operands
  before any effect (#347, `tests/memory/first.rs`, a frame target
  included). An
  R-MIR step stops before any effect, so only a call that stops in its
  callee is let off, for the variables the callee can write (its static
  footprint through its own calls). Code moved above a statement that
  stops is caught (`tests/memory/moved.rs`). Every run line of
  `spec/lang/examples/memory` (11
  procedures in 9 examples), compiled with its line's `msize`: R-MIR gives
  the stated outcome, and the emulator gives R-MIR's (end words and park
  flags, or the stop of the table above) from the start forward and
  backward, and from each finished end back the other way, each run
  retracing step for step. The stop table, one program per stop and
  direction. The guard at addresses 0, 3, 4, 5, 2^31 − 1, 2^31, 2^32 − 5,
  2^32 − 4 and 2^32 − 1 with `msize` 4, both ways; a literal below
  `msize` unguarded, at `msize` guarded. Thirty variables with a memory of
  8 words: the frame and the stack above `msize`, through a call and an
  uncall. Double-fault (b). The parked variables code would not name. The
  refusals (an `uncall` of a burning procedure, a park in the frame, a
  memory past `regs::MAX_BASE`).
- `tests/limits.rs`: 28 variables stay in registers, 29 spill and run as
  in R-MIR both ways; `regs::MAX_VARS` variables compile and run with the
  last in the frame's last word, one more is `TooManyVariables`; two
  temporaries with one register left spill, from an update and from an
  `if` condition, and with one variable fewer the code is not spilled; an
  expression 40 deep in a recursive procedure, called and uncalled, with
  its variables in the frame, runs as in R-MIR both ways and the stack
  still holds 4095 calls above the frame;
  out-of-order `end` links and call arguments are `OutOfOrder`; a call or
  return offset of exactly 32767 is a near call that compiles and runs,
  one instruction more is a long call (`call-up`) that runs both ways; a
  procedure whose own exit offset is 32767 compiles, one instruction more
  is `TooFar`; the stack holds exactly
  `DATA_WORDS` − 1 calls (one deeper is `TMem`, where R-MIR finishes);
  every straight-line operation followed by its static inverse gives the
  registers back on the emulator; only an assertion's `TCome` reads as
  `Outcome::Assert`.
- `tests/far.rs`: a forward and a backward `BNZ`, and a forward and a
  backward `CBNZ`, at exactly 32767 or -32768 stay near and run as in
  R-MIR both ways; one instruction more takes the far form, which runs as
  in R-MIR both ways by both labels. An `if` laid out so that no label
  falls through has both far forms beside a stub. A far `CBNZ` whose
  far form pushes an `if` entry's `BNZ` from 32767 to 32768 makes it far
  in the fixpoint's second round. In the far forms, a
  false assertion stops with `Outcome::Assert` as R-MIR stops with
  `SAssert`, forward and backward, by either label. Near misses: each
  offset of a far label's instructions moved by one, either way, is
  caught on the emulator. The suite's `modexp16`
  (`crates/recant-lift`) is the first real program with far labels.

## What is refused

`Error::Unsupported` names what this backend does not compile: an
`Unburn` in forward code (Burn), and a park or wake of a variable in the
frame (Park and burn). For a program that uses the data memory or park
flags (`Compiled::uses_memory`), recant-smt's whole-run `backend` (both
directions) and `backend-back` certificates model the memory, the flags
and the stops (#332, recant-smt README), and so do its simulation backend
certificates, its structural check and the memory rules' lemmas (#334).

## Open design points

The owner did not decide these. The choices below can be reversed.

1. **Spilling.** Which variables stay in registers is store order, not
   use counts; the pool is at least `regs::POOL` (6) registers; the address
   register goes back to 0 after each statement, not across them;
   `Keep` mode is used only when `Uncompute` does not fit. Each is a cost
   choice, not a correctness one; the tests and certificates hold for any
   of them. Of the certified programs, only `spill_call.rc main` spills
   and calls, so only it covers the frame against the stack with a
   certificate (recant-smt README, open point 5).
2. **Layout.** R-MIR block order, so the loop exit is a `BNZ` on `c` to the
   code after the loop and `r` follows the exit; `spec/lang/README.md`
   sketches a `BNZ` on `!c` to `r`. Both are come-from pairs; the
   instruction counts differ by the `!`.
3. **Symmetric checks.** Both landings of a conditional jump uncompute `X`,
   even the one where it is already 0, so a backward run checks the
   inverse program's assertions with the same `TCome` as a forward run
   (two to a dozen extra instructions per conditional jump).
4. **Link save per procedure.** A procedure that contains a call saves its
   link once, at entry, not around each call site.
5. **Inverted code per direction.** A procedure reached in both directions
   is emitted twice (`pI`, `pI_inv`); the emulator's backward run of `main`
   runs the forward code backward instead, as PISA-T allows.
6. **Out-of-order links** are an error rather than a register permutation.
7. **Data memory size.** `regs::DATA_WORDS` words of stack; the program
   text sets it with `.mem`. A recursion deeper than that differs from
   R-MIR (`TMem`), as any finite machine must.
8. **The generator by path.** The random tests include recant-mir's test
   generator by its path instead of moving it to a shared crate.
9. **Program length.** A `BNZ`/`CBNZ` pair past its 16-bit reach takes
   the far form (Long branches), and a call past it the long form (Long
   calls); a procedure's own exit offset is checked, not lengthened: a
   procedure longer than about 32 K instructions is `Error::TooFar`.
10. **The bounds guard's cost.** Each guarded access builds `msize` in a
    temporary and has two trap stubs (15 instructions with the access);
    an address whose unsigned range (`flow::mem::expr_range`) lies below
    `msize` omits the guard (#490). A register that holds `msize` for the
    whole program or one shared stub per procedure on remaining guarded
    accesses is not used (#462).
