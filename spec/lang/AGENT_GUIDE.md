# Recant for coding agents

This guide is for an agent that has only this file and the `recant` binary, and must write a reversible kernel that a task accepts. Its sources are `grammar.ebnf` (the syntax), `README.md` (the meaning), `DIAGNOSTICS.md` (the codes) and `laws.json` (the laws). Every ` ```recant ` block below is a complete program: `crates/recant-cli/tests/cli/harness.rs` checks each one with `recant check --json` and runs its `// run:` lines through `recant harness`, so the guide and the compiler cannot drift apart.

## The loop

1. Write `kernel.rc`.
2. `recant check kernel.rc --json`. The output is a JSON array; `[]` and exit 0 mean the program is clean. Each diagnostic has `code`, `message`, `line`, `column`, `hint` (what to change) and `laws` (the laws it enforces). Fix the first one by its `hint`, then check again.
3. `recant run kernel.rc --store W,W,... [--fuel N] [--budget N] [--backward] [--engine mir|emu]` runs `main` once and prints the end store `[w0, w1, ...]` or `stop REASON`.
4. `recant check kernel.rc --prove --budgets BUDGETS.txt --json` proves the contracts with the pinned Z3 and checks the energy budgets.
5. `recant harness kernel.rc --vectors VECTORS.txt --budgets BUDGETS.txt --prove --json` is the task's acceptance test. Exit 0 means accepted.

`recant laws --json` prints the laws (L1 to L12), their status and their codes. `recant --help` prints every flag and exit code.

Use `recant editions --json` to find the default and supported editions. A file can start with `edition "2026"` before imports, or omit the declaration to use `"2026"`. Each imported file selects its own edition. If a file reports `R-EDT-001`, use a supported edition.

A diagnostic, from `x += x + y`:

```json
{"code":"R-WF-004","name":"self-update","severity":"error","message":"`x` occurs in the expression of its own update, so it could not be undone (R-CHK)","span":{"start":27,"end":28},"line":4,"column":8,"expected":[],"hint":"use a `local` copy of the variable in the expression, or swap its value into another word first","laws":["L1"]}
```

## A complete kernel

```recant
// run: [5, 7, 0, 0, 0] -> [5, 7, 12, 2, 0]
// run: [0xFFFFFFFF, 1, 0, 0, 0] -> [0xFFFFFFFF, 1, 0, 2, 0]
x y
struct Pair { sum, diff }
struct Pair out

procedure sum_diff(a, b, struct Pair r)
  requires r.sum == 0
  requires r.diff == 0
  ensures r.sum == a + b
  ensures r.diff == b - a
  ensures a == old(a)
  ensures b == old(b)
  local t = a do
    r.sum += t + b;
    r.diff += b - t
  delocal t = a

procedure main
  call sum_diff(x, y, out)
```

The store is `x`, `y`, `out.sum`, `out.diff`, then the slot of the `local t`. Every word is 32 bits and arithmetic wraps modulo 2^32.

## Program shape

- First the declarations, in any order: bare names (`x y`) or typed declarations (`bool b`, `i8 s`, `u8 x`, `i16 a`, `u16 b`, `i32 c`, `u32 d`) are scalar variables. Types are checked statically at read time for signedness, operator choice, shift widths, literal/`const` ranges, and exact parameter matching (`R-WF-027`), then erased to 32-bit words with zero hidden masks or conversions (arithmetic stays 32-bit modular and run-time ranges are enforced by contracts/`assert`, not implicit wrapping; `for` indices and untyped `local x = <lit>` bindings have type `word`). `const NAME = e`, where `e` is a constant expression of numbers, earlier `const`s and operators (`const MASK = (1 << 8) - 1`), folds to one word; `struct Type { f1, f2 }` defines a type (before its use) and `struct Type s` declares one; `array [T] a[N]` declares `N` words (`N` a number or `const`, at least 1).
- Then one or more `procedure name` or `procedure name([T] p, struct T s, array [T] a[N])`. The procedure `main` is the program. It takes no parameters, and nothing can call it.
- A body is one or more statements separated by `;`. There is no `;` after the last statement, and none before `else`, `fi`, `loop`, `until`, `delocal` or `rof`.
- Comments start with `//`. Numbers are decimal, `0x` hex or `0b` binary, below 2^32, with `_` allowed between two digits (`1_000_000`, `0xDEAD_BEEF`, `0b1010_0101`; not `1__0` or `12_`). `-1` is the negation of `1`, the word `0xFFFFFFFF`.
- Keywords cannot be names: `import const struct array bool i8 u8 i16 u16 i32 u32 procedure skip assert if then else fi call uncall from do loop until m park parkz wake wakez burn local delocal for to rof with let end secret declassify requires ensures old invariant decreases`.

## Statements

| Statement | Effect | Rule |
|---|---|---|
| `x += e`, `x -= e`, `x ^= e` | add, subtract, xor `e` into `x` | `x` must not occur in `e` (R-WF-004, L1) |
| `x rotl= e`, `x rotr= e` | rotate by the low 5 bits of `e` | as above |
| `x <=> y` | exchange two words | `x` and `y` differ (R-WF-005) |
| `x <=> a[e]`, `x ^= a[e]` | exchange with, or xor in, an array element | bounds-checked; `x` must not occur in `e` |
| `a[e] += rhs` (any update operator) | update an array element in place | bounds-checked |
| `x <=> m[e]`, `x ^= m[e]` | raw data memory word `e` | only in a program with no `array` (R-WF-015) |
| `skip` | nothing | |
| `if c then t else f fi d` | `c` picks the arm; `d` must be true after `t` and false after `f` | `else f` may be left out (`else skip`); `d` may be left out when neither arm writes a word of `c` (R-WF-026) |
| `from a do b loop r until c` | `a` true on entry and false on every return; `b`; stop when `c`, else `r` and return | `loop r` may be left out (`loop skip`) |
| `assert e` | stop with `SAssert` when `e` is 0, forward and backward; else nothing | writes no word |
| `for i = lo to hi do b rof` | `b` for `i = lo .. hi`, inclusive | `lo <= hi` are constants; `b` cannot write `i` (R-WF-009) |
| `local x = e do b delocal x = d` | a zero word set to `e`, then `b`; `x` must equal `d` at the end, and is zero again | `x` is a new name (R-WF-007); the `delocal` names the same `x` (R-WF-008) |
| `with s1; ...; sn do b end` | the setup `s1; ...; sn`, then `b`, then the setup's exact inverse, written by the compiler (L6) | the setup holds no `burn`, `park` or `wake`, even in a procedure it calls; `b` writes nothing the setup reads or writes (R-WF-028); `b` may read it |
| `let x = e`, `let x: T = e` | in a `with` setup only: a zero word set to `e`, in scope to `end`, zero again after it | as a `local`: `x` new (R-WF-007), `e` reads neither `x` nor a later `let` (R-WF-003), typed (R-WF-027); elsewhere R-SYN-001 |
| `call p`, `uncall p`, `call p(a, b)` | run `p`, or its inverse | one argument per parameter (R-WF-011) |
| `park x`, `parkz x`, `wake x`, `wakez x` | park a word; wake it in the same mode | see Charge |
| `burn x` | the priced erasure `x := 0` | its inverse stops with `SHorizon` |

The inverse of each statement is mechanical: `+=` and `-=` swap, `rotl=` and `rotr=` swap, `^=` and `<=>` undo themselves, a body runs in reverse order, `if c ... fi d` becomes `if d ... fi c`, and `from a ... until c` becomes `from c ... until a`. `uncall p` runs that inverse of `p`. So the standard pattern is compute, copy, uncompute:

```recant
// run: [0x12345678, 0, 0] -> [0x12345678, 0xB862B5C2, 0]
x h t

procedure mix
  t ^= x;
  t rotl= 7;
  t += 0x9E3779B9

procedure main
  call mix;
  h ^= t;
  uncall mix
```

`t` is a scratch word: zero at the start, zero again at the end.

## Expressions

Expressions only read. Loosest first: `||`, then `&&`, then the comparisons `==` `!=` `<` `<=` `>` `>=` `<$` `<=$` `>$` `>=$`, then `|`, `^`, `&`, then `<<` `>>` `>>$`, then `+` `-`, then `*`, then the prefixes `!` `~` `-`.

- `<`, `<=`, `>` and `>=` are unsigned; `!=` is `!(a == b)`. A comparison does not chain: write `(a == b) == c`.
- Signed (two's complement) comparisons end in `$`: `a <$ b`, `a <=$ b`, `a >$ b`, `a >=$ b`. `a >>$ k` is the arithmetic right shift.
- `a && b` and `a || b` are 1 or 0 for any words, and both sides are always evaluated: they are words, not control flow.
- `-e` is `0 - e`, the two's-complement negation.
- The amount of `<<`, `>>` and `>>$` is a number or a `const`, never an expression.
- `*` gives the low 32 bits. `!e` is 1 when `e` is 0, else 0. `~e` is `e ^ 0xFFFFFFFF`. A word is true when it is not 0.
- `m[e]`, `a[e]` and `old(...)` are values only in contracts. In a statement, move an element into a zero `local` with `t <=> a[i]` (R-WF-024).
- `rotl==` lexes as `rotl=` then `=`: put a space in `rotl == 1`.

To rotate a word in place, use `x rotl= k`. To use a rotated value in an expression, write the rotate as two shifts: `((v << k) | (v >> (32 - k)))`, for `0 < k < 32`. The amount of a shift cannot be an expression, so write `32 - k` as its own number or `const`:

```recant
// run: [0x12345678, 0] -> [0x12345678, 0x1A2B3C09]
// run: [0x80000001, 0] -> [0x80000001, 0xC0]
const K = 7
const KC = 25
x h

procedure main
  h ^= (x << K) | (x >> KC)
```

`KC` is `32 - K`. `h` gets `x` rotated left by 7, and `x` does not change.

## Arrays, loops and signed compares

```recant
// run: [0, 0, 0] m [5, 0xFFFFFFFF, 0x80000000, 3] -> [2, 0, 0] m [5, 0xFFFFFFFF, 0x80000000, 3] with budget 3
const N = 4
count
array v[N]

procedure main
  requires count == 0
  ensures count == (v[0] <$ 0) + (v[1] <$ 0) + (v[2] <$ 0) + (v[3] <$ 0)
  ensures v[0] == old(v[0])
  ensures v[3] == old(v[3])
  for i = 0 to 3 do
    local t = 0 do
      t <=> v[i];
      if t <$ 0 then
        count += 1
      else
        skip
      fi t <$ 0;
      t <=> v[i]
    delocal t = 0
  rof
```

The `if` exit assertion `t <$ 0` is the entry condition again: neither arm changes `t`. When an arm changes the condition's words, state what is true after it instead.

A `from` loop runs until its exit condition holds:

```recant
// run: [3, 0, 0] -> [3, 6, 3] with budget 2
n acc i

procedure main
  from i == 0 do
    i += 1;
    acc += i
  loop
    skip
  until i == n
```

The cost inference cannot bound this loop (its count depends on `n`), so a budget on it fails with R-NRG-002 or R-NRG-003. Use `for` with constant bounds when a task sets a budget.

## Run lines, stores and fuel

A run line is `// run: START -> RESULT [with fuel N] [with budget N] [with horizon]`, at the start of a line.

- A store lists every variable in declaration order (a `struct` gives its fields in field order), then one slot per `local`, per `for` and per array update `a[e] op= rhs`, in source order. Slots are zero at the start and at the end.
- **A `for` loop has a slot for its index.** When you write vectors for a kernel with a `for`, put a `0` for each loop index in the start store and in the end store (see the example below).
- A program with arrays or `m[e]` adds its data memory after ` m `: `[0, 0, 0] m [5, 6, 7, 8]`. Arrays are laid out in declaration order.
- RESULT is the end store, or `stop REASON` (`SAssert`, `SFuel`, `SMem`, `SNull`, `SParked`, `SHorizon`, `SCheck`).
- Fuel (default 4) bounds call depth; the budget (default 0) bounds how often a loop in `main` returns to its top. A loop of `for i = lo to hi` returns `hi - lo` times. A loop in a called procedure takes its budget from the fuel instead: a call gives its body one unit of fuel less.
- `with horizon` states that the run passes a `burn`, so the backward run stops with `SHorizon`.
- A run line is read strictly. Each `[` must have its `]`, and after RESULT only `with fuel N`, `with budget N` and `with horizon` can follow, each one time. Other text, for example `(fuel 64, budget 64)`, is an error that names these options.

The slot of a `for` index is the slot that vectors most often leave out:

```recant
// run: [3, 0, 0] -> [3, 12, 0] with budget 3
x acc

procedure main
  for i = 0 to 3 do
    acc += x
  rof
```

The store is `x`, `acc`, then the slot of `i`. The vector `// run: [3, 0] -> [3, 12] with budget 3` leaves out the slot, so `recant harness` refuses it (`"engine":"store"`, `"got":"3 variables (x acc i)"`).

`recant run FILE --store 0,0,0 m 5,6,7,8 --budget 3` takes the same store (commas, no brackets).

## Charge: park, wake and burn (L2)

A parked word keeps its value but no statement may read or write it. `parkz` parks a word that must be 0 (NullZero) and `wakez` wakes it. The park-flag check (codes R-CHG) refuses a program before it runs when a parked word is used, woken in the wrong mode, parked twice, parked in only one arm of an `if`, changed in a loop, or still parked when `main` ends.

```recant
// run: [3, 4, 0] -> [3, 8, 0]
// run: [9, 1, 0] -> [9, 11, 0]
x y z

procedure main
  park x;
  y += 1;
  parkz z;
  wake x;
  y += x;
  wakez z
```

`burn x` is the only erasure. It has a price, and its inverse stops:

```recant
// run: [9, 2] -> [0, 2] with horizon
x y

procedure main
  burn x
```

## Ancillas (L7)

Every scratch word is a `local`. Its `delocal` must state the value that brings it back to 0, and the run asserts that at the end of the scope (`SAssert` when it is wrong). Each `local` name is new in its scope: it cannot reuse a variable, an array, a parameter or an enclosing local (R-WF-007).

Prefer `with` when scratch words are computed, used, then uncomputed (L6): write the computation once as the setup and let the compiler write its inverse. `with let t = a * b; t rotl= 3 do out ^= t end` is `local t = 0 do t ^= a * b; t rotl= 3; out ^= t; t rotr= 3; t ^= a * b delocal t = 0`. The body copies results out (`out ^= t`); it must not change `t`, `a`, `b`, or anything else the setup touched (R-WF-028).

## Secrets and constant power (L8)

Mark key material `secret`: `secret u32 k`, `secret array u32 keys[4]`, `secret struct State st` (every leaf), a struct field `secret u32 f`, a parameter `secret u32 p`, `local secret t = e do ... delocal t = d`, `with let secret t = e do ... end`. The check refuses every way a secret could change the power trace:

- R-SEC-001: a secret in an `if` condition or `fi` assertion, a `from`/`until` condition, or an `assert`. Select with a mask instead: `x += k & (0 - (t & 1))`.
- R-SEC-002: a secret index `m[e]`, `a[e]`, `s.a[e]`. Index with public words (a `for` index).
- R-SEC-003: `burn` of a secret, or `rotl=`/`rotr=` by a secret amount. Uncompute secrets; rotate by constants.
- R-SEC-004: a secret into a public word (update, swap, array exchange, `x ^= secret_array[i]`, `secret <=> m[i]`, a public `local`/`let` from a secret), or a call argument whose secrecy is not the parameter's (exactly, leaf by leaf: arguments pass by reference).

`declassify(e)` is `e` made public, the one explicit release: `tag ^= declassify(s.a ^ s.b)`. Contracts read secrets freely. Public words may flow into secrets. `examples/scoped/secret_arx_mac.rc` is a complete constant-power kernel.

## Procedures and aliasing (L2)

Parameters are scalars, `struct T s` or `array a[N]`. A call is specialized per argument tuple. The arguments of one call must be distinct words, and none may be a global that the callee (or a procedure it calls) reads: pass such a word as a parameter instead (R-WF-012). A parameterized procedure cannot recurse (R-WF-013).

## Contracts (L3, L10)

`requires e` and `ensures e` come between the procedure header and its body. They are proved, never run, and erased before compilation.

- A clause is a pure condition: write `x == e`, never `x = e` or an update (R-WF-022).
- `old(x)` and `old(a[i])` are entry values, only in `ensures` and loop clauses (R-WF-023).
- A `from` loop may state `invariant e` clauses and one `decreases v` between `from a` and `do` (README.md, Loop specifications). With both on every loop, `--prove` proves the contract for every input with no `// run:` line; without them, a loop needs a run line's fuel and budget.
- The contract of a procedure with parameters names only its parameters and `const`s. The contract of one without parameters names declared words (R-WF-021).
- The prover runs the real body, callees included; a callee's contract is never assumed. It asks two questions: are the `requires` satisfiable (else `vacuous`), and can any entry state that satisfies them fail an `ensures` or stop (else `proved`; otherwise `refuted` with a counterexample).
- A procedure with a loop is proved for the fuel and budget of the first run line that ends with a store; `recant harness` takes that line from the task's vectors.

## Energy budgets (L4, L5)

`recant cost FILE --json` gives each procedure's worst-case event counts with no run. The classes are `data`, `erased_bits`, `fanouts`, `parks`, `memory` and `control`. A budget file has lines `PROGRAM PROCEDURE CLASS<=N [CLASS<=N ...]`, `#` comments allowed. PROGRAM is the program's path from its repository root (the nearest directory above it that holds `config/energy.budgets`), or its absolute path when there is none. An entry point over a limit is R-NRG-003; one with no worst case is R-NRG-002. You may also state a budget in the source, on the line before a `procedure`: `#[budget(erased_bits <= 0, data <= MAX_DATA)]`. Each CLASS is one of the six; each N a number or a `const`. `recant check`, `cost`, `build` and `harness` check it with no run, at every specialization of a procedure with parameters, and refuse it with R-NRG-002 or R-NRG-003 as above. Several `#[budget(...)]` lines on one procedure all hold. The attribute is erased: the program builds the same without it. The aJ figures carry the label of the parameter set and its [I] inputs: the default `stage2-10MHz` is `CALIBRATED` with the gate closed (#23, PR #995); `stage2-1MHz` stays `UNCALIBRATED` with the gate open.

## Thermodynamic loss (L5)

Write `#[deny(thermodynamic_loss)]` on the line before a `procedure` to require that it never loses energy against CMOS. `recant check` then runs each `// run:` line (or the all-zero store) and refuses a run where the procedure is Tier B at PISA-T: M below 1 at every eta of the parameter set. The refusal is R-NRG-004. It names M, eta*, the set, and the lines of the `burn`s and of the most costly steps. Tier A and `depends` pass. `recant analyze FILE --deny-thermodynamic-loss` puts every procedure under it, a lifted function's too. `deny` and `thermodynamic_loss` are not keywords; an attribute other than this and `#[budget(...)]` is R-SYN-001.

## The acceptance harness

```text
recant harness CANDIDATE.rc --vectors VECTORS.txt --budgets BUDGETS.txt [--params PARAMS] [--prove] [--json]
```

The task owns the vectors and the budgets. The candidate's own `// run:` lines are not read. The gates:

| Gate | Passes when | Laws |
|---|---|---|
| `static` | no diagnostic; with one, no later gate runs | L1, L2, L3, L6, L7, L8, L10 |
| `vectors` | every vector, forward and backward, on R-MIR and on the PISA-T emulator, gives exactly its end store and then its start store | L1, L9 |
| `contracts` (with `--prove`) | at least one contract, every one `proved` by Z3 | L3, L10 |
| `budgets` | at least one budget line names the candidate, and every one is met | L4, L5 |

The vector file holds `// run:` lines, each ending with a store. The `--json` verdict is one line: `{"ok", "candidate", "laws_checked", "diagnostics", "vectors": {"file", "vector_count", "passed", "failed", "mismatch": {"vector", "engine", "direction", "want", "got"} | null}, "proofs", "budgets", "rejections": [{"gate", "reason"}]}`. Read `rejections` first, then the gate's object. Exit 0: accepted; 1: rejected; 2: a usage error, or a vector or budget file that does not read; 7: a file that cannot be read.

## Common mistakes

| You wrote | Diagnostic | Write instead |
|---|---|---|
| `x += x * y` | R-WF-004 self-update | compute into another zero word: `r += x * y` |
| `a; b;` before `fi` | R-SYN-001 | no `;` after the last statement |
| `x >= y` meaning signed | wrong result on negative words (`>=` is unsigned) | `x >=$ y` |
| `x += 1 && y` meaning a branch | `y` is always evaluated; `x` gets 0 or 1 | `if y then x += 1 fi` |
| `const K = x + 1` with `x` a variable | R-WF-017 invalid-const | a `const` reads only numbers and earlier `const`s |
| `1__000`, `0xff_` | R-LEX-002 bad-literal | `1_000`, `0xff` |
| `y += a[i]` | R-WF-024 memory-read | `with let t = 0; t <=> a[i] do y += t end` |
| `with let t = a * b do t += 1; out ^= t end` | R-WF-028 with-uncompute | change a copy: `with let t = a * b do out ^= t; out += 1 end` |
| `let t = e` outside a `with` setup | R-SYN-001 | `with let t = e do ... end`, or `local t = e do ... delocal t = d` |
| `if k == 0 then ...` with `k` secret | R-SEC-001 secret-control | compute both outcomes, select with a mask: `x += v & (0 - (k == 0))` |
| `y ^= k` with `k` secret, `y` public | R-SEC-004 secret-flow | declare `y` secret, or release on purpose: `y ^= declassify(k)` |
| `call f(k)` with `k` secret and `procedure f(u32 x)` | R-SEC-004 secret-flow | `procedure f(secret u32 x)` |
| `park x` with no `wake x` | R-CHG-008 end-parked | `wake x` before `main` ends |
| `call p(x, x)` | R-WF-012 aliased-argument | pass distinct words |
| `for i ... do i += 1 rof` | R-WF-009 index-write | copy `i` into a `local` and change the copy |
| `local x = 0 do ... delocal x = 0` with `x` declared | R-WF-007 shadow | give the local a new name |
| `ensures x = 1` | R-WF-022 contract-effect | `ensures x == 1` |
| `#[warn(thermodynamic_loss)]` | R-SYN-001 | `#[deny(thermodynamic_loss)]` or `#[budget(CLASS <= N, ...)]` |
| `#[budget(bits <= 0)]` | R-SYN-001 | a class of the six: `#[budget(erased_bits <= 0)]` |
| `#[budget(data <= x)]` with `x` a variable | R-WF-017 invalid-const | a number or a `const`: `#[budget(data <= 12)]` |
| a procedure over its `#[budget(...)]` | R-NRG-003 over-budget, at the statement | lower that statement's events, or raise the limit |
| `burn x` in a procedure under `#[deny(thermodynamic_loss)]` | R-NRG-004 thermodynamic-loss, when the run is Tier B | uncompute `x` (`local ... delocal`, `uncall`) |
