# Recant core semantics (v0a)

This directory is the normative definition of the Recant core language (issue #7) and the machine-checked proof of its built-in laws (issue #56). The definition is executable: `core.bend` is both the specification and a reference interpreter.

| File | Role | Who writes it |
|---|---|---|
| `core.bend` | Syntax and semantics of the core: expressions, statements, the store, execution, inversion. | Language designers |
| `LAWS.bend` | The laws every core program satisfies, stated on `core.bend`. | The owner. Agents do not change it. |
| `PROOF.bend` | Proofs of every law in `LAWS.bend`, for all programs. | Agents |

## The v0a core

- **Values.** 32-bit words (`Word(32n)`, a list of 32 bits, least significant bit first). Arithmetic is modular, bit-exact and the same on every machine (law L9). A word is "true" when it is not zero.
- **Store.** One word per variable; variable `i` is position `i`. A well-formed program only names variables that exist (rule R-BND), so it never reads or writes past the end of the store.
- **Expressions** (rule R-EXP; read-only, evaluation never changes the store): literals, variables, `+`, `-`, `^`, `&`, `|`, logical not, `==` and unsigned `<` (the last three give 1 or 0).
- **Statements:**

| Statement | Core form | Rule | Meaning | Inverse |
|---|---|---|---|---|
| `skip` | `SSkip` | R-SKIP | no change | `skip` |
| `x += e`, `x -= e`, `x ^= e` | `SUpd{op, x, e}` | R-UPD | update `x` in place with the value of `e`, read before the update | the same update with the inverse operator (`+=` ↔ `-=`, `^=` ↔ `^=`) |
| `a; b` | `SSeq{a, b}` | R-SEQ | run `a`, then `b` | `inv(b); inv(a)` |
| `if c then t else f fi d` | `SIf{c, t, f, d}` | R-IF, R-IF-EXIT | the entry condition `c` picks a branch; the exit assertion `d` must be true after `t` and false after `f`, otherwise the statement **traps** | `if d then inv(t) else inv(f) fi c` |
| `x <=> y` | derived: `x ^= y; y ^= x; x ^= y` | R-SWAP | exchange `x` and `y` (well-formed when `x` ≠ `y`) | itself |

- **Well-formedness** (rule R-WF): `WF(n, c)` for a store of `n` variables requires, in every update `x op= e`, that `x` does not occur in `e` (R-UPD-WF: `x += x` would destroy information) and that every variable named is below `n` (R-BND). `WF` is a type: a value of `WF(n, c)` is the evidence.
- **Traps** (rule R-TRAP, law L3): a failed exit assertion gives the defined state `RTrap`. A trapped state stays trapped.

**Rule IDs** (for checker diagnostics, #11 and #34): R-EXP, R-SKIP, R-UPD, R-UPD-WF, R-BND, R-WF, R-SEQ, R-IF, R-IF-EXIT, R-TRAP, R-INV, R-SWAP. Each appears as a `[R-...]` tag at its definition in `core.bend`.

## Laws proven for every program

| Law | Statement | Proof |
|---|---|---|
| **L1 Reversibility** (`reversible`) | For every well-formed `c` and every state `st`: `exec(inv(c), exec(c, st)) == restored(exec(c, st), st)`. If `c` succeeded, its inverse gives back `st`; if `c` trapped, the state stays trapped. | `Laws.reversible` |
| **L3 Progress** (`progress`) | Straight-line code (no `if … fi`) never traps on a state that is not trapped. | `Laws.progress` |
| **Step laws** (`skip_step`, `upd_step`, `seq_step`, `if_step_true`, `if_step_false`) | What each construct does, including that an `if` whose branch succeeds and whose exit assertion matches **succeeds**. They pin the semantics: a `core.bend` that traps on every `if` or ignores updates fails them. | `Laws.*_step` |
| **Update effect and frame** (`upd_effect`, `upd_frame`) | An update of an existing variable applies its operator to that variable and leaves every other variable unchanged. | `Laws.upd_effect`, `Laws.upd_frame` |
| **Length kept** (`length_kept`) | A successful run keeps the number of variables, so a program well-formed for `n` variables stays in range. | `Laws.length_kept` |
| **Inverse** (`inv_inv`, `wf_inv`) | `inv(inv(c)) == c`, and the inverse of a well-formed statement is well-formed (needed for `uncall`). | `Laws.inv_inv`, `Laws.wf_inv` |
| **L3 No undefined behavior** | Every statement on every state gives a defined result: a new state or `RTrap`. | By construction: `exec` is total, and Bend's checker proves it terminates. |
| **L9 Hardware fidelity** | Words are fixed-width, modular and bit-exact. | By construction (`Word(32n)`). |

Lemmas proven on the way, for words of **every** width: `(a + b) − b = a` and `(a − b) + b = a` through the carry chain, and `(a ⊕ b) ⊕ b = a`.

**Note on `if`:** `exec` evaluates both branches and keeps the one the condition picks (`ifsel`), because Bend accepts only structural self-recursion. The result is the same as running only the chosen branch, because `exec` is pure and total. The reference interpreter therefore does exponential work in nesting depth; the Rust interpreter (#10) runs only the chosen branch, and is tested against this definition.

## Checking

```bash
scripts/laws/check.sh            # fast check (about 0.15 s); add --bend PATH without bend on PATH
scripts/laws/check.sh --verdict  # also checks with Bend's Lean-proven kernel (about 0.2 s)
```

It needs [Bend 2](https://github.com/bendlang/bend) and bun, and Lean 4.34.0 for `--verdict`. Ship CI does not run it yet: the CI hosts have no bun (owner question on #1).

**Trust boundary.** `--verdict` checks the proofs with BendTT, whose consistency is proven in Lean. Bend's translation from source to BendTT has no proof, so a human must read each law in `LAWS.bend` and confirm it says what is intended.

## Next steps (#7)

1. Loops: `from a do s1 loop s2 until c`, with entry and exit assertions.
2. Procedures: `call` / `uncall`.
3. The cost semantics (law L5) and the linear charge rules (law L2) on this core.
4. A Rust implementation of the same semantics (the R-MIR interpreter, #10), tested against this definition.
