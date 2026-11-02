# PISA-T instruction set (v0.1)

This directory is the normative definition of PISA-T, the reversible machine interface of the Recant-Core (issue #28). v0.1 (#91) makes the two park states disjoint and adds `ROTL`, `ROTR` and `SLTUX` (opcodes 30–32). The definition is executable: `isa.bend` is both the specification and a reference machine. The core semantics (`spec/core`) compiles to it; the emulator (#29) and the backend (#30) implement it.

| File | Role | Who writes it |
|---|---|---|
| `isa.bend` | Machine state, instructions, forward and backward semantics, traps, encoding, steps. | Language and hardware designers |
| `LAWS.bend` | The laws of the instruction set, stated on `isa.bend`. | The owner. Agents do not change it. |
| `PROOF.bend` | Proofs of every law in `LAWS.bend`, for every machine state. | Agents |
| `DEFS.bend`, `DEFS_PROOF.bend` | The definition laws and their proofs. | Generated from `isa.bend` by `crates/recant-lawgen` (`scripts/generate/all.sh`); not edited by hand |

## Machine

- **Words.** W = 32 bits, two's-complement arithmetic modulo 2³², least significant bit first.
- **Registers** r0–r31. r0 always reads 0; an instruction that would write, swap or exchange r0 traps (`TZero`).
- **PC** (instruction index), **BR** (branch register, two's complement), **DIR** (direction).
- **Memories** (Harvard): program memory (encoded instruction words) and data memory, both indexed by a 32-bit address. An address past the end traps (`TPc`, `TMem`), so the physical size is a parameter of the machine, not of the ISA.
- **Park flags**, one per register: 0 = live, 1 = parked at the peak (`PARK`/`WAKE`), 2 = NullZero (`PARKZ`/`WAKEZ`, the register is 0). The two pairs are disjoint: `WAKE` needs flag 1 and `WAKEZ` needs flag 2, so a cross-mode wake (`WAKE` on a NullZero register, `WAKEZ` on a peak-parked one) traps (`TPark`). Any other flag value fails every check, so a flag always returns to its exact value.
- **Input stream** and **output log** for the I/O horizons.

## Steps [R-STEP]

| Direction | Step |
|---|---|
| forward (DIR = 0) | execute the instruction at PC, then PC := PC + Δ(BR) |
| backward (DIR = 1) | PC := PC − Δ(BR), then execute the backward form of the instruction at PC |

Δ(BR) = BR if BR ≠ 0, else 1 (#3 §3.1). A taken branch sets BR to its offset, so the next PC is its target; the come-from instruction at the target clears BR. Every instruction except a come-from, `SWAPBR`, `HALT` and the illegal opcodes requires BR = 0 (`TCome`). So a jump that lands anywhere else traps, except on `SWAPBR` (which accepts any BR: the calling convention relies on this, and a wrong jump onto a procedure entry is not caught) and on `HALT` or an illegal opcode (which stop with `THalt` or `TDecode`).

**Stops.** A step that stops, in either direction, returns the machine as it was before the step. So after a backward run stops at a horizon, the host can set DIR = 0 and resume forward: the horizon instruction then runs once, not twice.

Every instruction first checks that each register it names exists (`TReg`), then that none is parked (flag exactly 0; else `TPark`). Two exceptions skip the park test: forward `WAKE`/`WAKEZ` and backward `PARK`/`PARKZ` (whose backward forms wake). Those check the register's park state inside the instruction, after its `TCome` and `TZero` checks (flag 1 for `WAKE` and backward `PARK`, flag 2 for `WAKEZ` and backward `PARKZ`; any other value stops with `TPark`), so `WAKE` with BR ≠ 0 stops with `TCome`. Backward `WAKE`/`WAKEZ` (which park) require it unparked (flag 0).

## Instructions

`rd`, `ra`, `rb`, `rc`, `rs`: register fields. `imm16`: sign-extended for `ADDI`, zero-extended for `XORI`. `off16`/`off26`: sign-extended offsets. "Distinct" lists the operand pairs that must differ (`TAlias`).

| Op | Assembly | Forward | Backward | Distinct | Other traps |
|---|---|---|---|---|---|
| 0 | `HALT` | stop (`THalt`) | stop | | |
| 1 | `ADD rd, rs` | rd += rs | rd −= rs | rd, rs | |
| 2 | `SUB rd, rs` | rd −= rs | rd += rs | rd, rs | |
| 3 | `XOR rd, rs` | rd ^= rs | same | rd, rs | |
| 4 | `NEG rd` | rd := −rd | same | | |
| 5 | `ADDI rd, imm16` | rd += sext(imm) | rd −= sext(imm) | | |
| 6 | `XORI rd, imm16` | rd ^= zext(imm) | same | | |
| 7 | `ANDX rd, ra, rb` | rd ^= ra & rb | same | rd ∉ {ra, rb} | |
| 8 | `ORX rd, ra, rb` | rd ^= ra \| rb | same | rd ∉ {ra, rb} | |
| 9 | `MAC rd, ra, rb` | rd += ra · rb (low 32 bits) | rd −= ra · rb | rd ∉ {ra, rb} | |
| 10 | `SLLX rd, ra, sh` | rd ^= ra << sh | same | rd, ra | |
| 11 | `SRLX rd, ra, sh` | rd ^= ra >> sh (logical) | same | rd, ra | |
| 12 | `SWAP ra, rb` | exchange ra, rb | same | ra, rb | |
| 13 | `CSWAP rc, ra, rb` | if rc ≠ 0: exchange ra, rb (Fredkin) | same | ra, rb; rc ∉ {ra, rb} | |
| 14 | `EXCH rd, [ra]` | exchange rd and mem[ra] | same | rd, ra | `TMem` |
| 15 | `MXOR rd, [ra]` | rd ^= mem[ra] | same | rd, ra | `TMem` |
| 16 | `BNZ rs, off16` | if rs ≠ 0: BR := off | come-from of `CBNZ` | | `TCome` |
| 17 | `CBNZ rs, off16` | come-from: rs ≠ 0 requires BR = off, then BR := 0; rs = 0 requires BR = 0 | branch of `BNZ` | | `TCome` |
| 18 | `BGTZ rs, off16` | if rs > 0 (signed): BR := off | come-from | | `TCome` |
| 19 | `CBGTZ rs, off16` | come-from for rs > 0 | branch | | `TCome` |
| 20 | `BRA off26` | BR := off | come-from | | `TCome` |
| 21 | `CBRA off26` | come-from: requires BR = off, then BR := 0 | branch | | `TCome` |
| 22 | `SWAPBR rd` | exchange BR and rd | same | | |
| 23 | `PARK rd` | park rd at the peak: flag 0 → 1 | `WAKE rd` | | |
| 24 | `WAKE rd` | wake rd: flag 1 → 0 | `PARK rd` | | `TPark` |
| 25 | `PARKZ rd` | park rd as NullZero: flag 0 → 2 (rd must be 0) | `WAKEZ rd` | | `TNull` |
| 26 | `WAKEZ rd` | wake rd: flag 2 → 0 (rd must be 0) | `PARKZ rd` | | `TPark`, `TNull` |
| 27 | `BURN rd` | rd := 0 (priced erasure) | horizon | | |
| 28 | `IN_EXCH rd` | rd := next input (rd must be 0) | horizon | | `TNull`, `TIn` |
| 29 | `OUT_COMMIT rs` | append rs to the output log | horizon | | |
| 30 | `ROTL rd, sh` | rd := rotl(rd, sh) | `ROTR rd, sh` | | |
| 31 | `ROTR rd, sh` | rd := rotr(rd, sh) | `ROTL rd, sh` | | |
| 32 | `SLTUX rd, ra, rb` | rd ^= (ra <ᵤ rb ? 1 : 0) | same | rd ∉ {ra, rb} | |
| 33–63 | | illegal (`TDecode`) | | | |

**Rotations.** `ROTL` moves bit i to bit (i + sh) mod 32 and `ROTR` moves it back, in place, with no ancilla: a constant rotation is a wire permutation. sh = 0 is allowed and is the identity (it still checks BR, r0 and the park flag). They cover the constant rotations of ChaCha20 and SHA-256 that `SLLX`/`SRLX` could only build out of place.

**Unsigned compare.** `SLTUX` computes the unsigned `<` of core.bend's `ELt`. After `ADD ra, rb` (ra := ra + rb mod 2³²), the carry out is (ra <ᵤ rb), so `SLTUX rc, ra, rb` with rc = 0 gives it for multi-word addition.

**Write targets** (rd, both registers of `SWAP`, and ra, rb of `CSWAP`) must not be r0. A come-from is the backward form of its branch and the branch is the backward form of its come-from, so a branch pair retraces exactly in both directions.

**Horizons** (`BURN`, `IN_EXCH`, `OUT_COMMIT`) run forward only: a backward step onto one stops with `THorizon`, so a program reverses up to its last horizon and no further. They are the I/O epoch boundaries and the priced erasure of #3.

## Encoding [R-ENC]

32 bits, least significant first. The opcode is in bits 26–31. Field positions:

| Field | Bits |
|---|---|
| F1 | 21–25 |
| F2 | 16–20 |
| F3 | 11–15 |
| sh | 6–10 |
| imm16 / off16 | 0–15 |
| off26 | 0–25 |

| Opcodes | F1 | F2 | F3 | Other fields |
|---|---|---|---|---|
| `ADD`, `SUB`, `XOR` | rd | rs | 0 | bits 0–10 = 0 |
| `NEG`, `SWAPBR`, `PARK`, `WAKE`, `PARKZ`, `WAKEZ`, `BURN`, `IN_EXCH` | rd | 0 | 0 | bits 0–10 = 0 |
| `OUT_COMMIT` | rs | 0 | 0 | bits 0–10 = 0 |
| `ANDX`, `ORX`, `MAC` | rd | ra | rb | bits 0–10 = 0 |
| `SWAP` | ra | rb | 0 | bits 0–10 = 0 |
| `CSWAP` | rc | ra | rb | bits 0–10 = 0 |
| `EXCH`, `MXOR` | rd | ra | 0 | bits 0–10 = 0 |
| `SLLX`, `SRLX` | rd | ra | 0 | sh in 6–10, bits 0–5 = 0 |
| `ROTL`, `ROTR` | rd | 0 | 0 | sh in 6–10, bits 0–5 = 0 |
| `SLTUX` | rd | ra | rb | bits 0–10 = 0 |
| `ADDI`, `XORI` | rd | 0 | | imm16 |
| `BNZ`, `CBNZ`, `BGTZ`, `CBGTZ` | rs | 0 | | off16 |
| `BRA`, `CBRA` | | | | off26 |
| `HALT` | | | | bits 0–25 = 0 |

Every bit not named is reserved and must be 0: a word decodes only if it is the canonical encoding of its instruction (re-encoding the decoded instruction gives the word back); any other word decodes as illegal (`TDecode`). This keeps the reserved bits free for v1.

## Calling convention [R-CALL]

r31 is the link register and is 0 between calls. A call site p jumps to the procedure entry c with `SWAPBR`; the procedure saves the offset at entry and jumps back to p on exit e; the call site's `SWAPBR` runs a second time and stops the return jump:

```
caller:  ADDI r31, c − p     ; offset to the entry
     p:  SWAPBR r31          ; call: BR = c − p, r31 = 0
         ADDI r31, e − p     ; after the return: r31 = 0 again
callee:
     c:  SWAPBR r31          ; entry: BR = 0, r31 = c − p
         ...                 ; body (must not change r31)
         ADDI r31, e − c     ; r31 = e − p
         NEG  r31            ; r31 = p − e
     e:  SWAPBR r31          ; return: BR = p − e, r31 = 0
```

The procedure is entered only by a jump: the code before c must not fall through into it. The same procedure can be called from any number of sites. Each offset `ADDI` reaches ±32 K instructions. Uncall (running a procedure backward) is compiled as statically inverted code in v0.

**Nested calls and recursion.** r30 is the stack pointer, and the stack slots above it are 0. A body that calls saves its link in the next slot, which leaves r31 at 0 for the inner call, and takes it back afterwards:

```
         ADDI r30, 1         ; next slot (it holds 0)
         EXCH r31, [r30]     ; slot = link, r31 = 0
         ...                 ; the inner call, as above
         EXCH r31, [r30]     ; r31 = link, slot = 0
         ADDI r30, -1
```

## Laws proven for every machine state (131)

| Law | Statement |
|---|---|
| **`fwd_then_bwd`** | For every machine state whose next instruction is not a horizon, a forward step followed by a backward step gives back the state; a stopped forward step stays stopped. No premise on the state: the run-time checks make every instruction reversible. |
| **`bwd_then_fwd`** | For every machine state, a backward step followed by a forward step gives back the state. |
| **`horizon_bwd`** | A backward step onto a horizon stops with `THorizon`. |
| **`decode_encode`** | Decoding an encoded instruction gives it back, for every instruction and every field value (the canonical check passes on every encoding). |
| **Examples** (`example_runs`, `example_back`, `example_call_runs`, `example_call_back`, `example_nest_runs`, `example_nest_back`) | A come-from loop that sums 5..1 (21 steps), a program that calls one procedure from two sites through `SWAPBR` (19 steps), and a nested call that saves its link on the stack (23 steps) run forward to the stated state and backward to the start. |
| **Definition laws** (`*_def`, 121, in `DEFS.bend`) | The equations of every definition of `isa.bend`, one per case, generated by `crates/recant-lawgen` and proven by evaluation in `DEFS_PROOF.bend` (which `PROOF.bend` imports, so the check covers them). A stale law fails the check (and `scripts/generate/all.sh --check`), and regenerating makes it pass, so the definition laws are a reviewed record: a change to an instruction, a check, the encoding or a step shows up as a diff of `DEFS.bend` that a reviewer reads. `LAWS.bend` imports `DEFS.bend`, so the definition laws cannot drop out of the check without an edit of the owner's file. |

The proof of the two step laws splits on the instruction. The 18 plain instructions (ALU, rotations, compare, swaps, memory) share one guard in both directions and an effect with its undo (`guard`, `apply`, `unapply`), so their proofs are a generic lemma plus four small facts per opcode. For branches and park instructions, the backward body of each opcode is the forward body of its partner, so the same lemmas serve both directions.

## Checking

```bash
scripts/laws/check.sh            # fast check (about 1 s for spec/isa)
scripts/laws/check.sh --verdict  # also checks with Bend's Lean-proven kernel (about 9 s)
scripts/generate/all.sh          # regenerate DEFS.bend and DEFS_PROOF.bend after editing isa.bend
scripts/generate/all.sh --check  # fail if they are stale
```

## Deferred to v1

- An in-program direction flip (`REV`/`RBRA`). In v0, DIR is set by the host, and uncall compiles to inverted code.
- Cost annotations for the energy model (#24, #36).
