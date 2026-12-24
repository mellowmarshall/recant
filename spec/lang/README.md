# Recant language reference

This is the reference for the shipped Recant language, including edition 2027 and Wave 4/5. Both editions lower to the same reversible operations; `spec/core/core.bend` defines the core semantics and `spec/core/LAWS.bend` states the laws. The sections on core mappings retain edition 2026 spelling. Start with [Edition 2027](#edition-2027) for new code and [AGENT_GUIDE.md](AGENT_GUIDE.md) for a practical workflow.

| File | Role |
|---|---|
| `grammar.ebnf` | The grammar. It is the one authored source of the syntax: the recognizer runs tables generated from it. |
| `README.md` | This reference: meaning, core mapping, well-formedness and PISA-T lowering of each construct. |
| `examples/*.rc` | Example programs: at least one for each construct, and the example programs of core.bend. |
| `ed2027/*.rc` | Complete edition 2027 programs, with imports, methods, const generics and record arrays. |

The recognizer is `crates/recant-syntax` (see [Recognizer](#recognizer)).

## Fuzzing and R-MIR inspection

`recant fuzz FILE.rc --opt --engine mir|emu|both` compares the original and
optimized program for each generated store. It checks forward outcomes, stores,
output words and horizons, then backward outcomes and stores, as well as the
usual contracts, reversibility and MIR/emulator parity. An optimizer difference
is reported as `opt_parity` and is shrunk deterministically. The optimizer uses
the same certification policy as `recant mir --opt`.

`recant fuzz FILE.rc --replay W,W,...` checks one exact store, with variables
first and memory words last. Words can be decimal or hexadecimal. The command
rejects empty values, malformed words and wrong widths with usage exit 2.
Replay does not generate or shrink inputs. A failed precondition or nonzero
scope slot is a failed property. `--opt` also enables optimizer comparisons on
replay. Success exits 0; a property failure exits 1 and includes a counterexample
and replay command. JSON adds `opt` (boolean) and `replay` (word array or null);
replay reports one iteration. The existing `failure.shrunk_input` field contains
the exact supplied store for replay failures.

`recant fuzz` reads the declared types of the globals. A `bool` gets only 0 or
1. A `u8`, `i8`, `u16` or `i16` gets its edge values and random values in its
range; signed values use the canonical sign-extended word. A `u64` or `i64`,
also as an array element, gets coordinated 64-bit edges and random 64-bit
pairs. Other words keep the 32-bit edges. Shrinking keeps each value in its
type and moves it toward 0: signed values by magnitude, 64-bit values as one
pair. Repeatable `--set PATH=VALUE` pins a declared scalar, field, tuple
element or array element in every input; shrinking does not change it. The last
value for a path wins. `--replay '{ PATH = VALUE, ... }'` replays a named store
with the same rules as a named `// run:` store; `{}` is the all-zero store.
`--set` with `--replay`, a bad path or index, an out-of-range value, an array
that the program never accesses, or a malformed store is a usage error (exit
2). `--named` adds the decoded counterexample: a `named_input: { ... }` line,
and `failure.named_input` in JSON (`null` when there is no input, as for
`requires_exhausted`). Without `--named` the output does not change.

`recant bench FILE.rc` verifies one run, then times `--warmup` untimed runs
(default 3) and `--iterations` timed runs (default 20, at least 1) on
`--engine mir|emu|both` (default `mir`). Loading, checking, optimizing and
compiling happen once, before timing. `--round-trip` also runs backward and
requires the start store back. `--opt` times the optimized program;
`--compare-opt` times both and requires equal forward stores and output. It
reports exact step or cycle deltas, the PISA-T code-size delta, and the median
speedup. A stop, failed round trip or optimizer mismatch exits 1; invalid flags
exit 2. Reports show deterministic counts (steps, cycles, burns, code words,
ancillas, spills) and `min`, `median`, `mean`, `p95` and `max` latency.
`--markdown` prints tables, and `--json` prints schema `recant.bench.v1` with
`null` for undefined rates. `--save-baseline FILE` writes the run's
`recant.bench.v1` snapshot. `--baseline FILE` reads a snapshot before the run
and compares each `(variant, engine)` with it (a top-level `baseline` object in
JSON); a wrong schema or mode, or a missing or duplicate entry, exits 1.
`--fail-on-regression` exits 1, without writing `--save-baseline`, when total
steps or cycles, burns, code words, ancillas or spills grow;
`--max-regression-pct PCT` allows growth up to PCT percent, but growth from 0
always fails. Latency is reported, never gated.

`recant repl [--load FILE.rc] [--commands "LINE; ..."] [--opt] [--fuel N]
[--budget N] [--json]` is an edition `"2027"` scratchpad. An expression (or
`:eval EXPR`) is evaluated by the compiler's constant evaluator against the
session, including `const fn`s, `impl` methods and `std/` imports. A line that
starts with `import`, `const`, `type`, `struct`, `enum`, `fn`, `impl`, `#[`,
`secret` or `NAME: TYPE` is a definition; a definition with the same name
replaces the old one. The REPL keeps a definition only when the whole session
still checks. Otherwise it prints the diagnostics and keeps the old state.
The live store keeps its values by name when definitions change. `:set TARGET
VALUE` (or `:set TARGET = VALUE`) sets a declared path by its type: `x`, a
64-bit `w`, `flag` (`true` or `false`), `p.x`, `s.inner.y`, `t.0`, `arr[i]`,
`grid[i][j]` or `pts[i].x`. It also sets a lowered word `p__x` or `m[addr]`. An
out-of-range value, an unknown path or a bad index leaves the store unchanged.
`:state` prints the store decoded by the declared types. `:save FILE.rc` writes
the session as a formatted edition `"2027"` file that passes `recant check` and
`recant fmt --check`. `:fmt` prints that source. `:opt [on|off]` prints or sets
R-MIR optimization for `:mir`, `:run` and `:back`. `:lint` runs `recant lint`
on the session. `:run [STMT]` runs `STMT` (or
`fn main`) forward on R-MIR, and `:back [STMT]` runs it backward. `:back`
without a statement reverses the last `:run`. A stop leaves the store
unchanged. `:store`, `:mir`, `:cost`, `:items`, `:load FILE.rc`, `:undo`,
`:reset`, `:help` and `:quit` complete the set. `--commands` splits at
top-level `;` and newlines. Stdin reads a `{ ... }` block over many lines.
`--json` prints a `start` event and then one object per command with `ok`,
`kind`, `input`, `store` and `text`, `value` or `error`. A missing `--load`
file exits 7, an invalid one exits 1, and invalid flags exit 2.

`recant mir FILE.rc [--opt] [--dot | --json]` retains the plain R-MIR text by
default. In a value list, a run of 8 or more consecutive values prints as
`%a..%b` (also in the `--json` and `--dot` heads and tails). DOT output starts with `digraph recant_mir`, puts each procedure in a
cluster, labels CFG edges with branch conditions or jump labels, and uses dashed
edges for calls and uncalls. Uncalls target the callee's exit block.
JSON contains `vars`, `memory`, `summary`, `main`, and `procs`. Each procedure has
`name` and `blocks`; each block has a local numeric `id`, canonical text `head`,
an `instrs` array of instruction strings, and canonical text `tail`.
`memory` is the declared array size or the largest raw-memory run-vector size,
in words; it is null when raw-memory size is unknown. Summary counts include
main in `procs`, count both call directions in `calls`, both burn directions in
`burns`, and park/wake operations in `parks`. I/O instructions contribute to
`instructions` but not to those operation categories. Combining `--dot` and
`--json` is a usage error.

## Starting a project

`recant init [DIR] [--name NAME] [--edition 2026|2027] [--template minimal|crypto|dsp|ecc|lib] [--json]` writes `recant.toml`, `src/` and `tests/`. Without flags it writes the edition 2026 `minimal` counter; `--edition 2027` writes the same counter as `fn main()`. `crypto`, `dsp` and `ecc` import `std/crypto.rc`, `std/transform.rc` and `std/ecc.rc` with zero-erasure budgets. `lib` writes `src/lib.rc`, `src/main.rc` and `tests/roundtrip.rc`. These four templates use edition 2027; `--edition 2026` with them is a usage error (exit 2). Each generated file passes `recant check`, `recant test --opt --engine both`, `recant fmt --check`, `recant lint` and `recant doc`. Init never replaces a file: when one exists, it removes the files it wrote and exits 7. `--json` prints `{"schema":"recant.init.v1","ok":true,"dir":...,"name":...,"edition":...,"template":...,"files":[...]}` with the sorted relative paths it wrote.

## Edition 2027

Put `edition "2027"` before imports and declarations. Omit the header, or write `edition "2026"`, for legacy syntax. Each imported file selects its own edition. `recant editions --json` lists supported editions and the default.

Edition 2027 adds `fn`, `cant`, `recant`, `in`, `type`, `impl`, `self` and `..=` to the legacy terminals listed below (`..` is a terminal of both editions, for slice arguments). `edition`, the import qualifier `as` and borrow qualifier `mut` are contextual; `enum` and `match` also work in edition 2026. Blocks use braces. A newline or `;` separates declarations and statements; a trailing `;` and an empty block are allowed. Parentheses are required on function declarations and calls. `cant` runs a function forward; `recant` runs its inverse. `call`/`uncall` remain accepted spellings in this edition.

Every fence labelled `recant` in this reference is a complete runnable program. Unlabelled fences below show legacy syntax fragments.

```recant
edition "2027"
struct Point { x: u32, y: u32 }
p: Point
delta: u32
total: u32

impl Point {
  fn add(&mut self, dx: &u32) ensures self.x == old(self.x) + dx {
    self.x += dx
  }
  fn sum(&self, dst: &mut u32) { dst += self.x + self.y }
  fn init(dst: &mut Point) { dst.x += 2 }
}

fn main() {
  cant Point::init(&mut p)
  cant p.add(&delta)
  cant p.sum(&mut total)
  recant p.add(&delta)
  recant Point::init(&mut p)
}
// run: [0, 3, 4, 0] -> [0, 3, 4, 9]
```

### Blocks, scalars and temporary storage

- Declare `x: u32`, `p: Point` or `a: [u32; 4]` before functions and `impl` blocks. The input store supplies their initial values. `fn main()` has no parameters and cannot be called.
- Scalar types are `bool`, `i8`/`u8`, `i16`/`u16`, `i32`/`u32` and `i64`/`u64`. Narrow types use 32-bit words. A result of `+`, `-`, `*`, `<<`, unary `-` or `~` can leave the range of its narrow type; before `/`, `%`, `/$`, `%$`, `>>`, `>>$`, a comparison, a cast, an array index or a rotation count reads it, it is masked (`u8`, `u16`) or sign-extended (`i8`, `i16`) to its width. Thus `(a + b) / 2` of the `u8` values 250 and 10 is 2, and constant expressions and contract clauses give the same values ([narrow_wrap.rc](ed2027/narrow_wrap.rc)). A subexpression with no typed operand, such as `250 + 10`, `1 << k` or `len(s)` of a slice, is an untyped 32-bit word and is never wrapped: `(250 + 10) / 2` is 130, and a `u8` 5 is less than `1 << 8` ([narrow_untyped.rc](ed2027/narrow_untyped.rc)). Stores, updates and `let` or `local` initializers keep the 32-bit word (`x += 10` on a `u8` 250 stores 260, and `let s: u8 = a + b` binds 260); use contracts or assertions for run-time ranges. Wide scalars occupy two 32-bit words and wrap modulo 2^64. Types must match; there are no implicit casts.
- Character literals such as `'a'` are byte values. `b"abc"` is a byte sequence: use `b"abc"[1]`, `len(b"abc")`, or `const MSG = b"abc"` and `len(MSG)`. Literal indices are compile-time constants. See [Lexical rules](#lexical-rules) for escapes and array updates.
- Shifts accept variable expressions. `/` and `%` are unsigned division and remainder; `/$` and `%$` are signed. Signed quotients truncate toward zero. Invalid division stops with `SAssert`. On `u64` and `i64` operands the four operators are one 64-bit operation each (edition 2027 only), and `a *^ b` (`u64`) and `a *^$ b` (`i64`) give the high 64 bits of the 128-bit product, whose low 64 bits are `a * b`. The signedness of the operator must match the operands. Each lane of the result is one R-MIR lane node, `udiv64.lo(a__lo, a__hi, b__lo, b__hi)` (see [Expressions](#expressions)), which the interpreter and native code compute in one 64-bit operation and PISA-T as an unrolled 64-step restoring division or a 16-bit digit product. See [wide_div_mul.rc](ed2027/wide_div_mul.rc). See [Expressions](#expressions) for precedence and shift limits.
- `if c { ... } else { ... } fi d` uses `c` on entry and `d` on exit. Omit `else` for an empty arm. Omit `fi d` when neither arm changes the words read by `c`. Inside a `with` setup, the compiler can instead retain the decision in a branch token and clear it during uncomputation; this adds scratch storage. Outside that supported setup, a changed condition needs an explicit exit assertion (`R-WF-026`).
- `for i in lo..hi { ... }` excludes `hi`; `lo..=hi` includes it. Bounds may be public unsigned 32-bit runtime expressions. Empty or descending runtime ranges do no work; equal inclusive bounds run once. The body cannot change the index or storage read by either bound, including through calls. Use `(lo..hi).rev()` or `(lo..=hi).rev()` for descending iteration. `recant` reverses the iteration order. Constant ranges retain the checks `lo < hi` or `lo <= hi`.
- `local t: u32 = e { ... } delocal t = d` checks and clears a fresh scratch word. `with { let t: u32 = e; ... } do { ... }` computes the setup, runs the body, then undoes the setup. `do` is optional. `let` is valid only in the setup. The body may read setup values but cannot change anything the setup reads or writes. The setup cannot contain charge transitions, erasure or I/O horizons, including through calls.

### Whole-array and whole-record operations

In edition 2027, `a <=> b` swaps whole fixed arrays of the same element type and exact shape, including scalar matrices, wide values, records and enums. Whole-record swaps also include every array field. Both operands must be mutable and disjoint. Secret and public leaves cannot be swapped with each other.

Use `dst += src`, `dst -= src` or `dst ^= src` for whole arrays and structs of the same type and shape. The source must be a bare place and can use a shared borrow; the destination must be mutable. Updates apply to every scalar leaf and array element, including both lanes of 64-bit values with carry or borrow. `bool` leaves support only `^=`. Rotations, overlapping operands, enums and records containing enums (also in array fields) are refused. Public values can update secret destinations, but secret values cannot update public destinations. Constant-array and byte-string updates keep their existing rules.

These operations work with globals, nested fields, local storage, `self`, and const-generic functions and types. Lowering uses zeroed scratch words and uncomputes each read, with no erasure and no loop budget. One operation can cover at most 4096 physical leaf words; larger operations receive `TooDeep`. See [bulk_composite_ops.rc](ed2027/bulk_composite_ops.rc) for forward and reverse examples, including `with` uncomputation.

### Tagged enums and reversible match

`enum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }` has a unit, tuple and record variant. Tags start at zero in declaration order. `mode: Mode` stores a tag plus shared payload slots large enough for the largest variant; `mode.tag` reads the tag, and `Mode::Add` is its numeric constant.

Use `match mode { Mode::Idle => {}, Mode::Add(v) => { out += v }, Mode::Pair { x, y } => { x <=> y } }`. Bindings name the active payload storage, not copies. Arms must cover each variant once, or end with `_`. The tag must remain unchanged so the inverse selects the same arm; an invalid tag without a wildcard stops. Payload updates obey the same borrow, type and secrecy rules as other updates.

In edition 2027, an arm of a reversible `match` can have a guard: `Mode::Add(v) if v > 10 => { out += 1 }`, `Mode::Idle | Mode::Stop if flag => {}`, `0..=15 if flag => {}`, `1 | 3 | 5 if k > 0 => {}` and `_ if flag => {}`. Guards work on enum places, indexed elements such as `match modes[i]`, indexed fields such as `match cfgs[i].tagged`, scalars, ranges and expression subjects such as `match a + b`. A guard is an `if` condition: it follows the same type rule, it can read the payload names of its arm and array elements such as `tab[v]`, and it cannot read a `secret` value (`R-SEC-001`, Law L8). An arm is selected only when its pattern matches and its guard is true; if the guard is false, the next arms are tested in order. A guarded arm does not cover its pattern. Later arms can repeat its variants, values or ranges, and the match must be exhaustive without its guarded arms; `_ if cond` is not a wildcard for exhaustiveness. An arm on a variant, value or range that an earlier unguarded arm covers, or an arm after an unguarded `_`, is an error (`R-WF-030`).

The inverse must select the same arm, thus each guard must have the same value at the end of the `match` as at the start. The body of a guarded arm and the bodies of all later arms must not change a variable, payload, array or index that the guard reads (`R-WF-026`). This rule is conservative: it also applies to a later arm with a different pattern. A total scalar guard without array reads or division/remainder (`/`, `%`, `/$`, `%$`) lowers to one `if` on the pattern test AND the guard, with the same expression as the `fi` assertion and no scratch word. A guard that reads an array element or uses `/`, `%`, `/$` or `%$` is computed into one zero scratch word before its arm is tested, only when the pattern matches and no earlier arm was selected, and is uncomputed after the arm. Both forms run forward and backward on R-MIR and PISA-T with zero erasure.

Use `retag state: State::Idle -> State::Active` in edition 2027 to change the variant with zero erasure. The variants must differ and belong to the target enum. Before the tag changes by XOR, the transition checks the source tag and every payload word. All payload words must be zero, including unused words and both halves of a wide value. Mirror checks protect the reverse direction. A wrong tag or dirty payload stops with `SAssert` before a change in either direction. Unit enums need only the tag checks.

Targets can be enum globals, mutable parameters, local enums, nested fields, `self`, indexed elements such as `states[i]`, or enum fields of indexed struct and tuple elements such as `cfgs[i].tagged`, `cfgs[i].inner.mode` and `pairs[i].1`. Aliases and const-generic enums work with `Self::Variant` inside an `impl` or with the enum name resolved from the target. Indexed transitions check bounds and validate each word before swap-out, then use the indexed borrow guard. The tag and index must be public. Payload fields such as `key: secret u32` are allowed and must be zero. Shared borrows, enum internals as targets, and writes to a matched tag or matched array are refused. `match` and `if let` accept the same indexed fields, and scalar fields such as `match pts[i].x`. An arm of an indexed enum match cannot change the index or access any field of the matched array (`R-WF-004`, `R-CHG-010`), and cannot write a payload through a shared borrow (`R-CHG-009`). An indexed `match` on an invalid tag stops with `SAssert` after the element is swapped out; only `retag` validates before it changes state. `retag` remains an identifier in legacy editions.

`with { retag state: State::Idle -> State::Active } do { if let State::Active(v) = state { out += v } }` restores the original tag after the body. See [retag_fsm.rc](ed2027/retag_fsm.rc) for transitions, inverse calls, locals, indexed elements and secret payloads.

### Borrows and secrets (L2, L8)

Function parameters use `src: &T` for shared reads and `dst: &mut T` for exclusive access. Pass them as `&src` and `&mut dst`. Bare parameters and arguments retain the legacy reference-passing behavior; a bare parameter is exclusive, not a value copy. A shared borrow cannot be written, parked, burned or forwarded to an exclusive parameter. Shared arguments may overlap each other. Any exclusive argument must be disjoint from all other arguments and from global storage accessed by the callee, including through nested calls. Field and record-array footprints participate in these checks.

The four charge states are **Live**, **ParkedPeak**, **NullZero** and **Borrowed**. `park`/`wake` and `parkz`/`wakez` retain their charge rules; shared parameters are Borrowed for the call. Return restores the caller's access. Borrow conflicts report `R-CHG-010`; mutation through a shared borrow reports `R-CHG-009`.

Write `secret key: u32`, `key: secret u32`, `secret src: &u32`, or `type Key = secret u32`. Secrecy propagates through aliases, fields, arrays, payload bindings and receivers. Calls match secrecy leaf by leaf. Secret data cannot choose a branch, match tag, address or output commit, or flow into public storage. Use `declassify(e)` only for an explicit release. See [Secrets](#secrets) for the operation restrictions.

### Aliases, imports and record arrays

`type Word = u32`, `type P = Point` and `type Points = [P; 4]` name existing types, without conversion or new storage. Aliases can refer to scalars, records, enums and fixed arrays; cycles are rejected. `import "path.rc" as lib` qualifies exported names as `lib::Word`, `lib::Point`, `lib::Mode::Add` or `cant lib::step(...)`. Without `as`, exports are flat. A module's import aliases stay private: they are not re-exported as nested namespaces. A file that the root imports, or that modules import with an alias, is one module along all those paths: if `main.rc` and `b.rc` both import `a.rc`, `a::P` is one type along both paths and each procedure of `a.rc` is compiled one time, but `b::a::P` is not a path. An import with no alias inside a module gives that module its own copy of the file under the module's prefix, so the types of that copy are other types. If the root imports one file under two aliases, the two namespaces stay two types, and a module's import of that file uses the first root alias in source order. A module's store and `main` also stay private. Named package imports use `recant.toml`; `std/` imports use the standard library resolver.

`points: [Point; N]` and `modes: [Mode; N]` use **Structure of Arrays (SoA)** storage: each scalar leaf has its own contiguous array, including enum tags and payload lanes. Nested records and 64-bit leaves are supported; records with embedded array fields cannot themselves be array elements. Use `points[i].x += dx`, `out += points[i].x` or `point <=> points[i]`. Bounds are checked in both directions. For an enum array, exchange an element into an enum variable, match it, then exchange it back (a `with` setup can do the exchange). Whole arrays pass as `&[Point; N]` or `&mut [Point; N]`. Scalar array and record-field expressions use reversible loads with automatic uncomputation.

Edition 2027 supports scalar array reads in expressions, assertions, locals, delocals, loop bounds and both `if` and `fi`: for example, `out += a[i] * b[j]`, `dst[i] += a[i] + b[j]`, and `out += b[a[i]]`. Global, shared, mutable, struct-field and local arrays use the same rule, including wide scalar elements. An update must preserve every array and index read by its expression (Law L2). Secret elements retain their secrecy and indices must be public (Law L8). Each axis is bounds checked in both directions. The direct `x ^= a[i]` form keeps its layout with no scratch words; an operator after the read makes it an update, so `x ^= a[i] & m` is `x ^= m & a[i]`. Legacy scalar expression reads still report `R-WF-024`.

Array-based conditions normalize each nonzero value to true. An explicit `fi` reads the exit state after the branch and must have the entry truth value; a mismatch stops with `SAssert`. Without `fi`, branches must preserve all arrays and variables read by the entry condition, including through swaps and calls. Loop bodies must preserve their bound arrays and indices. See [the scalar array expression example](ed2027/array_expr_reads.rc).

### Compile-time parameters and expressions

Declare `fn f<const N: u32>(src: &[u32; N], dst: &mut u32) { ... }`. A parameter `a: &[u32]` or `a: &mut [u32]`, with no length, is a slice (Slices, below). Call `cant f::<4>(&src, &mut dst)` or `recant f::<4>(&src, &mut dst)`; the compiler specializes the function at compile time. A bare length parameter `N` can be inferred from an array argument. Supply explicit arguments when inference cannot determine it; inference does not solve an expression such as `N * 2` for `N`.

Constant expressions work in lengths (`[u32; N * 2]`, `[Point; N + 1]`), loop bounds (`0..N - 1`), calls (`cant f::<N / 2>(...)`) and attributes (`#[budget(data <= N * 4)]`). They read literals, constants, bound const parameters and `const fn` calls, never run-time variables, also inside an imported module: `cant g::<N, (9 - log2(N))>(...)`. Use parentheses for shifts or comparisons in these positions, such as `::<(N >> 1)>`. A shift amount that is such a constant, such as `x << (9 - log2(N))` or `x << K` for a typed `const K: u32`, compiles to the same literal shift as `x << 5` when a literal amount is valid for the operand type (#2080); on a `u8`, `u16`, `u32` or 64-bit operand, an amount at or past its width stays a run-time shift. On a `word` operand any constant amount becomes a literal shift. Either way, an amount at or past the operand's width gives 0 (`>>$`: the sign fill). Constant word arithmetic is modular 32-bit arithmetic; resulting lengths and ranges still must pass their validity checks. Functions and methods support const parameters; this is not general type polymorphism.

### Inherent methods

An `impl Point { ... }` attaches functions to a struct or enum defined in that module. The first parameter may be `&self`, `&mut self` or bare `self` (exclusive reference). Secret forms include `secret &self`, `secret &mut self` and `secret self`. `cant p.add(&delta)` passes the receiver implicitly; `recant p.add(&delta)` runs the same method backward. Nested receivers such as `mesh.origin` and const method arguments such as `p.sum::<2>(...)` are supported.

A function without `self`, such as `fn init(dst: &mut Point)`, is associated with the type and called as `cant Point::init(&mut p)`. It is not a constructor that returns a value. Methods support contracts and attributes. An imported type or an alias cannot own a new `impl`; put methods on the original type in its defining module. Duplicate methods are errors. L2 includes the receiver: `cant p.add(&p.x)` conflicts with `&mut self`, even if the method only writes another field.

### Scoped records and indexed methods (#1220)

`local tmp: Point { ... } delocal tmp` creates a zero struct or enum record. Every leaf must be zero again at exit. A `with` setup can instead declare `let tmp: Point`; its setup is undone after the body. Composite locals can contain nested records, enum payloads and wide scalar fields. Scalar locals still require an initializer, such as `local t: u32 = 0 { ... } delocal t = 0`.

Edition `"2027"` also accepts initialized composite locals. In a `with` setup, write `let p: Point = Point { x: source, y: 2 }`, `let t: (u32, u64) = (source, 3)`, or `let a: [u32; 2] = [source; 2]`. Struct literals accept any field order and trailing commas; tuple and array literals can nest. A single parenthesized value remains a scalar expression. Runtime and constant composites, including record-array elements, can be copied into a local of exactly the same type. Later bindings can read earlier bindings. The setup is undone in reverse order with zero erased bits. An initializer cannot read its own binding. Neither the body nor later setup statements can change its dependencies. Public leaves cannot receive secret values; use `let secret` or `local secret` when needed.

`local p: Point = initial { body } delocal p = final` XOR-initializes each zero leaf, runs the body, XOR-removes each final leaf, and checks zero. The body may transform `p` in place. Either initializer may be omitted to require zero at that end. Fields, scalar types and ranges, tuple arity, and array lengths must match. A wrong final value stops with `SAssert`; it does not erase the residual value. These forms reverse symmetrically. See [composite locals](ed2027/composite_locals.rc).

A record-array element can be borrowed directly: `cant pts[i].add(&delta)` and `cant Point::add(&mut pts[i], &delta)` select the same receiver. `recant` reverses either call. Nested forms such as `mesh.pts[i].sum::<2>(&mut out)` are supported. The index is public and bounds checked. The receiver remains exclusive: another argument cannot borrow an overlapping part of the same array. See [local records and indexed methods](ed2027/local_records_and_indexed_methods.rc).

### Const-generic types and implementations (#1222)

Types can declare word parameters: `struct Ring<const N: u32> { buf: [u32; N], head: u32 }` and `enum Choice<const N: u32> { Empty, Data(Ring<N>) }`. Use a concrete type such as `Ring<4>` in storage declarations, parameters and aliases (`type Ring4 = Ring<4>`). Array lengths and nested type arguments can use constant expressions. This parameterizes values, not arbitrary element types.

`impl<const N: u32> Ring<N> { ... }` defines methods for all valid specializations. A method can also have its own parameters, called as `r.repeat::<2>(&value)` or `Ring::<4>::repeat::<2>(&mut r, &value)`. Concrete disjoint implementations such as `impl Ring<2>` and `impl Ring<4>` can define the same method name for their respective types. Overlapping implementations cannot define duplicate methods. Define implementations in the type's own module. See [const-generic types](ed2027/const_generic_types.rc).

### Self and associated items (Wave 7)

Inside an `impl`, `Self` is the owning struct or enum, including the bound specialization of a const-generic type. Use it in parameter types (`other: &Self`, `other: &mut Self`, `items: &[Self; K]`), secret parameters, and supported local or `let` record declarations. Existing record layout and borrow rules still apply. `Self::Variant` works in match patterns and tag comparisons; `Self::CONST` names an associated constant. Associated constants may use impl const parameters.

Call `cant Self::method(...)` or `recant Self::method(...)`, with optional method arguments such as `::<2>`. Type aliases select the original implementation: `cant PointAlias::swap_axes(&mut p)`, `recant Ring4::reset(&mut r)` and imported `lib::Alias::method` calls use the same rules. An alias does not define a new type or implementation. Outside an `impl`, edition 2027 rejects `Self` with a context diagnostic. Edition 2026 still accepts `Self` as a variable name.

Edition 2027 accepts typed constants: `const LIMIT: u32 = 16`, `const IV: [u32; 4] = [1, 2, 3, 4]`, and `const PAD: [u8; 8] = [0x5A; 8]`. Array aliases, associated constants and imported constants work. All scalar element types are supported. Arrays require 1 through 1024 elements, an exact length match, and values in the element type's range. Signed literals and `i64::MIN` are supported. `len(K)` works in constant and runtime expressions. An array, tuple or record literal can be the left operand of a binary operator in a `const` value without parentheses: `const EQ: bool = [1, 2] == [1, 2]`, `(1, 2) != (1, 3)` and `Point { x: 1, y: 2 } == Point { x: 1, y: 2 }`; a record operand that starts with a shorthand field needs a comma after it (`One { x, } == One { x: 4 }`). In edition 2027 the index of a byte string (`b"abc"[1]`) starts on the line of the literal; a `[` on the next line starts a new value.

A constant index folds to a typed element. A public runtime index uses a bounds-checked binary decision tree and a temporary that is automatically uncomputed, with zero erased bits. A secret index is refused. An update cannot change its own lookup index; a loop cannot change an index read by its bounds. Constants cannot be mutated or borrowed as mutable storage. Use `dst ^= K`, `dst += K`, or `dst -= K` to update a mutable array with the same element type and length. See [constant arrays](ed2027/const_arrays.rc).

Wave 6 also supports whole-record and array-element swaps (`p <=> q`, `a[i] <=> a[j]`), array lengths (`len(a)` and `len(self.buf)`), and associated constants in expressions and constant arguments. Bounds are checked, secret addresses are rejected, and overlapping exclusive operands are rejected except an identical array-element swap, which is a no-op. See [swaps, lengths and constants](ed2027/swaps_len_assoc_consts.rc) and [runtime and reversed loops](ed2027/runtime_for_loops.rc).

### Edition 2027 standard library

Import a module with `import "std/bits.rc" as bits`, then call `cant bits::gray_encode(&mut word)`. `std/` resolves to `spec/lang/examples/scoped/`; `RECANT_STDLIB` can select another library directory. Qualified imports keep type and function names separate. These are reusable declaration modules; [the standard library showcase](ed2027/stdlib_showcase.rc) imports the first five and has checked forward and inverse vectors. [Self and slices](ed2027/self_and_slices.rc) adds the sixth module.

| Import | Types and operations |
|---|---|
| [`std/bits.rc`](examples/scoped/bits.rc) | `gray_encode` (inverse is Gray decode), `bitrev32`, `bitrev_acc`, `popcount_acc`, `parity_acc`, `rot_mix`, `prefix_xor<N>` |
| [`std/vec.rc`](examples/scoped/vec.rc) | `Vec2`, `Vec3`: `add`, `sub`, `swap_xy`, `dot_acc`, `scale_acc<K>`; `translate_all2<N>` and `translate_all3<N>` use indexed SoA methods |
| [`std/fixed.rc`](examples/scoped/fixed.rc) | `Q16`: `add`, `sub`, `abs_acc`, `clamp_acc`, `half_acc`; `PidState::step<KP, KI, KD>` |
| [`std/crypto.rc`](examples/scoped/crypto.rc) | Secret `ChaChaQuad::quarter_round` (RFC 8439), `FeistelBlock::round` and `rounds<R>`, `SipState::sip_round` (32-bit HalfSipHash) |
| [`std/ring.rc`](examples/scoped/ring.rc) | `Ring<N>`: `write_xor`, `peek_acc`, `advance`; `Adler32` and `XorChecksum`: single-input and `feed_block<N>` methods |
| [`std/slice.rc`](examples/scoped/slice.rc) | `reverse<N>`, `reverse_all<N>`, `rotate_left<N>`, `swap_ranges<N>`, `prefix_sum<N>` and `xor_range<N>` on bounded regions of fixed arrays |
| [`std/dsp.rc`](examples/scoped/dsp.rc) | Integer Haar and CDF 5/3 wavelets, signed FIR accumulation and eight Paeth rotation angles |
| [`std/hash.rc`](examples/scoped/hash.rc) | RFC 8439 ChaCha20 blocks, IEEE CRC-32 byte/block updates and PRESENT nibble substitution |
| [`std/search.rc`](examples/scoped/search.rc) | Sortedness, count, first extrema, binary search and reversible four-word sorting |
| [`std/matrix.rc`](examples/scoped/matrix.rc) | Square transpose, rectangular transpose/add/product accumulation, trace, row/column swaps and row shear |
| [`std/codec.rc`](examples/scoped/codec.rc) | ZigZag, Morton interleaving, byte packing, delta coding, Gray code and packet whitening |
| [`std/bignum.rc`](examples/scoped/bignum.rc) | Multi-limb addition, subtraction, comparison, predicates, rotation, widening product and modular addition |
| [`std/galois.rc`](examples/scoped/galois.rc) | GF(2^8), AES byte and column transforms (table forms for public bytes, constant-time `_ct` forms for secret bytes), CRC-32 and Reed-Solomon syndrome steps |
| [`std/sort.rc`](examples/scoped/sort.rc) | Four- and eight-word unsigned, signed and key-value sorting networks, sortedness, inversion count and median |
| [`std/prng.rc`](examples/scoped/prng.rc) | In-place Xorshift32 and Xorshift64 steps, a Weyl-sequence ARX Feistel step and a two-word ARX mixer |
| [`std/ecc.rc`](examples/scoped/ecc.rc) | Hamming(7,4) encode and syndrome, SECDED(8,4) encode and correction, and 2D Morton pack and unpack |
| [`std/transform.rc`](examples/scoped/transform.rc) | In-place delta coding, integer Haar lifting for pairs and arrays, and a keyed ARX Feistel shuffle |
| [`std/checksum.rc`](examples/scoped/checksum.rc) | CRC-8-SMBus, CRC-16-CCITT-FALSE, Fletcher-16, Adler-32, XOR-8 and LRC-8 byte and block updates |
| [`std/filter.rc`](examples/scoped/filter.rc) | PNG Sub, Up, Average and Paeth scanline filters, YCoCg-R and JPEG 2000 RCT colour transforms, and Le Gall 5/3 integer lifting |
| [`std/cipher.rc`](examples/scoped/cipher.rc) | XTEA, Speck 64/128, Simon 64/128 and LEA-128 block encryption in place, with compile-time key schedules |
| [`std/permute.rc`](examples/scoped/permute.rc) | 8x8 and 32x32 bit-matrix transposes, a 4x4 byte shuffle, FFT bit reversal, Move-to-Front coding and swap-schedule permutations in place |
| [`std/number.rc`](examples/scoped/number.rc) | Compile-time GCD, modular product, power and inverse; modular add, negate, double, multiply-add and multiply in place, an NTT butterfly and a radix-2 NTT in place |
| [`std/sponge.rc`](examples/scoped/sponge.rc) | NIST SP 800-232 Ascon-p (320-bit), Gimli (384-bit) and Sparkle Alzette (64-bit) permutations in place; `recant` applies each inverse |
| [`std/sha2.rc`](examples/scoped/sha2.rc) | FIPS 180-4 SHA-256 message schedule, round and block compression with zero erasure, their `_ct` forms on `secret` words, and an in-place block update that burns the previous chaining value |
| [`std/aes.rc`](examples/scoped/aes.rc) | FIPS 197 AES-128 key-schedule step, key expansion and block encryption in place; decryption is `recant` of encryption; `_ct` procedures for secret keys and states |
| [`std/arena.rc`](examples/scoped/arena.rc) | `Arena<N>`: a bump arena whose blocks are run-time slices; `alloc`, `release` (`recant alloc`), and `free` and `reset`, which burn the words they give back |
| [`std/ekf_q16.rc`](examples/scoped/ekf_q16.rc) | The 4-state range-bearing EKF of `recant_workloads::ekf_q16`, bit for bit: `ekf_q16_predict` and `ekf_q16_update` (Q16.16 state, Q32.32 covariance, Joseph form, range-only fallback, overflow status) into zero outputs with zero erasure; `ekf_q16_predict_work` and `ekf_q16_update_work` do the same arithmetic one time and keep the forward work in zero records of the caller (`PrdW`; `UpdW` and `UpdP`), with zero erasure, so that a caller can burn the records in place of the uncompute run |
| [`std/pid_q15.rc`](examples/scoped/pid_q15.rc) | One step of the Q15 PID controller of `recant_workloads::pid::PidQ15::step`, bit for bit: Q16.16 gains, derivative on the measurement, the first-sample rule, the integrator clamp to `[min(out_min, 0), max(out_max, 0)] 2^16` and the rounded, saturated output. `pid_q15_step` writes the next `PidQ15State` and the output into zero outputs and keeps its inputs, with zero erasure; an input outside the domain stops both directions with SAssert. The all-zero state is a new controller; a caller that replaces the state burns the previous one |
| [`std/fft.rc`](examples/scoped/fft.rc) | Radix-2 Q15 FFT and inverse FFT for N = 8 to 256, bit-exact with `recant_workloads::fft::fft_q15` and `ifft_q15`, its scaled butterfly, bit-reversal permutation, constant twiddles and squared bin magnitudes; the input is kept and `recant` subtracts the transform. `fft_q15_keep` and `ifft_q15_keep` keep their stage layers in a work record for the caller's `with` to uncompute, so there each stage runs once forward and once back |
| [`std/fft_stage.rc`](examples/scoped/fft_stage.rc) | The butterfly stages of `std/fft.rc` in constant geometry on packed layer words with zero erasure: the scaled butterfly lane, stage 0 with the bit reversal in its reads, the later stages and the last stage; the twiddles come from the caller, so they serve both directions |
| [`std/cordic.rc`](examples/scoped/cordic.rc) | Q16.16 CORDIC of `recant_workloads::cordic`, bit for bit: vectoring mode (`cordic_vector`: magnitude and atan2) and rotation mode (`cordic_rotate`: a vector turned by an angle; `cordic_cos_sin`), 20 steps on 16 guard bits and one multiply by the inverse gain. Each step keeps its direction bit and a shifted copy in a `CordicWork` record for the caller's `with` to uncompute, so each step runs once forward and once back, with zero erasure |
| [`std/poly1305.rc`](examples/scoped/poly1305.rc) | RFC 8439 Poly1305 on a secret one-time key in constant time with zero erasure: `poly1305_absorb` keeps a history of accumulators, and `poly1305_tag` and `poly1305_mac` give the tag |
| [`std/aead.rc`](examples/scoped/aead.rc) | RFC 8439 AEAD_CHACHA20_POLY1305 on a secret key with zero erasure: a ChaCha20 block in column records, the one-time key, `aead_seal`, and `aead_open` with a constant-time tag check |
| [`std/xcorr.rc`](examples/scoped/xcorr.rc) | Exact cross-correlation of two Q15 sequences over every lag, bit-exact with `recant_workloads::xcorr::direct`, and its peak lag, the delay between two sensors in leak detection; the inputs are kept and `recant` subtracts the result. `xcorr_peak_keep` keeps the correlation and the peak search in a work record for the caller's `with`, so there each runs once forward and once back. `xcorr_via_fft` is the FFT form, bit-exact with `recant_workloads::xcorr::via_fft` for `NX + NY - 1` in 5 to 256 and a constant shift `S < 48`, and `xcorr_via_fft_keep` keeps its three transforms for the caller's `with` |
| [`std/wavelet.rc`](examples/scoped/wavelet.rc) | Daubechies-4 integer lifting wavelet, bit-exact with `recant_workloads::wavelet`: `d4_forward` (one level, even N >= 4) and `d4_forward_levels` (`L` levels, each on the approximation of the last) in place, with interleaved coefficients, Q16 constants and a periodic boundary. Each lifting step is a reversible update, so there is no kept work and zero erasure; `recant` is the exact inverse, `d4_inverse_int` |
| [`std/x25519_field.rc`](examples/scoped/x25519_field.rc) | Arithmetic modulo 2^255 - 19 for `std/x25519.rc` on 22 secret 12-bit digits in 32-bit words: sum, difference, masked select, product, square and product by `a24`, in constant time with zero erasure |
| [`std/x25519.rc`](examples/scoped/x25519.rc) | RFC 7748 X25519 on a secret scalar in constant time with zero erasure, bit-exact with `recant_workloads::x25519`: `x25519_work` keeps the ladder states and the inversion chain, `x25519_finish` gives the result, and `x25519` is both in a `with` |
| [`std/huffman.rc`](examples/scoped/huffman.rc) | DEFLATE Huffman codes with zero erasure, bit-exact with `recant_workloads::huffman`: `limited_lengths` (code lengths of at most `L` bits by package-merge, for `N >= 2` symbols, `L` in 1 to 15, at most `2^L` used symbols and a sum of frequencies that keeps each weight in 32 bits), `canonical_codes` (RFC 1951 section 3.2.2) and `count_lengths` (16 lengths). `limited_lengths_keep` keeps the package-merge lists in a `HuffmanWork` record for the caller's `with`, so there they are built once forward and once back |
| [`std/lz77.rc`](examples/scoped/lz77.rc) | The DEFLATE LZ77 parse of one block with zero erasure, bit-exact with `recant_workloads::lz77`: `lz77_parse::<N, C, LAZY>` (hash chains of 3-byte prefixes through a head table of 1024 buckets, at most `C >= 1` candidates for each search, matches of 3 to 258 bytes at most 32768 bytes back, and the greedy parse or, with `LAZY` nonzero, the one-step lazy rule) adds one token word for each token (the literal byte, or `len << 16` plus `dist` for a match) and the token count. `lz77_parse_keep` keeps the chains and the matches in an `Lz77Work` record for the caller's `with`, so there the searches run once forward and once back. Input across more than one block is not supported |
| [`std/deflate_codes.rc`](examples/scoped/deflate_codes.rc) | The tables of a DEFLATE block for `std/deflate.rc` with zero erasure: symbol frequencies, length-limited canonical Huffman codes, the code-length run-length coding, and the fixed codes |
| [`std/deflate.rc`](examples/scoped/deflate.rc) | DEFLATE encoder of one block with zero erasure, bit-exact with `recant_workloads::deflate::compress`: `deflate_block::<N, C, LAZY, OUT>` measures the stored, fixed and dynamic forms and writes only the smallest, from a byte-aligned bit position, for an empty input or `N` bytes; an input across more than one block is not supported |
| [`std/zlib.rc`](examples/scoped/zlib.rc) | zlib stream (RFC 1950) of one DEFLATE block with zero erasure, bit-exact with `recant_workloads::zlib::compress`: `zlib_compress::<N, C, LAZY, OUT>` writes the header, the block and the big-endian Adler-32; reading a stream is not supported |
| [`std/fir_q15.rc`](examples/scoped/fir_q15.rc) | Block Q15 FIR filter from rest with zero erasure, bit-exact with `recant_workloads::fir::filter`: `fir_q15::<N, K>` adds to each output the exact 64-bit sum of its products, rounded half up to Q15 and saturated to `-32768..=32767`; a tap or sample word that is not a sign-extended Q15 value stops it with SAssert, in both directions. `fir_q15_keep` keeps the sums in a `FirWork` record for the caller's `with`, so there they run once forward and once back |
| [`std/beamform.rc`](examples/scoped/beamform.rc) | Delay-and-sum beamformer with zero erasure, bit-exact with `recant_workloads::beamform`: `beamform::<M, N, B>` adds the power of each of `B` beams of `M` windows of `N` Q15 samples, steered by a table of integer sample delays (samples before the window are zero), and the peak beam (the smallest beam number on a tie). Each sum is exact: a beam is at most `M 2^15` and a power at most `N M^2 2^30`. A sample that is not a sign-extended Q15 value, or a delay of `N` or more, stops it with SAssert, in both directions. `beamform_keep` keeps the beams, the powers and the peak search in a `BeamWork` record for the caller's `with` |
| [`std/spike.rc`](examples/scoped/spike.rc) | Neural spike detection and template sorting with zero erasure, bit-exact with `recant_workloads::spike`: `spike_sort::<M, N, W, K, P, S>` adds, for each of `M` windows of `N` Q15 samples, a spike flag, the alignment point (the smallest of the `S` samples from the first sample of `P..=N - W + P` strictly below the threshold, cut at `N - W + P`, the first on a tie), the class (the nearest of `K` templates of `W` samples by the exact sum of squared differences, the smallest class on a tie) and its distance. A snippet of `W` samples, `P` before the alignment point, always fits: a sample outside `P..=N - W + P` is never a crossing. A distance is at most `W 65535^2`. A sample or template word that is not a sign-extended Q15 value stops it with SAssert, in both directions. `spike_sort_keep` keeps the search in a `SpikeWork` record for the caller's `with` |
| [`std/hmac.rc`](examples/scoped/hmac.rc) | HMAC-SHA-256 (RFC 2104, FIPS 198-1) on a secret key in constant time with zero erasure, bit-exact with `recant_workloads::hmac`, built on `std/sha2.rc` `sha256_compress_ct`: `hmac_sha256::<N>` XORs the tag of `len` bytes of a big-endian `[u32; N]` message under the 64-byte key block `K0` (a key of at most 64 bytes, then zero bytes) into a zero public tag, each word through one `declassify`, in four compressions; `hmac_sha256_verify` releases only whether a received tag is the tag. The supported lengths are `1 <= len <= 55` and `len <= 4 N` (one data block); another `len` stops with SAssert, in both directions. `hmac_sha256_keep` keeps the chaining values and the blocks in an `HmacWork` record for the caller's `with` |
| [`std/qgemm.rc`](examples/scoped/qgemm.rc) | INT8 quantized GEMM with TFLite's fixed-point requantization and zero erasure, bit-exact with `recant_workloads::quant` and `recant_workloads::qgemm`: `qgemm::<M, K, N>` adds the int8 product of `M x K` activations and `N x K` weights (zero points `za` and `zw`) plus an int32 bias of `N` entries, requantized per channel by a Q31 multiplier and a shift, with the output zero point and the activation clamp, to a zero output; `qgemm_per_tensor` takes one multiplier and shift for all channels, and `qgemm_accumulate` adds the exact int32 accumulators. `qgemm_srdhm` (with no division), `qgemm_rdbp`, `qgemm_mbqm` and `qgemm_requantize` are TFLite's `SaturatingRoundingDoublingHighMul`, `RoundingDivideByPOT`, `MultiplyByQuantizedMultiplier` and requantization. Int8 values are sign-extended `i32` words; the multiplier and the shift are integer inputs, because `quantize_multiplier` works on `f64` and stays in Rust. A shift outside `-31..=31`, a left shift or an accumulator that overflows `i32`, `act_min > act_max` or an int8 word outside `-128..=127` stops it with SAssert, in both directions. The inputs are kept; `recant` subtracts the output |
| [`std/qconv.rc`](examples/scoped/qconv.rc) | INT8 im2col with zero-point padding and 2 x 2 max pooling with zero erasure, bit-exact with `recant_workloads::qconv::im2col` and `max_pool_2x2`, for NHWC tensors of `B x H x W x C` int8 words: `qconv_pad` adds the padded input (the input zero point at each padded position), `qconv_im2col::<B, H, W, C, KH, KW, SH, SW, PT, PB, PL, PR>` adds the whole im2col matrix (one row per output position in NHWC order, each row `KH KW C` values in `(i, j, c)` order), `qconv_im2col_rows` adds the `R` rows of the positions `(b, oy, ox)` to `(b, oy, ox + R - 1)` from a padded input (a caller pads once and takes the matrix in blocks), and `qconv_max_pool_2x2` adds the int8 maximum of each 2 x 2 window, stride 2, an odd last row or column dropped. `std/qgemm.rc` on the matrix gives the convolution. An int8 word of the input or the zero point out of range, a zero stride, a kernel larger than the padded input and positions outside the output stop with SAssert, in both directions, before a word changes. The inputs are kept; `recant` subtracts the output |

`std/prng.rc`, `std/ecc.rc` and `std/transform.rc` have zero-erasure budgets on every procedure and `const assert` reference vectors. `xorshift32_step` and `xorshift64_step` use Marsaglia's shifts (13, 17, 5 and 13, 7, 17); `recant` returns the previous state. `weyl_feistel_step` advances `lo` by `0x9E3779B9` and mixes it into `hi`. These generators are not cryptographic. Hamming bit `k` holds codeword position `k + 1`, so a nonzero syndrome names the flipped bit. `secded84_correct` needs `error_pos` and `status` at zero. It sets `status` to 0 (clean), 1 (single error corrected) or 2 (double error, word unchanged). `error_pos` is 1 to 7 for Hamming bit `error_pos - 1`, 8 for parity bit 7, and 0 otherwise. The error location is kept, not erased: `recant` restores the received word. Morton procedures use the low 16 bits of each coordinate. All generic array transforms in `std/transform.rc` require `N >= 2`. `recant delta_encode` computes the prefix sum. `haar_lift_pair` stores `odd - even` in `odd` and `even + floor((odd - even) / 2)` in `even`. It is exact for all `i32` values. `haar_lift_array` transforms pairs `(2k, 2k+1)`; for odd `N >= 3` the last element does not change. `feistel_shuffle` is reversible scrambling, not encryption.

The [checksum showcase](ed2027/checksum_showcase.rc) runs every `std/checksum.rc` family on catalogue check strings: CRC-8-SMBus and CRC-16-CCITT-FALSE on `123456789` (`0xF4`, `0x29B1`), Fletcher-16 on `abcde` (`0xC8F0`), Adler-32 on `Wikipedia` (`0x11E60398`), and XOR-8 and LRC-8 on a Modbus frame. Every procedure has a zero-erasure budget, and `const assert` reference functions check the same vectors. The CRCs are MSB first with no final XOR; callers supply the initial value (`0x00` for CRC-8-SMBus, `0xFFFF` for CRC-16-CCITT-FALSE). Each CRC bit step is a bijection because both polynomials are odd, so `recant` restores the previous register with no table. `fletcher16_byte` and `adler32_byte` use reversible modular addition. They require both residues below the modulus (255 or 65521) and stop with SAssert otherwise, in both directions. Start Fletcher-16 at `0, 0` and pack `sum2 << 8 | sum1`; start Adler-32 at `1, 0` and pack `b << 16 | a`. Each `*_block::<N>` procedure reads the first `n` bytes and requires `n <= N`. `xor8_block` XORs bytes into its accumulator; `lrc8_block` subtracts them modulo 256 and requires `acc < 256`, so from 0 it gives the Modbus ASCII LRC. Message bytes are kept; `recant` removes them again.

The [filter showcase](ed2027/filter_showcase.rc) runs every `std/filter.rc` family: the four RFC 2083 PNG filters on one scanline, YCoCg-R and the JPEG 2000 reversible component transform on RGB corners and signed samples, and Le Gall 5/3 lifting on a step edge. Every procedure has a zero-erasure budget, and `const assert` reference functions (`paeth_predictor`, `ycocg_r_ref`, `rct_ref`, `legall53_ref`) check reference vectors. The PNG procedures take `[u8; N]` rows with `N >= 1` and bytes below 256. They subtract the predictor modulo 256 from the last byte to the first, with 0 for neighbours outside the row, so `recant` reconstructs the row from left to right. `png_avg` adds left and up in 32 bits before the shift, so `255 + 255` predicts 255. `paeth_acc` adds the Paeth predictor to its output; ties prefer left, then up. `ycocg_r_pixel` maps `(R, G, B)` to `(Y, Co, Cg)` and `rct_pixel` maps `(R, G, B)` to `(Y, Cb, Cr)` in place, in that channel order. Both use arithmetic shifts and are exact for all `i32` values; the RCT does not wrap for samples up to 30 bits. The `*_block::<N>` forms transform three channel arrays pixel by pixel. `legall53_lift::<N>` requires even `N >= 2` and stops with SAssert otherwise, in both directions. It uses whole-sample symmetric extension: odd indices become detail and even indices become approximation, and `recant` runs the exact 5/3 synthesis. A constant signal gives zero detail, and a linear ramp gives zero detail except at the right edge.

The [cipher showcase](ed2027/cipher_showcase.rc) encrypts the published test vector of each `std/cipher.rc` cipher, and `recant main` decrypts every block. Every procedure has a zero-erasure budget, and `const assert` reference functions (`xtea_block`, `speck64_128_block`, `simon64_128_block`, `lea128_block`) check the published vectors. `xtea_encrypt` runs 32 cycles (64 Feistel rounds) on `(v0, v1)` with `DELTA = 0x9E3779B9`; `xtea_encrypt_rounds::<R>` runs `R` cycles. Speck, Simon and LEA take expanded round keys: compute them with `const fn` `speck64_128_schedule`, `simon64_128_schedule` (27 and 44 words) or `lea128_schedule` (144 words, six per round), then pass them to `*_encrypt_rk`. Speck and Simon follow the NSA word order: the block is `(x, y)` with `x` the high word, and the key is `[k0, l0, l1, l2]` (Speck) or `[k0, k1, k2, k3]` (Simon), so the NSA key `1b1a1918 13121110 0b0a0908 03020100` is `[0x03020100, 0x0b0a0908, 0x13121110, 0x1b1a1918]`. LEA-128 uses little-endian 32-bit words for the key and the `[u32; 4]` block. `speck64_round` and `simon64_round` apply one round with one round key. Round counts and round-key indices are public. These are block-cipher building blocks with no mode of operation, padding or authentication; the API does not mark keys secret, so use `std/crypto.rc` patterns when values must not leak.

The [permute showcase](ed2027/permute_showcase.rc) runs every `std/permute.rc` transform once, applies the 32x32 transpose twice, and decodes Move-to-Front coding with `recant mtf_encode`. Every procedure has a zero-erasure budget, and `const assert` reference functions (`transpose_ref`, `byte_shuffle_ref`, `bitrev_ref`, `mtf_ref`, `fisher_yates_ref`) check reference vectors. `bit_transpose_8x8` and `bit_transpose_32x32` move bit `j` of row `i` to bit `i` of row `j`. `byte_shuffle_u32_4` moves byte `k` of word `j` to byte `j` of word `k`. These three are involutions: each stage XOR-swaps masked lanes between two rows, and the three XORs restore their own swap amount. `bitrev_permute::<N>` swaps `arr[i]` with `arr[rev(i)]`, where `rev` reverses the low `log2(N)` bits, and is also an involution. It requires a power-of-two `N >= 2` and stops with SAssert otherwise, in both directions. `mtf_encode::<N, M>` replaces each `data[i]` with its index in `alpha` and rotates that symbol to `alpha[0]`. `alpha` must hold distinct symbols, including every symbol of `data`, and must stay with the coded data: `recant mtf_encode` is exact Move-to-Front decoding. `fisher_yates_permute::<N>` swaps `arr[i]` with `arr[swaps[i]]` for `i` from 0 to `N - 1`. It requires `i <= swaps[i] < N` and stops with SAssert otherwise; `swaps[i] == i` is a valid no-op. `recant` applies the inverse permutation.

The [number showcase](ed2027/number_showcase.rc) runs each `std/number.rc` operation once over the Kyber prime 3329, an 8-point NTT with `ROOT = 749`, and a 4-point NTT over 998244353 with `ROOT = 911660635`; `recant` inverse NTTs restore both polynomials. Every procedure has a zero-erasure budget, and `const assert` vectors check the `const fn` references `gcd`, `mod_mul`, `mod_pow`, `mod_inv` (extended Euclid on `i64`) and `ntt_ref` (the direct `O(N^2)` DFT). `mod_add` and `mod_neg` require `q > 0` and operands below `q`; `recant mod_add` is modular subtraction and `mod_neg` is an involution. `mod_dbl`, `mod_mul_add`, `mod_mul_inplace`, `ntt_butterfly` and `ntt_radix2` require an odd modulus `3 <= q <= 0x7FFFFFFF` and operands below `q`. `recant mod_dbl` halves modulo `q`. `mod_mul_add` adds `c * x` by double-and-add in a `with` block. `mod_mul_inplace` multiplies `x` by `c` and requires `(c * c_inv) mod q == 1`, which it checks at run time; `recant` multiplies by `c_inv`. `ntt_butterfly` maps `(u, v)` to `(u + w*v, u - w*v)` with no ancilla, and its `recant` gives `((a + b) / 2, (a - b) / 2w)`. `ntt_radix2::<N, Q, ROOT>` requires a power-of-two `N >= 2` and a primitive `N`-th root `ROOT < Q`; because each inverse butterfly halves, `recant ntt_radix2` is the exact inverse NTT with no separate scaling pass. `ntt_kyber8` is the 8-point Kyber instance. All preconditions stop with SAssert in both directions.

The [sponge showcase](ed2027/sponge_showcase.rc) runs Ascon-p12 on the SP 800-232 Ascon-Hash256 IV, Gimli on the CHES 2017 test state and Alzette with Sparkle constant `c0`; `recant main` restores all three inputs. Every procedure has a zero-erasure budget, and `const assert` reference functions (`ascon_p_ref`, `gimli_ref`, `alzette_ref`) check the published vectors. Ascon words are `[x0, x1, x2, x3, x4]` as `[u64; 5]`, the SP 800-232 bit order. `ascon_p::<R>` runs `R` rounds with the last `R` of the 12 round constants; it requires `1 <= R <= 12`, and other counts are refused at compile time. `ascon_p12`, `ascon_p8` and `ascon_p6` are the standard instances, and `ascon_round` applies one round with constant `rc`. The S-box keeps two temporaries and uncomputes them with the exact chi inverse. Each linear-layer word is uncomputed with the GF(2) inverse of its circulant, which `circulant_inv` computes at compile time. `gimli_permute` runs rounds 24 down to 1 on `[u32; 12]`, column `c` being words `c`, `4 + c` and `8 + c`. Each SP-box clears the old column bit by bit from the top, because output bit `j` depends only on input bits `j` and below. `alzette` takes `(x, y)` and the round constant `c`, so `c` is any of the Sparkle constants `0xB7E15162` to `0xC2B3293D`. Rounds and constants are public. These are permutations only, with no padding, hash, AEAD or mode, and the API does not mark state secret.

`std/sha2.rc` computes the FIPS 180-4 SHA-256 compression function on sixteen big-endian message words; padding and the length block are the caller's. `sha256_compress` requires a zero `next` and stops with SAssert otherwise. It keeps `prev` and `block`, so `recant` clears `next`. The message schedule is a `with` setup, and the 64 rounds run in place on the output words, so nothing is burned. `sha256_block` updates a chaining value in place. The feed-forward is not a bijection, so it burns the 256 bits of the previous value (`erased_bits <= 256`) and its inverse stops with SHorizon; use `sha256_compress` to keep every chaining value. A call must match `secret` leaf by leaf, so `sha256_schedule_ct`, `sha256_round_ct` and `sha256_compress_ct` do the same steps on `secret` words, in constant time, for a keyed hash such as `std/hmac.rc`; `sha256_compress_ct` also requires a zero `next`, and a nonzero `next` stops at its `delocal` (SAssert). The run lines of the module hash `abc`, the empty string and two two-block messages. `std/aes.rc` imports the S-box, ShiftRows and MixColumns of `std/galois.rc`. `aes128_key_step` applies one AES-128 key-schedule step in place, and `recant` returns the previous round key. `aes128_expand_key` requires a zero `rk` and writes the eleven round keys, sixteen bytes each; only the last sixteen bytes of `rk` are checked, so a nonzero byte before them gives wrong round keys and no stop. `aes128_encrypt_block` encrypts in place, and `aes128_decrypt_block` is `recant aes128_encrypt_block`. Every AES procedure has a zero-erasure budget. There are two paths. Use the `_ct` procedures (`aes128_key_step_ct`, `aes128_expand_key_ct`, `aes128_encrypt_block_ct` and `aes128_decrypt_block_ct`) for secret keys and states: their parameters are `secret`, and their S-box is computed in the tower field GF((2^4)^2), with no table and no branch on the data. One `_ct` block takes about 1.4 million PISA-T steps, so its tests run with `--steps`. Use the table procedures only for public data: their S-box reads tables with the byte as the index, and a secret argument is refused with R-SEC-004. `main` expands `cipher_key` and then encrypts `block`, or decrypts it when `decrypt` is true. The run lines of the module encrypt the FIPS 197 Appendix B and C.1 inputs and decrypt the C.1 output. Each line, a key expansion and one block, takes about 770,000 of the one million PISA-T steps of `recant test`. `const assert` reference functions check the same vectors.

The [arena showcase](ed2027/arena_showcase.rc) fills and sums two blocks of `std/arena.rc` through run-time slices (Slices, below). `Arena<N>` holds `mem: [u32; N]` and `top`; the words from `top` to `N` are zero. `alloc(&n, &mut base)` requires a zero `base`, XORs `top` into it and adds `n` to `top`; a full arena stops with SAssert before any write. Use the block as `&mut arena.mem[base..base + n]`. `release` is `recant alloc`: it stops with SAssert before any write unless `base` is the newest block and its words are zero again, and then clears `base`. So blocks are released in reverse order, after the caller uncomputes them, and `recant cost` counts no erased bits for `alloc` and `release` (each has `erased_bits <= 0`). `free(&n, &mut base)` burns the block's words and `base`; `top` moves down only when the block is the newest one, and an older block stays used until a reset. `reset` burns every used word and `top`; the callers' base words are theirs to clear. A freed base word is 0, which is also the base of the first block: do not free a block twice or use it after `free`, because that reaches the block at 0. The invariant (the words from `top` to `N` are zero) is the caller's to keep: a write into `mem` above `top` makes the next `alloc` stop with SAssert after it has moved `top`. Each burn is 32 erased bits, so `free` and `reset` have a budget of `erased_bits <= N * 32 + 32` (288 for `Arena<8>`), and their inverses stop with SHorizon. Memory that grows past `N` at run time is not supported.

`std/poly1305.rc` computes the RFC 8439 Poly1305 tag of `len` bytes of a little-endian `[u32; N]` message under a `secret` one-time key, `r` then `s` in eight words; the message bytes at and past `len` are read as zero. Numbers modulo 2^130 - 5 are five 26-bit limbs in 32-bit words, as in `recant_workloads::poly1305`, and each limb product is four 13-bit products, so every sum stays within 32 bits. There is no table, branch or index on a secret word. An accumulator step is not a bijection (`r` can be zero), and a secret word cannot be burned (R-SEC-003). Thus `poly1305_absorb` writes each accumulator into its own zero row of a history of `poly1305_history(N)` words, five for each 16-byte block, and `poly1305_tag` gives the tag from the last row. Put both in the setup of the `with` that releases the tag with `declassify`: the setup is then uncomputed, so the history costs memory and a second pass, but no erasure. `poly1305_mac` is that `with` for a secret tag. `poly1305_absorb` requires `len <= 4 * N` and a zero history, and stops with SAssert otherwise. `std/aead.rc` is AEAD_CHACHA20_POLY1305 (RFC 8439 section 2.8), with the one-time key from ChaCha20 block 0 and the text from blocks 1, 2 and so on. Its ChaCha20 state is four `std/crypto.rc` `ChaChaQuad` records, one for each column, so a column round is four secret quarter rounds and a diagonal round follows a rotation of rows 1 to 3. `chacha20_block` leaves the key stream in the records, and the caller uncomputes it. `aead_seal::<A, N>` XORs the ciphertext of a secret plaintext and the tag into zero public outputs, through one `declassify` each. `aead_open::<A, N>` releases one bit into a zero `ok`, 1 when the received tag matches, and decrypts into a zero secret plaintext masked with `ok`: on a mismatch the plaintext stays zero, and the run has the same steps. Both require `aad_len <= 4 * A`, `len <= 4 * N` and zero outputs (`ct` and `tag` for `aead_seal`, `pt` and `ok` for `aead_open`); both directions stop with SAssert otherwise. Every procedure of the two modules has a zero-erasure budget. The run lines of `std/poly1305.rc` check the section 2.5.2 vector and the eleven Appendix A.3 vectors. Those of `std/aead.rc` seal and open the section 2.8.2 and Appendix A.5 vectors, and open the A.5 text with one tag bit changed, which gives `ok = 0` and a zero plaintext. `const assert` lines check the one-time keys of sections 2.6.2 and 2.8.2 and of Appendix A.5 with a reference ChaCha20 `const fn`. Each A.5 run line takes about 630,000 of the one million PISA-T steps of `recant test`.

`std/x25519.rc` computes X25519 (RFC 7748 section 5) of a `secret` scalar and a public u-coordinate, each 32 little-endian bytes in eight `u32` words, bit-exact with `recant_workloads::x25519`. Its field, `std/x25519_field.rc`, holds a number modulo 2^255 - 19 as 22 secret digits of 12 bits in 32-bit words: each digit product and each column sum of 22 products fits 32 bits, so PISA-T computes a product in one `MAC`. A product, a square or a product by `a24` leaves digits of at most 4160, and `x25519_encode` reduces fully. The ladder clamps the scalar and swaps by a mask of two scalar bits; the inverse is `z2^(p - 2)` by the 254 squares and 11 products of the ref10 addition chain. No table, branch, index or shift amount reads a secret word. A ladder step is not a bijection, and a secret word cannot be burned (R-SEC-003), so `x25519_work` writes each ladder state and each row of the inversion chain into its own zero row of `X25519_WORK` (28380) words. PISA-T takes at most 32767 words of memory and frame together, so a state keeps only its four coordinates and the products inside a step are the setup of a `with`. Put `x25519_work` and `x25519_finish` in the setup of the `with` that releases the result with `declassify`; `x25519` is that `with` for a secret result. `x25519_work` requires a zero work and stops with SAssert at a nonzero row. Every procedure of the two modules has a zero-erasure budget. One scalar multiplication takes about 12 million R-MIR steps and 130 million PISA-T steps, more than `recant test` gives PISA-T, so the modules have no run lines: `crates/recant-cli/tests/cli/stdlib_x25519.rs` checks the RFC 7748 section 5.2 and 6.1 vectors through `recant run --steps`. A program that imports both modules has two `Fe` types and cannot pass one to the other (R-WF-020).

The 44 modules above include [the sorting showcase](ed2027/sort_showcase.rc). `std/sort.rc` provides ten zero-erasure procedures. `NET4` and `NET8` are constant tuple arrays with 5 and 19 comparators. Start the selected trace bits clear to sort; upper bits are preserved. Keep the trace with the result: `recant` restores the exact input order and clears those bits. Key-value sorting preserves pairs but does not promise stable order for equal keys. The three `cswap` procedures require `bit < 32`; both directions stop with SAssert otherwise. `is_sorted_u32::<N>` XORs sortedness into its output. `count_inversions_u32::<N>` adds the pairwise inversion count modulo `2^32`. Arrays require `N >= 1`; a single element is sorted and has no inversions. `median3_acc_u32` XORs the median into its destination and preserves all three inputs through Bennett uncomputation. Tests execute all ten procedures on MIR, PISA-T, C99 with UBSan, safe Rust and Python, including all 24 four-word permutations and all 256 binary eight-word vectors.

The [Galois showcase](ed2027/galois_showcase.rc) runs FIPS-197 Appendix B round 1 (`SubBytes`, `ShiftRows`, `MixColumns`), IEEE CRC-32 on `123456789`, and a Reed-Solomon syndrome step; `recant test --engine both` checks both forward execution and full reversal. `std/galois.rc` uses the AES polynomial `0x11B`; inverse maps zero to zero. Accumulator procedures XOR into their destination. In-place multiplication and Reed-Solomon steps require a nonzero multiplier and stop with SAssert otherwise, in both directions. AES state arrays use column-major order. `recant` applies the inverse AES transform or restores the previous CRC and syndrome. Every procedure has a zero-erasure budget. Compile-time functions generate the S-boxes and 16-entry CRC tables. `SBOX_WORDS` and `INV_SBOX_WORDS` hold four S-box bytes per word. The table AES procedures read these 64-word tables, and the CRC step its 16-entry tables, with runtime table selection, so their bytes must be public. Use the `_ct` AES procedures (`aes_sbox_acc_ct`, `aes_inv_sbox_acc_ct`, `aes_sub_byte_ct`, `aes_sub_bytes_ct`, `aes_shift_rows_ct`, `aes_mix_column_ct`, `aes_mix_columns_ct` and `gf256_xtime_acc_ct`) for secret bytes: they take `secret` parameters, and the S-box inverse is computed in GF((2^4)^2) with no table and no branch. The other field operations use algebra. CRC callers supply the initial value and final XOR.

The [big-integer showcase](ed2027/bignum_showcase.rc) uses little-endian `[u32; N]` limbs, with `N >= 1`: four limbs hold a `u128` and eight hold a `u256`. Every procedure has a zero-erasure budget. `add_limbs` and `sub_limbs` wrap at `32*N` bits and XOR carry or borrow into the output flag. `add_limbs_wrap` needs no flag. Comparison, equality and zero predicates XOR 0 or 1 into their output. `rotl1_limbs` rotates the full integer left by one bit; `recant` rotates it right. `mul_acc_limbs::<N, M>` requires `M == N + N` and adds the widening product to the output modulo `2^(32*M)`; `recant` subtracts it. Read-only inputs are preserved.

`mod_add_limbs` requires both operands below a positive modulus and stops with SAssert otherwise. It replaces the destination with `(dst + src) mod modulus`; `recant` computes `(dst - src) mod modulus`. Local carry and reduction flags return to zero. The CLI tests cover the Curve25519 prime `2^255 - 19`, reduction and no-reduction cases, full-width carry, and inverse recovery on MIR, PISA-T, C99 with UBSan, and safe Rust. These procedures do not promise constant-time execution.

The [codec showcase](ed2027/codec_showcase.rc) runs a zero-erasure codec pipeline. ZigZag uses unsigned `u32` and `u64` containers for signed two's-complement bit patterns, including each signed minimum. Encoders and decoders XOR into outputs; start outputs at zero for the encoded or decoded value. `recant` restores the previous output. Morton encoding requires two 16-bit inputs; byte packing requires four values below 256. Invalid inputs stop with SAssert. Delta coding works in place with wrapping subtraction; `recant` restores the original series. Packet whitening uses four sweeps of adjacent Feistel pairs with addition, rotation and XOR. A one-word packet is unchanged. Whitening is reversible scrambling, not authenticated encryption.

`recant bindgen` supports file-relative imports, `std/` imports and named imports from `recant.toml`. It emits C99, C++20, Go, safe Rust, Python 3.10+, TypeScript or JavaScript bindings for the combined kernel. Recursion and I/O horizons are refused.

Add `--opt` to apply the verified R-MIR optimizer used by `recant run --opt` before host code is generated; the state layout and results are unchanged. Add `--consts` to also export evaluated top-level constants in source order: `bool`, 8- to 64-bit integer and `word` scalars, byte strings as `u8` arrays, unit-only enum values as their `u32` tag, and any nesting of multidimensional arrays, tuples and structs built from those. Payload enums, empty arrays and symbolic values are skipped. C uses `static const` with the `--name` prefix (`kernel_ROUNDS`), nested `[D0][D1]` arrays and anonymous structs (tuple fields `_0`, `_1`, ...); C++ uses `inline constexpr`, nested `std::array` and one generated struct per distinct struct or tuple shape in the namespace; Rust uses `pub const`, nested arrays, native tuples and one `Copy`/`Eq` struct per struct shape; Go uses exported `Kernel` + PascalCase names (`const KernelRounds uint32`, `var KernelSbox = [4]uint8{...}`) and inline struct types with exported fields (tuple fields `F0`, `F1`, ...); Python uses annotated `int`, `bool` and nested `tuple` values with one `NamedTuple` class per struct shape; TypeScript and JavaScript export numbers, `bigint` for 64-bit values, and arrays, tuples and objects frozen at every depth with exact `readonly` annotations in TypeScript. C and Rust bindgen still refuse kernels that declare an enum. A name that collides with a keyword or a generated symbol gains a `const_` prefix. Without `--consts` the output is unchanged.

Use `recant bindgen kernel.rc --lang ts --name kernel --out kernel.ts` or `--lang js --out kernel.mjs` for standalone ES modules with no imports or external dependencies. `typescript` and `javascript` are aliases. The module exports `createKernelState()`, `kernel_forward(state)`, `kernel_backward(state)`, `RecantStop` and `RecantError`. TypeScript also exports record interfaces, `KernelState` and `RecantStopCode`. It uses only erasable type syntax: run it directly with Node.js 23.6+/24+, or use `node --experimental-strip-types kernel.ts` with Node.js 22.6–23.5. Deno and Bun also support this syntax.

State factories return fresh zero values, including independent nested arrays and records. Fields use `number` for 8/16/32-bit integers, `bigint` for 64-bit integers, and `boolean` for `bool`. Tuples and tagged enums use record storage. Both entry points return `undefined` on success and throw `RecantError` on a stop, with the entire state unchanged. State and nested records must be plain objects. Scalar types and ranges are checked. Array shape errors raise `SMem`; invalid scalars or internal flags raise `SCheck`. `recant_flags` must have the declared length and integer values from 0 through 2. Reserved JavaScript/TypeScript names and binding API collisions are rejected before output is written. Source constants, constant functions and constant assertions do not become host declarations. Raw memory and 64-bit division and high products remain unsupported. Use distinct prefixes to import multiple kernels into one host module.

Use `recant bindgen kernel.rc --lang go --name kernel --out kernel.go` for a standalone Go file with no imports or external dependencies. The package contains `State`, exported record types, `Forward(*State) Stop` and `Backward(*State) Stop`. `Stop` implements `error`; use `status.Ok()` or compare with `StopOk` to check success. Stop codes are `StopSAssert`, `StopSMem`, `StopSHorizon`, `StopSParked`, `StopSNull` and `StopSCheck`. Any stop leaves the entire state unchanged. A nil state or invalid `RecantFlags` value returns `StopSCheck`. State also contains `RecantSlots`. Records and fixed arrays have valid zero values and support `==`. Scalar fields retain their width and signedness, including `bool`, `int64` and `uint64`. Tuples and tagged enums use record storage. Execution uses local word arrays without heap allocation. Constants and constant functions do not become public fields or functions.

Go record and field names capitalize the first letter. Invalid identifiers, Go keywords, predeclared identifiers, binding API names, names that start with `recant_`, and capitalization collisions are refused before output is written. Package names start with a lowercase ASCII letter and contain only lowercase ASCII letters, digits and underscores; `init` and `main` are refused. The default package is `recant`. Generate separate packages to use more than one kernel in a Go module. Go keeps the source language's arithmetic and memory rules: 64-bit division, remainder and high product are unsupported, declared-array bounds failures return `StopSAssert`, and raw memory kernels are refused.

Use `recant bindgen kernel.rc --lang cpp --name kernel --out kernel.hpp` (`--lang c++` is an alias) for a standalone C++20 header. It includes only `<array>`, `<cstddef>` and `<cstdint>` and needs no heap allocation, exceptions or RTTI. The `kernel` namespace contains value-initialized aggregate records, `State`, `Stop`, `ok`, `forward(State&)` and `backward(State&)`. Arrays use `std::array`; scalars retain their signedness and width, and `bool` fields use C++ `bool`. Tuples use distinct generated record types; tagged enums expose their tag and payload fields. All records support value equality. Both entry points are `noexcept` and return `Stop::Ok` on success. Any other stop leaves the entire state unchanged. Invalid internal flags return `Stop::SCheck`. C++ keywords, reserved identifiers, standard C macros and binding API names are rejected before output is written. Constants and constant functions do not become public state or functions. Headers with different namespace prefixes can be included together.

The C++ target keeps the source language's arithmetic and memory rules: 64-bit division, remainder and high product are unsupported, and declared-array bounds failures return `Stop::SAssert`. Raw memory kernels have no host layout and are refused.

Use `recant bindgen kernel.rc --lang python --name kernel --out kernel.py` (`--lang py` is an alias). Import `KernelState`, `kernel_forward`, `kernel_backward`, `RecantError` and `RecantStop` from the module. State records use dataclasses, arrays use independent lists, and scalar fields use Python `bool` or signed/unsigned `int` values of the source width. Python keywords in field names gain a `_recant_` prefix, for example `from` becomes `_recant_from`. Record names that conflict with the state or error types gain a `_recant_type_` prefix. Enum records expose their tag and payload fields. A stop raises `RecantError` with its `stop` code and leaves the entire state unchanged. Arrays must retain their declared lengths; a length mismatch raises `SMem`. Constants and constant functions are compiled into the kernel and do not become state fields or public functions.

[Wave 9 showcase](ed2027/stdlib_v2_showcase.rc) combines the three new modules. Each is an edition 2027 library without a main procedure. Every procedure has a zero-erasure budget. The CLI suite checks published hash vectors, numerical outputs and exact inverse recovery on R-MIR, PISA-T, generated C99 with UBSan and safe Rust bindings.

The [matrix showcase](ed2027/matrix_showcase.rc) accumulates a 2 by 3 times 3 by 2 product, applies a signed row shear and accumulates its trace. Matrix accumulators preserve their inputs and subtract on inverse execution. Row and column swaps accept equal indices as a no-op. A row shear requires distinct rows. Bounds fail with SAssert. Signed arithmetic wraps modulo 2^32 with exact inverse recovery.

The wavelets keep coefficients interleaved. Haar accepts even prefixes, including zero. CDF 5/3 requires at least four samples and uses whole-sample symmetric extension. Signed sums wrap at 32 bits. FIR preserves both input arrays. Rotation steps 0 through 7 select 0, 15, 30, 45, 60, 75, 90 and -45 degrees. Coordinates are integers; shear coefficients are Q16.16. Keep products within signed 32-bit range for geometric accuracy. Inverse recovery is exact even when values wrap.

ChaCha20 XORs sixteen little-endian block words into the output and clears local state. This API declares the key public. CRC uses reflected polynomial 0xEDB88320; start at 0xFFFFFFFF and apply a final XOR with 0xFFFFFFFF. Input words must be bytes. PRESENT accepts nibbles below 16 and clears saved input with its inverse table.

Binary search requires a sorted non-decreasing prefix of at most 1024 words. Ten binary-lifting decisions locate the first match; a miss leaves both outputs unchanged. Extrema require a nonempty prefix and retain first indices on ties. The pair comparator requires a false history flag. The four-word sort requires six clear low history bits and preserves upper bits. Keep its history for inverse recovery of the original order. Invalid bounds, bytes, nibbles, rotation steps or initial history stop with SAssert.

`slice` bounds are public `u32` references. Ranges are half-open. Empty and singleton ranges are valid; array lengths remain positive. `swap_ranges` checks bounds without overflow and requires disjoint ranges. `rotate_left` accepts zero and the full length; its inverse rotates right. `prefix_sum` uses wrapping addition and its inverse restores each original element. Invalid bounds or overlap stop with `SAssert`. These functions predate slice parameters (Slices, below) and keep their `lo`/`hi` interface, so the modules that import them do not change; a new function can take `a: &mut [u32]` and be called with `&mut a[lo..hi]`.

Core operations declare `#[budget(erased_bits <= 0)]`. Accumulators keep their source inputs. Addition wraps modulo 2^32; parity and checksum accumulation use XOR. `scale_acc<K>` adds a scaled vector to a disjoint vector. `Q16` stores raw signed Q16.16 bits; `half_acc` rounds toward negative infinity, and `abs_acc` preserves the modular `INT_MIN` bit pattern. Clamp bounds must be ordered signed values.

PID gains are shift counts: `step` adds the new error to the integral, adds `(err << KP) + (integ << KI) + ((err - prev_err) << KD)` to the output, then exchanges `prev_err` and mutable `err`. Thus `err` holds the displaced previous sample on exit. Keep it for `recant`; replacing it would lose the history required by the inverse. Secret crypto methods use public bounds and fixed rotations without secret-dependent branches or addresses. They are round primitives, not complete ciphers or MACs.

`Ring<N>` requires a positive length and `head < N`; advancing wraps modulo N. `peek_acc` XORs the selected slot into its output. `Adler32` requires residues below 65521 and input words below 256; initialize `a=1, b=0` for standard Adler-32 and read `(b << 16) | a` as the digest. Retain input blocks to reverse checksum updates.

### I/O horizons

`in_exch x` consumes a 32-bit input word into a zero, live target (`SNull` if nonzero, `SIn` if input is empty). `in_end x` sets `x ^= 1` when no input word is left and `x ^= 0` otherwise; it takes no word. `out_commit x` appends a public word to the output log and leaves `x` unchanged. All three stop with `SHorizon` in reverse; none belongs in a `with` setup. The PISA-T backend refuses `in_end` (it has no read of the input state); the R-MIR interpreter and the native C run it, so test, run and fuzz such a program with `--engine mir` or `--engine native`: the engines that include PISA-T (`emu`, and `both`, the default of `recant fuzz`) refuse it. Run lines can add `in [words]`, `out [words]` and `with horizon`; [ed2027/pipeline.rc](ed2027/pipeline.rc) is a complete example.

## Program structure (edition 2026)

```recant
x0 x1                  // the variables of the store, in order

procedure p            // a procedure: a name and a body
  x0 += x1;
  if x0 == 12 then x1 += 1 else x1 ^= 2 fi x0 == 12

procedure main         // the program
  call p;
  x0 <=> x1
```

A program starts with an optional edition declaration, then zero or more `import "path.rc"` directives, top-level declarations (`const` words, `struct` type definitions, `struct` variables, fixed-length `array`s, and scalar variables), and one or more procedures (`program` in the grammar).

- **Edition.** Write `edition "2026"` before all imports and declarations, or omit it to use `"2026"`. Each imported module selects its own edition. An unsupported edition gives `R-EDT-001` at its string literal. For imported files, the diagnostic gives the imported file and position at the root import. A repeated or misplaced edition declaration gives `R-SYN-001`. The front end erases the declaration before lowering. `recant editions [--json]` lists the editions and the default. Law L12 also keeps all diagnostic identifiers stable.

- **Imports.** `import "rel/path.rc"` loads a relative `.rc` file from the importing file's directory (transitively, with cycle detection and diamond deduplication by canonical path; `crates/recant-syntax/src/imports.rs`). An imported file exports its constants, struct/enum definitions, type aliases and non-`main` functions (along with budget and deny attributes on reachable procedures); its own `procedure main` and top-level store variables, struct variables, and arrays stay private so standalone stdlib files can be imported without altering the caller's store. Imported files may also be pure declaration libraries with no procedures. Reachable imported procedures are read in lexical isolation from the importer's store variables, and their contract clauses are checked (`R-WF-021`–`R-WF-024`); `recant check --prove` proves only the root file's contracts (executing called imported bodies directly without assuming their contracts; check a library file directly to prove its own contracts). Unreachable imported procedures are pruned before body reading so callers do not pay dead local slots, while duplicate flattened procedure names are still rejected (use qualified imports to separate module names) (`R-WF-001`). Front-end diagnostics (`R-LEX`, `R-SYN`, `R-WF`) inside imported files report the imported file path and `line:column` anchored to the root `import` directive; downstream R-MIR park-flag diagnostics (`R-CHG`) anchor to the root `import` directive. Parsing source containing `import` requires a file path (`recant_syntax::parse_file`); invalid, unreadable, unresolved, cyclic, or over-limit imports report `R-WF-025` (`import`).

- **Variables, structs, constants and arrays.** The bare names before the first `procedure` are the scalar variables of the store, in order; each `struct Type var` expands in place to its fields `var__f1`, `var__f2`, ... in field declaration order, so the i-th store word is core variable `i` (`EVar{i}`, and the `x` of `SUpd{op, x, e}`). Core store words are 32 bits. An `i64` or `u64` variable occupies two consecutive words. Compile-time word constants `const NAME = VALUE` and `struct Type { f1, f2, ... }` type definitions take no store words. Fixed-length word arrays `array name[N]` (`N >= 1`) may appear alongside scalar and struct declarations; they are a [derived form](#derived-forms) laid out contiguously in core data memory `m[base .. base + N]` in declaration order. A declaration has no initial value: the start store is the input of the run, as in core.bend, where `exec` takes the state.
- **Procedures.** `procedure name body`, or with scalar, struct, and array parameters `procedure name(p1, struct Type s, array a[N], ...)` (a [derived form](#derived-forms)). Between the header and the body come the procedure's [contract](#contracts) clauses, `requires e` and `ensures e`, if any. Before `procedure` may come its [attributes](#attributes). The body is one or more statements separated by `;`. It ends where the next `procedure` starts, or at the end of the file.
- **`main`.** The procedure named `main` is the program: its body is the `Stmt` that runs. Every other procedure is an entry of the core procedure table `Procs`, in declaration order: the i-th procedure that is not `main` is core procedure `i` (`SCall{i}`). `main` is not in the table, so `call main` is an error.
- **Sequences.** A body `s1; s2; ...; sn` is the core term `SSeq{s1, SSeq{s2, ... sn}}` (nested to the right; one statement is the statement itself). Law L1 does not depend on how a sequence is grouped.

## Lexical rules

The lexical productions of `grammar.ebnf` read characters; the syntactic productions read tokens.

- **Layout.** Spaces, tabs, line feeds and carriage returns separate tokens. A comment starts with `//` and runs to the end of the line. There are no block comments.
- **Longest token.** At each point the lexer takes the longest token that matches: a terminal of the grammar, an identifier, a number or a string literal. So `rotl=` is one token, `x0<=>x1` is `x0`, `<=>`, `x1`, and `iffy` is an identifier.
- **Identifiers.** A letter or `_`, then letters, digits and `_` (ASCII only; case matters). A keyword is not an identifier. The contextual keyword `edition` is also valid as an identifier.
- **Keywords.** `import`, `const`, `struct`, `enum`, `array`, `bool`, `i8`, `u8`, `i16`, `u16`, `i32`, `u32`, `i64`, `u64`, `procedure`, `skip`, `assert`, `if`, `then`, `else`, `fi`, `match`, `len`, `call`, `uncall`, `from`, `do`, `loop`, `until`, `m`, `park`, `parkz`, `wake`, `wakez`, `burn`, `in_exch`, `in_end`, `out_commit`, `local`, `delocal`, `for`, `to`, `rof`, `with`, `let`, `end`, `secret`, `declassify`, `requires`, `ensures`, `old`, `invariant`, `decreases`, `udiv64`, `urem64`, `sdiv64`, `srem64`, `umulhi64`, `smulhi64`. The name `len` is reserved only when used as the byte-string length operator. The word parts of `rotl=` and `rotr=` are not keywords: `rotl` alone is an identifier. But by the longest-token rule `rotl==` is `rotl=` then `=`, so `x ^= rotl==1` (with a variable `rotl`) is an error at `rotl=`; write `rotl == 1`. For the same reason `local rotl= 1` is an error at `rotl=`; write `local rotl = 1`, with the space.
- **Symbols.** `+=`, `-=`, `^=`, `rotl=`, `rotr=`, `<=>`, `==`, `!=`, `=`, `<`, `<=`, `>`, `>=`, `<$`, `<=$`, `>$`, `>=$`, `<<`, `>>`, `>>$`, `+`, `-`, `*`, `*^`, `*^$`, `/`, `%`, `/$`, `%$`, `&`, `&&`, `|`, `||`, `^`, `!`, `~`, `(`, `)`, `[`, `]`, `{`, `}`, `.`, `..`, `,`, `;`, `:`, `::`, `=>`, `#`.
- **Comparison and logic symbols.** The `$` of a signed operator is part of its token, and no symbol ends in a letter: `a<s` is `a < s` (with a variable `s`), never a signed `<`; `a>=$b` is the signed `>=$` and `a >= $b` an error at `$`. The longest token wins whatever order the grammar lists the alternatives in: `<=>` before `<=$` before `<=` before `<`, `>=$` before `>=` before `>`, `>>$` before `>>` before `>$` before `>`, `!=` before `!`, `&&` before `&`, `||` before `|`, and `-=` before `-` (so `x -= 1` is an update and `x += -1` the update by the negation).
- (The keyword and symbol lists are checked against the terminals of `grammar.ebnf` by `tests/readme.rs`.)
- **Lines.** A line ends at a line feed, a carriage return and line feed, or a lone carriage return (for the positions in diagnostics).
- **Numbers.** Decimal (`12`), hexadecimal (`0xff`, `0XFF`; digits in either case) or binary (`0b1010`, `0B1010`). A number has an unsigned magnitude below 2^64 (`R-LEX-002`, `bad-literal`). Values above 2^32 − 1 require a 64-bit expression. A `_` is a digit separator with no value (`1_000_000`, `0xDEAD_BEEF`, `0b1010_0101`): it stands only between two digits of the literal, one at a time, so `1__0` (two in a row), `12_`, `0xff_`, `0b10_` (trailing), `0x_1` and `0b_1` (before the first digit) are bad literals. A number that runs into a letter, a digit or `_` (`12ab`, `0x`, `0b`, `0xfg`, `0b102`) is a bad literal. There are no negative literals: `-1` is the negation `-` of `1`, a derived form folded to the literal `0xFFFFFFFF` ([Expressions](#expressions)).
- **String literals.** Double-quoted single-line text `"..."` (no line feed, carriage return, or embedded `"`), used for `import "path.rc"`. An unclosed `"` starts no token (`R-LEX-001`).

- **Character and byte-string literals.** `'A'` is the word 65. `b"A0"` is a constant byte sequence. Use `len(b"A0")` for its length, `b"A0"[0]` for its first byte, or bind it with `const MSG = b"A0"`. Index expressions must be constant and in bounds. Use `a ^= MSG`, `a += MSG` or `a -= MSG` for element-wise updates of equal-length `u8` or untyped arrays. The quoted forms accept ASCII and the escapes `\n`, `\r`, `\t`, `\0`, `\\` and `\xHH`, plus an escaped closing quote.
- **64-bit integers.** A scalar `v` has core words `v__lo` and `v__hi`. A wide array element `i` has its low word at `base + 2*i` and its high word at the next address. Arithmetic wraps modulo 2^64. Use unsigned shift counts and comparison and right-shift operators that match the operand's signedness. A shift count of 64 or more gives zero or sign fill. Rotations use the count modulo 64.
- **Tagged enums.** `enum State { Idle, Value(u32), Pair { u32 a, u32 b } }` assigns tags in declaration order starting at zero. An `enum State s` has `s__tag` and enough shared `s__p0`, `s__p1`, … words for its largest variant. Use `s.tag` for the discriminant and `State::Value` for a tag constant. In `match s { State::Idle => { skip }, State::Value(v) => { v += 1 }, State::Pair { a, b } => { a <=> b } }` the bindings refer directly to the active payload. Cover every variant exactly once or finish with `_`. A match without a wildcard stops if the tag is outside its range.

## Statements

`x`, `y` are variables, `e`, `c`, `d`, `a` expressions, `t`, `f`, `b`, `r` bodies (one or more statements), `p` a procedure name. "Index" is the position of a name as above. The well-formedness rules are core.bend's `wf(n, np, c)` (rule R-WF), with `n` the number of variables and `np` the number of procedures in the table. A program that passes them never stops with `SCheck` (law L3, `no_check_stop`).

| Syntax | Meaning | Core form | Well-formed when | PISA-T v0.1 |
|---|---|---|---|---|
| `skip` | No change. | `SSkip{}` | always | no instruction |
| `x += e` | Add the value of `e` to `x` (mod 2^32). `e` is read before the update. | `SUpd{OAdd{}, x, e}` | `x` declared (`lt(x, n)`); every variable of `e` declared (`vars_in(n, e)`); `x` not in `e` (`occurs(x, e)` false, R-CHK) | `ADD x, y` (`e` = `y`); `ADDI x, k` (`e` a literal that fits a sign-extended imm16); `MAC x, y, z` (`e` = `y * z`). Other `e`: computed into a zero temporary, applied, uncomputed |
| `x -= e` | Subtract the value of `e` from `x`. | `SUpd{OSub{}, x, e}` | as `+=` | `SUB x, y`; `ADDI x, -k`; `x -= y * z` is `NEG x; MAC x, y, z; NEG x` |
| `x ^= e` | Exclusive-or the value of `e` into `x`. | `SUpd{OXor{}, x, e}` | as `+=` | `XOR x, y`; `XORI x, k` (`k` < 2^16); `ANDX x, y, z` (`y & z`); `ORX x, y, z` (`y \| z`); `SLLX x, y, k`, `SRLX x, y, k` (`y << k`, `y >> k`, `k` < 32; nothing for `k` ≥ 32); `SLTUX x, y, z` (`y < z`) |
| `x rotl= e` | Rotate `x` left by the low 5 bits of `e` (R-ROT). | `SUpd{ORotl{}, x, e}` | as `+=` | `ROTL x, k mod 32` (`e` a literal `k`); an amount from a variable is about 35 instructions (core README) |
| `x rotr= e` | Rotate `x` right by the low 5 bits of `e`. | `SUpd{ORotr{}, x, e}` | as `+=` | `ROTR x, k mod 32` |
| `x <=> y` | Exchange `x` and `y` (R-SWAP). | `swap(x, y)`, the derived form `SSeq{SUpd{OXor{}, x, EVar{y}}, SSeq{SUpd{OXor{}, y, EVar{x}}, SUpd{OXor{}, x, EVar{y}}}}` | `x`, `y` declared; `x` ≠ `y` (else `x ^= x` fails R-CHK) | `SWAP x, y` |
| `x <=> m[e]` | Exchange `x` and data-memory word `e` (R-EXCH, R-MEM). `x` and the variables of `e` must be unparked (else `SParked`), and the address below the memory's size `msize` (else `SMem`). | `SExch{x, e}` | as `+=` | `EXCH x, [ra]`, with the bounds guard when `e` is not proven below `msize` (core README) |
| `x ^= m[e]` | Exclusive-or data-memory word `e` into `x` (R-MXOR). The same stops. | `SMxor{x, e}` | as `+=` | `MXOR x, [ra]`, as `EXCH` |
| `park x`, `parkz x` | Park `x` at the peak, or NullZero (R-PARK): a parked `x` keeps its word, and a statement that reads or writes it stops with `SParked`; `parkz` of a nonzero word stops with `SNull`. A program that could stop with `SParked` is refused before it runs (Diagnostics, the park flags). | `SPark{False{}, x}`, `SPark{True{}, x}` | `x` declared | `PARK x`, `PARKZ x` |
| `wake x`, `wakez x` | Make a parked `x` live again; the mode must be the one it was parked with (else `SParked`, which the park-flag check rules out before a run: Diagnostics); `wakez` needs the word 0 (else `SNull`). | `SWake{False{}, x}`, `SWake{True{}, x}` | `x` declared | `WAKE x`, `WAKEZ x` |
| `burn x` | The priced erasure `x := 0`, a horizon (R-BURN): its inverse stops with `SHorizon` (R-HORIZON), so a program reverses up to its last burn. In edition 2027, when `x` is a global or parameter record, record array or array place (#2192), `burn x` burns each leaf word in declaration order: a scalar leaf word directly, and each array element after one exchange into a zero scratch word. The static erased bits are the leaf words times 32, so `#[budget(erased_bits <= N)]` stays exact. | `SBurn{x}` for each leaf word; an array element is `x <=> a[k]` into a zero scratch word, then `SBurn` of it | `x` declared and written; a record that holds an enum is refused (`R-WF-020`), a local record or local array is refused as before, a `&` place is refused (`R-CHG-009`), a secret leaf gives one `R-SEC-003` for each leaf, and more than 4096 leaf words is `R-SYN-002` | `BURN` for each leaf word |
| `in_exch x` | Take the next 32-bit input word into `x`. A nonzero target gives `SNull`. Empty input gives `SIn`. Reversing stops with `SHorizon`. | R-MIR I/O horizon | `x` is a declared, live 32-bit scalar | `IN_EXCH rd` |
| `in_end x` | `x ^= 1` when no input word is left, else `x ^= 0`. No input word is taken. Reversing stops with `SHorizon`. | R-MIR I/O horizon | `x` is a declared, live scalar of at most 32 bits | none: the backend refuses it |
| `out_commit x` | Append `x`'s word to the output log and leave `x` unchanged. Reversing stops with `SHorizon`. | R-MIR I/O horizon | `x` is a declared, live public scalar | `OUT_COMMIT rs` |
| `if c then t else f fi d` | The entry condition `c` picks a branch; after it the exit assertion `d` must be true after `t` and false after `f`, else the run stops with `SAssert` (R-IF, R-IF-EXIT). | `SIf{c, t, f, d}` | every variable of `c` and `d` declared; `t`, `f` well-formed | paired branches: a `BNZ` on `c` (computed into a zero temporary) and, at the join, a `CBNZ` come-from on `d`, so the backward run takes the same branch. The exact sequence belongs to the backend (#30) |
| `call p` | Run procedure `p` (R-CALL). | `SCall{i}`, `i` the index of `p` | `p` is a procedure other than `main` (`lt(i, np)`) | the `SWAPBR r31` calling convention (ISA README, R-CALL) |
| `uncall p` | Run the inverse of `p` (R-UNCALL): `inv` of its body. | `SUncall{i}` | as `call` | statically inverted code of `p` (ISA README: uncall in v0) |
| `from a do b loop r until c` | The entry assertion `a` must be true on entry and false on each return to the top, else `SAssert`; `b` runs; if `c` is then true the loop ends, else `r` runs and the loop returns to the top (R-LOOP, R-LOOP-ENTRY). | `SLoop{a, b, r, c}` | every variable of `a` and `c` declared; `b`, `r` well-formed | one layout: the top is a come-from `CBNZ` on `!a` (computed into a zero temporary): control falls through on entry, when `a` is true, and arrives by a jump on a return, when `a` is false; after `b`, a `BNZ` on `!c` jumps to `r`, which ends with the jump back to the top. The backward run enters at `c` and leaves at `a`. The exact sequence belongs to the backend (#30) |

Field correspondence: in `if c then t else f fi d` and `from a do b loop r until c` the letters are the field names of `SIf{c, t, f, d}` and `SLoop{a, b, r, c}` in core.bend, in the same order.

**Inverses.** The inverse of a program is core.bend's `inv` of its term (R-INV): `+=` and `-=` swap, `rotl=` and `rotr=` swap, `^=` is its own inverse, `<=>` undoes itself (`inv(swap(x, y))` is the same three exclusive-ors grouped the other way), a body runs in reverse order, `if c then t else f fi d` becomes `if d then inv(t) else inv(f) fi c`, `call` and `uncall` swap, and `from a do b loop r until c` becomes `from c do inv(b) loop inv(r) until a`. Slice 1 has no syntax that writes an inverse; `uncall` runs one. `examples/chacha_quarter_round_inverse.rc` is the inverse of the quarter round written out by hand.

**Fuel.** Fuel and the iteration budget are parameters of core.bend's `exec`, not of the language. Hardware has no fuel. Recursion is allowed (`examples/fibonacci.rc`).

The R-MIR and PISA-T engines execute I/O horizons; PISA-T refuses `in_end`. See [the stream example](io/stream.rc) and [the end-of-input example](io/until_end.rc). `recant run --input W,W,...` supplies input words in order and prints emitted words as `out [W, ...]` after the store or stop. `recant test` accepts `// run: [0] in [7] -> [7] out [7] with horizon`. The optional `in` and `out` lists default to empty.

## Derived forms

This table uses legacy spelling. The [edition 2027 section](#edition-2027) gives modern syntax and the shared-borrow exception to exclusive argument disjointness.

A derived form has no core form of its own: the reader writes it as core statements, so the tree holds core forms only, and the check, the printer (which prints the core statements), the lowerings to core.bend and R-MIR, and the inverse see nothing new (`crates/recant-syntax/src/scoped.rs`). `~e`, `-e`, the unsigned and signed comparisons beyond `==` and `<`, and `&&` and `||` are in [Expressions](#expressions).

**Slots.** A local has scratch store words of its own: one for a narrow/32-bit value, two for a wide value. The slots come after the declared variables, one for each `local`, each `for`, and each indexed array update `a[e] op= rhs` (named `_arr`, `_arr_1`, ...) of the program, in source order. Record-array operations and automatic branch tokens can add slots too; a run line's store has them too, and they are zero at the start and the end of a run. A slot is named by its local's name, or, when a declared variable, declared array, parameter, or an earlier slot has that name, by the name with the first free suffix `_1`, `_2`, ... Inside its scope a local's name means its slot; outside its scope the name is not declared (`R-WF-003`), even where a slot has it. Other procedures cannot name a slot, so a call in the scope does not change it.

**Zero checks and bounds checks.** `zero(x)` is `if 1 then skip else skip fi x == 0` (`assert x == 0`), and `bounds(e, N)` is `if 1 then skip else skip fi e < N` (`assert e < N`). Each stops with `SAssert` when its predicate is false (R-IF-EXIT), and so does its inverse, `if cond then skip else skip fi 1` (R-IF: the else arm must make `1` false). Wrapping an operation in `bounds(e, N); ...; bounds(e, N)` ensures an out-of-bounds index stops with `SAssert` before touching data memory in both directions.

| Syntax | Meaning | Core statements | Well-formed when |
|---|---|---|---|
| `T x`, `array T a[N]`, `local T x = e`, `procedure p(T x, ...)` | Explicit scalar types: `bool`, `i8`, `u8`, `i16`, `u16`, `i32`, `u32`, `i64`, `u64` (`crates/recant-syntax/src/types.rs`, `typecheck.rs`). Checked statically at read time and erased with zero hidden conversions; the only masks or sign-extensions are those before an operation reads the high bits of a narrow arithmetic result (expression operations with no erasure, preserving Law L4 and strict reversibility); untyped declarations, `for` indices, and untyped `local x = <lit>` bindings default to 32-bit `word` (write `local T x = <lit>` for a typed literal local). | Wide types use two core words and modulo 2^64 arithmetic; other types use 32-bit core words and arrays. For those types, run-time arithmetic (`+`, `-`, `*`, `+=`, `-=`, `<<`, unary `-`) is 32-bit modular, and a narrow result is masked or sign-extended to its width before `/`, `%`, `>>`, `>>$`, a comparison, a cast, an index or a rotation count reads it; stored narrow-type and `bool` values are **not** wrapped or enforced at run time unless constrained by contracts (`requires`/`ensures`) or explicit `assert`s. | Exact type match across binary operators, updates, swaps, array element accesses, `delocal`, and call arguments (`R-WF-027`); signed types (`i8`/`i16`/`i32`) require `<$`/`<=$`/`>$`/`>=$`/`>>$` and accept unary `-`, while unsigned types (`u8`/`u16`/`u32`) require `<`/`<=`/`>`/`>=`/`>>` and refuse unary `-`; literals and folded `const`s must fit the target range (`bool`: `0..=1`, `u8`: `0..=255`, `i8`: `-128..=127`, `u16`: `0..=65535`, `i16`: `-32768..=32767`); constant shift counts on narrow types must be below their bit width; `bool` rejects arithmetic, ordering, shifts, and `~`; `~` is refused on `u8`/`u16` (use `^ 0xFF`/`^ 0xFFFF`); 32-bit `rotl=`/`rotr=` requires 32-bit targets and unsigned amounts; array indices must be unsigned; conditions (`if`/`fi`/`from`/`until`/`assert`/`&&`/`||`/contracts) require `bool`, predicate, or untyped `word` |
| `if c then t [else f] fi [d]` | Ergonomic conditional (#1053): omitting `else f` defaults to `else skip`; omitting the exit assertion `d` reuses `c` (`fi c`) with zero extra ancillae when neither branch modifies any variable read by `c` (`crates/recant-syntax/src/if_exit.rs`). | `SIf{c, t, f_or_skip, d_or_c}` | Same as `if c then t else f fi d`; when a branch writes an operand of `c`, use an explicit `fi d` or a `with` setup that records the decision in a branch token and clears it during uncomputation (`R-WF-026`) |
| `from a do b [loop r] until c` | Optional `loop` part (#1054): omitting `loop r` is `loop skip`, so the loop returns to its top straight after `c` is false. | `SLoop{a, b, r_or_skip, c}` | Same as `from a do b loop r until c` |
| `assert e` | A symmetric assertion (#1054): forward and backward, the run stops with `SAssert` when `e` is 0 and goes on unchanged otherwise; it writes no word, so it never makes an omitted `fi` assertion invalid (`R-WF-026`). | `if 1 then skip else skip fi e`, as `zero(x)` is `assert x == 0` | every variable of `e` declared; `e` an expression of statements (no `old`, `m[e]` or `a[e]`: `R-WF-023`, `R-WF-024`) |
| `local x = e do b delocal x = d` | A scoped ancilla: `x` starts at `e`, `b` runs, and `x` must end at `d`, then is zero again (Janus `local` / `delocal`). | `zero(x); x ^= e; b; x ^= d; zero(x)` | `x` new in its scope: no declared variable, declared array, procedure parameter, or enclosing local has its name (`R-WF-007`); the `delocal` names `x` (`R-WF-008`); `e` cannot read `x` (`R-WF-003`) and `d` cannot either (`R-WF-004`) |
| `for i = lo to hi do b rof` | A counted loop: `b` runs for `i = lo, lo + 1, ..., hi`, `hi - lo + 1` times. `lo` and `hi` are numbers or `const` words. | `local i = lo do from i == lo do b loop i += 1 until i == hi delocal i = hi` | `lo <= hi` (`R-WF-010`); `lo` and `hi` valid constants (`R-WF-017`); `i` new in its scope (`R-WF-007`); no statement of `b` writes `i`: no update, swap, memory/array target access, park, wake, burn, or call passing `i` to a written parameter (`R-WF-009`) |
| `with s1; ...; sn do b end` with `let x [: T] = e` among the `si` | Safe automatic uncomputation (Law L6, #1067): the setup `s1; ...; sn` runs, then the body `b`, then the setup's exact structural inverse, which the reader synthesizes (`crates/recant-syntax/src/with_invert.rs`), so the setup's work is undone with no hand-written uncomputation. A setup item is any statement (an update, swap, array or memory statement, `if`, `from`, `for`, `call`/`uncall`, `assert`, `local`, `skip`, a nested `with`) or `let x [: T] = e`, a scoped temporary: a fresh zero word that the setup's `x ^= e` sets, in scope for the rest of the setup and the body, and zero again after `end`. A `let` stands only at the top level of a `with` setup. | `local x1 = 0 do ... local xk = 0 do s; b; inv(s) delocal xk = 0 ... delocal x1 = 0` for the `let`s `x1 .. xk` in order, each `let xi = e` written `xi ^= e` in `s`; `inv` is core.bend's `inv` (R-INV): the sequence reversed, `+=`/`-=` and `rotl=`/`rotr=` swapped, `^=`, `<=>` and memory statements kept, `if c then t else f fi d` to `if d then inv(t) else inv(f) fi c`, `from a do b loop r until c` to `from c do inv(b) loop inv(r) until a`, `call`/`uncall` swapped | Each `let` as a `local`: `x` new in its scope (`R-WF-007`), `e` reads neither `x` nor a later `let` (`R-WF-003`), and an explicit or inferred type checked (`R-WF-027`); a `let` anywhere else is `R-SYN-001`; the setup holds no `burn`, `park`, `parkz`, `wake` or `wakez` and no I/O horizon, directly or in a procedure it calls or uncalls (`R-WF-028`); the body writes no variable, `let` temporary, enclosing local, struct field, array or data memory `m` that the setup reads or writes, directly or through a `call`/`uncall` (Bennett disjointness, `R-WF-028`; `crates/recant-syntax/src/with_uncompute.rs`). The body may read the setup's words and write any others; locals scoped strictly inside the setup or the body do not count |
| `const NAME = e` | A compile-time 32-bit word constant usable in expressions, `for` bounds, `array` sizes, shift amounts, later `const` definitions, contracts, and importing files (`crates/recant-syntax/src/structs.rs`). `e` is a constant expression (#1054): numbers, earlier `const` words, parentheses and every expression operator, folded when the program is read with core.bend's word semantics (modulo 2^32; `!`, comparisons, `&&`, `||` give 0 or 1; a shift by 32 or more gives 0; `>>$` by 31 or more the sign fill), so `const MASK = (1 << 8) - 1` is `255` and `const NEG = -1` is `0xFFFFFFFF` (`crates/recant-syntax/src/const_expr.rs`). Takes no store word. | Inlined directly as its core `ELit{lit(v)}` literal or constant bound/length | `NAME` unique and distinct from variables, arrays, structs, and procedures (`R-WF-001`); every name in `e` an earlier `const`, and no struct field `s.f`, `old`, `m[e]` or `a[e]` in it (`R-WF-017`); never written, indexed, field-accessed, or passed as a procedure argument (`R-WF-017`, `R-WF-016`, `R-WF-020`); not shadowed by parameters or locals (`R-WF-007`) |
| `struct Type { f1, struct Sub s, array a[N], ... }` with `struct Type v`, `v.s.f`, and `v.a[e]` | A named record whose fields may be 32-bit scalar words, nested `struct` records, or fixed-length 32-bit word `array`s (`crates/recant-syntax/src/structs.rs`, #1058). Top-level `struct Type v` recursively expands in declaration order to core scalar store words (`v__f`, `v__s__f`, ...) and contiguous core data-memory slices (`v__a`, `v__s__a`, ...); dotted field paths work in updates, swaps, array statements, `park`/`wake`/`burn`/`in_exch`/`in_end`/`out_commit`, expressions, contracts (`v.a[e]`, `old(v.a[e])`), and `call`/`uncall` arguments (passing whole structs, nested sub-structs, array fields, or scalar fields). | Leaf scalar fields lower to core store variables (`v__f`, `v__s__f`, ...); leaf array fields lower to contiguous bounds-checked core data-memory slices (`m[base .. base + N]`, suffixed on collision); `struct Type p` parameters specialize per call site by substituting all leaf scalar words, leaf array slices, and nested sub-structs | Non-empty unique field names (`R-WF-001`); `Type` and nested field struct types defined prior to use (no recursive struct types, `R-WF-018`) and distinct from consts, variables, arrays, structs, and procedures (`R-WF-001`); array field lengths `>= 1` with combined array memory `< 2^32` (`R-WF-014`) and no raw `m[e]` (`R-WF-015`); every path segment names a field of its struct (`R-WF-019`); structs and arrays cannot be used where scalars are expected, and non-structs cannot use `.f` (`R-WF-020`, `R-WF-016`); L2 strict disjoint aliasing expands every struct/sub-struct to its leaf scalar and array footprint, rejecting overlapping arguments or aliasing with callee-referenced globals (`R-WF-012`) |
| `array a[N]` with `x <=> a[e]`, `x ^= a[e]`, `a[e] op= rhs` | Fixed-length 32-bit word array (`N` a number or `const` word) laid out contiguously at `m[base .. base + N]` in declaration order (`crates/recant-syntax/src/arrays.rs`), with reversible bounds assertions. | `x <=> a[e]`: `bounds(e, N); x <=> m[base + e]; bounds(e, N)`; `x ^= a[e]`: `bounds(e, N); x ^= m[base + e]; bounds(e, N)`; `a[e] op= rhs`: `bounds(e, N); zero(t); t <=> m[base + e]; t op= rhs; t <=> m[base + e]; zero(t); bounds(e, N)` on a fresh temp slot `t` (for `base = 0`, `m[base + e]` is `m[e]`; for a constant index literal `k < N`, the tautological `bounds(k, N)` pair is omitted and `base + k` folds to one literal) | `N >= 1` and combined declared array lengths fit in `2^32 - 1` (`R-WF-014`); array names distinct from declared variables, consts, structs, and other arrays (`R-WF-001`); no raw `m[e]` in a program declaring any `array` (`R-WF-015`); `a` is an in-scope array and `x`, `e`, `rhs` are scalars (`R-WF-016`, `R-WF-003`); `x` does not occur in `e` (`R-WF-004`) |
| `procedure p(p1, struct T s, array a[N], array b[], ...) b` with `call p(a1, ...)` / `uncall p(a1, ...)` | A parameterized reversible procedure over scalar, struct, fixed-length array and/or slice parameters, specialized per unique `(p, a1..ak)` tuple into a core 0-arg procedure (`crates/recant-syntax/src/params.rs`). A slice argument is a whole array or slice, or `a[lo..hi]` (Slices, below). | Specialized 0-arg `procedure p__a1_..._ak` with scalar parameters renamed to their argument slots/variables/fields, struct parameters expanded field-wise to the argument struct's concrete words, fixed-length array parameters lowered to their concrete `(base, N)` slices, and slice parameters to their home words; `call` / `uncall` lowers to `SCall` / `SUncall` of that specialization. A procedure on a call-graph cycle has one specialization over its home words instead (Frames, below) | Parameters distinct (`R-WF-001`), array parameter lengths `>= 1` (`R-WF-014`), struct parameter types defined (`R-WF-018`), and not shadowing declared globals, arrays, consts, or structs (`R-WF-007`); `main` takes no parameters and calls match parameter arity (`R-WF-011`), scalar/struct/array kind (`R-WF-016`, `R-WF-020`), and array length (`R-WF-014`); arguments are in-scope mutable locations (`R-WF-003`, `R-WF-017`) with pairwise disjoint footprints and disjoint from declared variables, arrays, and struct fields referenced directly or transitively by the callee (L2 strict disjoint aliasing, `R-WF-012`); a parameterized procedure on a call-graph cycle has no fixed-length array parameter and no record parameter with an array field (`R-WF-013`); its shared arguments do not overlap each other or a word it reads (`R-CHG-010`); slice arguments follow the rules of Slices, below |

In edition 2026, there is no `;` before `delocal`, `rof` or `end`, as there is none before `fi` or `until`, and none before the `do` that ends a `with` setup: a body ends at its closing keyword (Diagnostics, Recovery).

**Inverses.** The inverse is core.bend's `inv` of the core statements. `inv(local x = e do b delocal x = d)` is `local x = d do inv(b) delocal x = e`, and the inverse of `for i = lo to hi do b rof` runs `inv(b)` for `i = hi, hi - 1, ..., lo` (`from i == hi do inv(b) loop i -= 1 until i == lo`). `uncall` of a procedure with locals runs them so (`examples/scoped/arx_hash.rc`, `examples/scoped/nested_locals.rc`). `inv(with s do b end)` is `s; inv(b); inv(s)` inside the same `let` scopes: run backward, a `with` computes its setup again, undoes its body and uncomputes its setup (`examples/scoped/with_feistel.rc` decrypts so).

**Loops and fuel.** A `for` is a core loop: it returns to its top `hi - lo` times, so a run needs that iteration budget in `main` and that fuel in a called procedure (Fuel).

**Frames.** A slot belongs to its site, not to a call. A `call` or `uncall` of a procedure that can call the caller again (a call-graph cycle), made inside open scopes of the caller, keeps those slots in a frame of their own (#2002, `crates/recant-syntax/src/frames.rs`). Before the call, each open word (a `local`, a `for` index, a `let` temporary, both words of a wide local, the scalar fields of a local record) moves to the hidden frame stack, outermost first: `w <=> _frames[_frame_sp]; _frame_sp += 1`. After the call, `_frame_sp -= 1; w <=> _frames[_frame_sp]` moves them back in reverse order. The sequence is its own mirror, so `uncall` and backward runs need no new rule. `_frames` is a hidden array of 64 words after the other arrays in the data memory. Before a frame moves, `assert _frame_sp < 65 - w` checks that all `w` of its words fit, and the same check follows the move back: a recursion that needs more than 64 frame words stops with `SAssert` before it writes any of them. `_frame_sp` is a slot after all other slots. When a name is taken, each of the two gets the first free suffix `_1`, `_2`, ..., as a slot does. A program gets the two only when a call needs a frame; other programs do not change. A program that gets them has a different store: `_frame_sp` is one more variable, and the 64 words of `_frames` are part of its data memory, so a full store gives them; the run lines of `examples/scoped/recursive_frames.rc` leave them out, as the rule for declared memory below lets them. A program with raw `m[e]`, in a statement or in a contract, cannot have the array, so such a call is refused (`R-WF-015`).

**Parameters on a cycle.** A procedure with parameters that is on a call-graph cycle (#2020, `crates/recant-syntax/src/param_homes.rs`) is specialized once, over hidden home words: one slot for each scalar parameter word (`_p_x`, both words `_p_x__lo` and `_p_x__hi` of a wide one) and, for a record parameter, a record of the same type (`_p_s__f`, as a declared record), after the other slots and before `_frame_sp`. Each `call` or `uncall` of it, in any procedure, swaps each argument word into its home before the call and back after it (`a <=> _p_x`, the same swaps in reverse order after), so the callee changes the caller's argument, as by-reference passing does, and the sequence is its own mirror. While the call runs, the home's old value waits in the argument word: a declared word that the callee does not reach (L2), the home of another procedure (each call gives a home back), or an open word of the caller, which moves to the frame stack after the swaps when the call can call the caller again (an array element argument's hidden word moves too). An argument that is already in the home it goes to (the procedure's own parameter, passed at the same place) stays where it is; the procedure's own parameters at other places are swapped in order, each from where an earlier swap took it. Because each argument moves, a shared (`&`) argument of such a call cannot overlap another shared argument or a word the callee reads (`R-CHG-010`), and the R-MIR of a procedure that reaches such a call lists no read-only borrows. A contract on such a procedure has no template, so `--prove` does not prove it. A slice parameter has its two home words on every procedure (Slices, below), so it can be on a cycle; a fixed-length array parameter, or a record parameter with an array field, stays refused on a cycle (`R-WF-013`): declare the array a slice, or pass the field as one. Programs with no such procedure do not change. `examples/scoped/recursive_params.rc` (edition 2026) and `examples/scoped/recursive_fns.rc` (edition 2027) show direct and mutual recursion, a local and the procedure's own parameters as arguments, a record parameter, `uncall`, and the frame stack's overflow stop.

**Slices.** A slice parameter (#2025, `crates/recant-syntax/src/slice_calls.rs`) is an array parameter whose base and length are run-time words: `array a[]` or `array u8 a[]` in edition 2026, `a: &[u32]` or `a: &mut [u32]` in edition 2027. Its elements are one word each (a 64-bit element type is `R-WF-027`). An argument for it is a whole declared array, array parameter or slice, or the half-open range `a[lo..hi]` of one (`&a[lo..hi]` or `&mut a[lo..hi]` in edition 2027; `..` is a symbol of both editions), with public `u32` bounds. A fixed-length parameter does not take a slice (`R-WF-014`). Each slice parameter `a` of procedure `p` has two home words, its base `_p_a__base` and its length `_p_a__len`, slots after the others, on every procedure that has one. `len(a)` reads the length word; `a[i]` checks `i < len(a)` before and after it touches `m[_p_a__base + i]`, forward and backward, as a fixed array's bounds pair does. A call checks `lo <= hi` and `hi <= len(a)` for each range, and that two ranges of one array do not overlap, with `assert` before it writes any word, so an argument out of bounds stops with `SAssert` first. Then it computes each base and length into two zero words of the call (`_p_a__at ^= base + lo`, `_p_a__count ^= hi - lo`), swaps them into the homes, calls, swaps them back, computes them away and checks again. The sequence is its own mirror, so `uncall` and backward runs need no new rule. The two words of a call join its frame (Frames, above), so a recursive call keeps the caller's base and length; a procedure with a slice parameter can be on a cycle (Parameters on a cycle, above). Two slices of one array in one call are refused when their ranges are constants and overlap (`R-WF-012`), and stop with `SAssert` when they overlap at run time; two shared (`&`) slices may overlap, as L2 lets shared words. A whole array and a range of it in one call are refused (`R-WF-012`). Because the call computes the bounds again after it returns, a bound may not read a word that the call writes (`R-WF-012`). A contract on a procedure with a slice parameter has no template, so `--prove` does not prove it. Programs with no slice parameter do not change. `examples/scoped/slice_params.rc` (edition 2026) reverses a slice by divide and conquer, exchanges two disjoint slices of one array in one call, and stops for a reversed range, a range past the end and two overlapping ranges; `examples/scoped/slice_fns.rc` (edition 2027) runs a recursive binary search, `recant` of it, a sum over a range that can be empty, and a fixed-length array parameter passed as a slice.

**Known limit.** Local arrays, the array fields of a local record, and the hidden words that the reader adds for a strided `for` counter or an `if` or `match` condition, do not move to a frame: a recursive call that reaches one of them while it is not zero (its outer activation is in the scope) stops with `SAssert`. Recursion through a procedure with a fixed-length array parameter, or a record parameter with an array field, stays refused (`R-WF-013`). A slice has one-word elements and one dimension, a multi-dimensional array is not sliced, and `len(a)` of a slice is not a constant, so it cannot size an array, bound an edition 2026 `for` or appear in a contract.

## Contracts

A procedure may state a contract (#33 slices 1 to 3, issues #916, #946 and #957): any number of `requires e` and `ensures e` clauses between its header and its body. The clauses are proved, never run.

```
procedure step(x, y)
  requires y == 0           // a condition on the entry state
  ensures y == old(x) + 1   // a condition on the exit state; old(x) is x at entry
  ensures x == old(x)
  y += x + 1
```

- **Meaning.** For every entry state whose slots (those of the procedure and of the procedures it calls) are zero and whose words satisfy every `requires` clause, the run of the procedure (as `main`) ends, stopping for no reason (no failed assertion, no `SFuel`, no park or memory stop), and its exit state satisfies every `ensures` clause. A clause is an expression (core.bend `eval`) and holds when its word is not zero, as an `if` condition does. The derived operators (`-e`, `!=`, `>`, `<=`, `>=`, `&&`, `||`, and the signed forms `<$`, `<=$`, `>$`, `>=$`, `>>$`) read in a clause as in a statement, as their core operators, so the prover sees core operators only (`pid_struct.rc` states its integrator bound as `!(s.integ >$ INTEG_MAX)`). A procedure with a loop is proved for a stated fuel and iteration budget, as its run lines state theirs, or for every input with no fuel when each of its loops states its [loop specification](#loop-specifications).
- **Words.** A clause reads the procedure's interface only: its scalar parameters, the fields `s.f` of its struct parameters, the declared variables and struct fields, and `const` words. The contract of a procedure with parameters reads only its parameter words and `const` words: L2 checks a call's arguments against the words the body reads, not the contract, so a call could pass a declared word that only the contract reads, and the proof of the template would not see the alias. In an `ensures` clause, `old(x)` is the word of `x` at entry, and `x` alone its word at exit. In either clause, `m[e]` is data-memory word `e` of the clause's state; a `requires` clause presumes the memory has that word, and an `ensures` clause must show it. `a[e]` is element `e` of the array `a` (a declared array, or an array parameter) on the clause's state, the data-memory word `base + e` of `a`, defined only for `e` below the length of `a`: a `requires` clause presumes `e` in range, and an `ensures` clause must show it, so a postcondition cannot read past its array into the next one, nor leave out a run whose bounds check stops. `old(a[e])` is that element at entry, with `e` read at entry too (`old(a[k])` after `k += 1` is the element at the old `k`). `old(x)` and `m[e]` are expressions of contracts only; scalar-array statements move an element with `x <=> a[e]` or `x ^= a[e]`. Record-array field reads also work in statement expressions. In edition "2027" a clause also reads closed constant expressions (#1585): a field of a constant record or tuple (`CFG.limit`, `BOUNDS.0`, `CFG.inner.limit`), an element of a constant array at constant indices (`TABLE[0]`, `MAT[0][1]`, `ROWS[0].val`), a scalar limit (`u8::MAX`, `i64::MIN`, `u64::BITS`), a `const fn` call and a constant postfix method (`limit(4)`, `TABLE.len()`, `u8::MAX.wrapping_sub(1)`), also through an import alias (`lib::CFG.limit`). Each folds to a literal with its declared scalar type when the program is read, so the type rules of the clause stay those of the statement (`R-WF-027`) and a 64-bit constant needs a 64-bit comparison. A constant that is not a scalar, an index or argument that is not a constant (`TABLE[i]`), and an index out of range are diagnosed (`R-WF-017`, `R-WF-014`); `old` of a constant name, field, or element is `R-WF-023`. A clause also reads a unit-only enum place (#1589): a variable, parameter, local, or struct field such as `mv`, `s.mode` and `s.inner.mode`, also in `old(mv)` and for an imported enum type. The place is its tag word (`mv.tag`), with the enum type rule of statements: it compares only with `==` or `!=` to a value of the same enum (`mv == Mode::A`, `mv == M.0`, `mv == old(mv)`); another enum, a number, an ordering or arithmetic operator, and a bare `requires mv` or `decreases mv` are `R-WF-027`. An enum with payload variants is read through `.tag` only. An indexed element of a unit-only enum array or its enum field reads the same way (#1593): `modes[i] == Mode::B`, `cfgs[i].inner.mode == old(cfgs[i].inner.mode)`, also for an array parameter, an array local and an imported enum type. In a procedure without parameters, a loop clause reads the declared words also when a record or enum local is open.
- **Erasure.** The reader checks the clauses and then erases them: the tree has no trace of them, so a program's core terms, R-MIR, PISA-T, energy counts (`energy.lock`) and run lines are those of the same program written without them, and the printer writes it without them. `recant_syntax::contracts::parse` gives a program with its contracts. One option reads them: with `--opt --opt-pebble` (#2008), `recant mir`, `build`, `run` and `profile` take each `requires x == 0` clause on `main` as part of its entry contract, so the R-MIR they make may burn such a word in place of its uncompute.
- **Proof.** recant-smt's `spec` certificate (`crates/recant-smt/src/spec_cert.rs`) runs core.bend's `exec` on the procedure's core terms in `QF_BV` (`QF_ABV` with a data memory of a stated number of words) and asks Z3 two questions: the premises (the `requires` clauses, the zero slots, the `requires` clauses' memory reads in range) must be `sat`, or the claim would hold vacuously; the premises with the claim negated must be `unsat`. An `ensures` clause's memory reads in range are part of the claim, so a postcondition cannot leave out a run that fails. A procedure without parameters is proved in its program; a parameterized procedure is proved once, on its template (`crates/recant-syntax/src/contracts_template.rs`: a fresh store word for each scalar parameter and each field of a struct parameter, a stand-in struct for each struct parameter, and a fresh region of data memory for each array parameter, past every declared array and every earlier region, so no two arrays of the template share a word), and L2 disjoint aliasing makes each call site a renaming of it. A call with arguments in the template is specialized as the compiler specializes it (a `call` and an `uncall` with the same arguments name one specialized procedure), and the proof runs the callee's body: a callee's contract is never assumed, so its `requires` clauses need no proof at the call and its `ensures` clauses give the caller nothing. L2 refuses a call that passes a word or array the callee reads directly or through any procedure it calls, and a call that passes one word or array twice, so no helper can alias a parameter and no two array parameters share a word. The premises presume zero exactly the slots of the procedures the subject runs (a caller's slots, open around the call, are free). Array statements, the template's own and its callees', are lowered as the compiler lowers them, bounds checks included, and proved against a free data memory of a stated number of words, which must hold every array of the subject; a program with an array has no raw `m[e]` (`R-WF-015`), so no statement reaches past the regions.

| Clause | Well-formed when |
|---|---|
| `requires e`, `ensures e` | `e` is a condition, not a statement: no update `x op= e`, swap `x <=> y` or `x = e` (`R-WF-022`); every name in `e` is a parameter, a declared variable, struct or `const`, not a local of the body nor undeclared, and in the contract of a procedure with parameters a parameter or a `const` (`R-WF-021`); a struct is read field by field and an array not at all (`R-WF-020`, `R-WF-019`, `R-WF-016`); `a[e]` names an array (`R-WF-016`), in the contract of a procedure with parameters an array parameter (`R-WF-021`); `old(x)` and `old(a[e])` only in an `ensures` clause and not of a `const` (`R-WF-023`); no `m[e]` in a program that declares an `array` (`R-WF-015`) |
| `invariant e`, `decreases v` on a `from` loop | each a condition as for `requires`/`ensures` (`R-WF-022`), naming the words in scope at the loop: in a procedure without parameters the declared words, in one with parameters its parameters, and in both `const` words and the enclosing `local`, `for` and `let` words (`R-WF-021`); `old(x)` and `old(a[e])` read the entry state (`R-WF-023` as in `ensures`); an `invariant` is a condition and `v` any scalar but `bool` (`R-WF-027`); at most one `decreases` per loop (`R-WF-022`) |
| a statement | no `old(x)` (`R-WF-023`) and no `m[e]` or scalar-array `a[e]` read as a value (`R-WF-024`) in its expressions (record-array field reads such as `pts[e].x` are permitted) |

The examples `examples/scoped/popcount.rc`, `fir.rc`, `chacha_qr_proc.rc` (the RFC 8439 quarter round, stated in full) and `pid_struct.rc` (Q15 output range and integrator clamp) carry contracts that `crates/recant-smt/tests/certs/spec.rs` proves. The Stdlib v0 kernels carry contracts on procedures that call helpers, which `crates/recant-smt/tests/certs/spec_calls.rs` proves: `bitonic8.rc` (from `h == 0`: the lanes end in signed ascending order and `h` holds 24 bits; lane sum or XOR preservation is not stated, since live Z3 does not decide either through the 24 exchanges within 300 s), `q16_sat.rc` (`q16_add` and `q16_sub`: the exact signed overflow flag, saturation toward the sign of `a`, the wrapped result otherwise; `q16_mul`: a 0 or 1 flag, saturation toward the sign of `a ^ b`, and the low half of `a * b + ROUND` otherwise; inputs kept) and `iir_biquad_q14.rc` (with i16 coefficients and inputs, `y` gains an i16 and the filter and inputs are kept). Contract words are 32 bits, so the exact 64-bit Q16.16 and Q14 values are not stated; `crates/recant-cli/tests/cli/stdlib.rs` checks them bit for bit. The array kernels carry contracts on array elements, which `crates/recant-smt/tests/certs/spec_arrays.rs` proves: `fir_array.rc` (from `tap < 4`: `y` gains the dot product of `x` and `h`, `out` gains `x[tap]`, and `tap`, `x` and `h` are kept) and `array_mix_proc.rc` (`mix`, a template over the array parameters `dst` and `src`: `key` and `src` are kept, and each `dst[i]` ends as its entry word plus `(src[i] ^ key) + i`, rotated left by 3). The Stdlib v0 kernels of #976 carry contracts that `recant check --prove` proves with live Z3, and whose clauses `tests/syntax/contracts.rs` checks on every stated run against a Rust reference: `crc32_byte.rc` (`crc32_byte`: the bitwise update is the table-driven Sarwate one, with the table written by its linear basis; `count` gains 1 and `byte` is kept), `siphash_round.rc` (`sip_round`: each entry word is a function of the exit words alone, the inverse round written out, so the round is a bijection), `fft_bfly_q15.rc` (`main`, in its supported domain: every output is a Q15 word, `b` or `w` zero gives `(a + 1) >>$ 1` on both outputs, and the inputs are kept) and `ekf_1d_q16.rc` (`kf_estimate`: a zero innovation keeps the prediction, and the estimate lies between the prediction and the measurement; `kf_variance`: the variance moves toward its fixed point 3612 and never past it, and stays in the domain; both keep their inputs).

### Loop specifications

A `from` loop may state its specification (#1102, Laws L3 and L10): any number of `invariant e` clauses and at most one `decreases v` clause between `from a` and `do`. Like a contract they are proved, never run, and erased before lowering (the core terms, R-MIR, PISA-T, energy and run lines are those of the loop without them). They read `secret` words freely, as contracts do (Law L8).

```
local i = 0 do
  from i == 0
    invariant i <= n && n == old(n)       // holds at the loop's head, each time
    invariant acc - old(acc) == i * (i + 1) >> 1
    decreases n - i                       // each return to the head makes it smaller
  do skip loop i += 1; acc += i until i == n
delocal i = n
```

- **Meaning.** Each `invariant` holds on the state at the loop's head, on entry and on every return to it; `v` is an unsigned word that each return makes strictly smaller, so the loop runs at most `2^32` times. `old(x)` is `x` at the procedure's entry. A clause names the words in scope at the loop, its enclosing `local`, `for` and `let` words included.
- **Proof.** With no fuel (`recant check --prove` with no `// run:` line, or `spec_cert::spec(.., None, ..)`), a procedure whose every reached loop states both kinds of clause, and which has no recursive call, is proved for every input (`crates/recant-smt/src/spec_induct.rs`): on entry `a` is true and `I` holds; from any head state where `I` holds (a fresh word for each word the loop writes, the others and every park flag as on entry; a `local`, `for` or `let` slot scoped inside the loop keeps its entry word, and each return must give it back), the body and the exit condition do not stop; when `c` is false the return runs and stops for no reason, `a` is false, every park flag is back, `I` holds again and `v` is smaller (`bvult`); the state after the loop is the body's from such a head where `c` is true. A loop without both clauses, an `uncall` of a body with a loop, or a recursive call needs a fuel and budget, as before. `examples/scoped/loop_inductive.rc` proves the triangular sum for every `n < 65536`, Euclidean division by repeated subtraction for every `num < 65536` and `0 < den < 65536`, and an in-bounds prefix XOR over an array parameter for every `n <= 8`.

## Attributes

The reader knows two attributes, each written before `fn` (or legacy `procedure`): `#[deny(thermodynamic_loss)]` and `#[budget(CLASS <= N, ...)]`. A procedure may carry both, and more than one of each.

A procedure may be put under `#[deny(thermodynamic_loss)]` (#52, #1015):

```
#[deny(thermodynamic_loss)]
procedure main
  a += b
```

- **Meaning.** The procedure must not lose energy against CMOS: `recant analyze` and `recant check` refuse a measured run in which it is Tier B at PISA-T, its highest multiplier M over every eta, E_cell and D of the parameter set below 1 (`crates/recant-cli/src/analyze.rs`, the tier rule). Tier A and `depends` pass: a procedure that pays for some eta of the set is not refused. The refusal is `R-NRG-004` thermodynamic-loss; it names the procedure, its M range, its breakeven eta* band, the parameter set, and the source lines of its erasures and of its most costly steps (`crates/recant-cli/src/analyze_deny.rs`). `recant check` judges each of the program's `// run:` lines (or the all-zero store when it has none) under the default set or `--params`; `recant analyze` judges its one run, and `--deny-thermodynamic-loss` puts every procedure under the attribute, a lifted function's too.
- **Names.** `deny`, `thermodynamic_loss`, `budget` and the class names are not keywords. Any other attribute is `R-SYN-001`, naming the two the reader knows.

A procedure may state an energy budget, `#[budget(CLASS <= N, ...)]` (#1104, Law L5):

```
const MAX_DATA = 12

#[budget(erased_bits <= 0)]
#[budget(data <= MAX_DATA, control <= 1)]
procedure qr(a, b, c, d)
  a += b; d ^= a
```

- **Meaning.** Each `CLASS <= N` limits one class of the procedure's static worst-case event counts (`recant cost`, `crates/recant-mir/src/cost.rs`): `data`, `erased_bits`, `fanouts`, `parks`, `memory`, `control` or `io` (each `in_exch`, `in_end` or `out_commit`, a crossing of the I/O horizon). `N` is a compile-time expression, including bound const parameters (else `R-WF-017`); an unknown class is `R-SYN-001`, naming the seven. The limits of every `#[budget(...)]` on one procedure all hold. The check needs no run: `recant check`, `recant cost`, `recant build` and `recant harness` refuse a budgeted procedure with no static worst case (a loop with no proven bound, recursion: `R-NRG-002` unbounded) and one whose worst case is over a limit (`R-NRG-003` over-budget, at the statement that takes the count over). A parameterized procedure's budget holds at every call site: each specialization (`qr__a0_b0_c0_d0`, ...) is judged (`crates/recant-cli/src/source_budget.rs`). An imported procedure keeps its budget, reported at the `import`. The budgets add to those of `config/energy.budgets`, which stay the owner's.
- **Erasure.** As a contract clause is, each attribute is read and then erased: the core terms, R-MIR, PISA-T, energy counts and run lines are those of the program written without it, and the printer writes it without it. `recant_syntax::contracts::parse` names the procedures under `deny` (`Contracted::denied`) and the resolved limits of each budget (`Contracted::budgets`). `examples/scoped/signed.rc` puts its `main` under `deny`; `examples/scoped/chacha_qr_proc.rc`, `ekf_1d_q16.rc` and `with_feistel.rc` state budgets.

## Secrets

Law L8, constant power (#1071): a word declared `secret` never decides control flow, never addresses memory, is never erased nor a rotation amount, and never reaches a public word except through the explicit `declassify(e)`. So the statements a run executes, the addresses it touches and the erasures it pays are the same for every value of the secrets, and with them the program's power trace. The check is static and runs as the program is read (`crates/recant-syntax/src/secret.rs`); codes `R-SEC-001` to `R-SEC-004`.

```
struct State { u32 a, u32 b }
secret struct State st          // every leaf word of st is secret
secret array u32 keys[4]        // every element is secret
u32 tag                         // public
procedure release(secret struct State s, u32 out)
  out ^= declassify(s.a ^ s.b)  // the one explicit release
```

- **What is secret.** `secret` qualifies a declared variable (`secret x`, `secret u32 x`), array (`secret array [T] a[N]`) or `struct` variable (`secret struct T v`: every leaf scalar and array of `v`), a field of a struct type (`secret [T] f`, `secret array [T] a[N]`, `secret struct S s`: every leaf under it, in every variable and parameter of the type), a parameter (`secret [T] p`, `secret array [T] a[N]`, `secret struct T s`), a `local` (`local secret [T] x = e do ... delocal x = d`) and a `let` (`let secret x [: T] = e`). Every other word is public, the data memory `m` and `for` indices included. The qualifier stands before the type.
- **Taint.** An expression is secret when it reads a secret word outside a `declassify`: every operator, core or derived (`-`, `~`, `!`, `!=`, `>`, `<=`, `>=`, `&&`, `||`, the signed forms), over a secret operand gives a secret result. `declassify(e)` is `e`, public, with the scalar type of `e` (`R-WF-027` checks through it); it is not a constant (`R-WF-017` in a `const`).
- **`R-SEC-001` secret-control.** No secret expression as an `if` condition or `fi` assertion (an omitted `fi` reuses the condition), a `from` assertion or `until` condition, or an `assert`. Compute both outcomes and select with a mask: `x += k & (0 - (t & 1))` adds `k` when `t` is odd with no branch (`examples/scoped/secret_arx_mac.rc`).
- **`R-SEC-002` secret-address.** No secret expression as the index of `m[e]`, `a[e]` or `s.a[e]`, in an exchange, an XOR or an array update. A public index into a secret array is allowed.
- **`R-SEC-003` secret-operation.** No `burn` of a secret word: an erasure's energy is the Hamming weight it clears. No `rotl=` or `rotr=`, and no shift `<<`, `>>` or `>>$`, by a secret amount. Variable shifts use a straight-line sequence of conditional swaps on PISA-T. Division operands must be public because invalid operands stop execution.
- **`R-SEC-004` secret-flow.** No secret into a public word: an update `x op= e` or array update `a[i] op= e` of a public target from a secret `e`; a swap or array exchange between a secret and a public word; `x ^= a[i]` of a public `x` from a secret array (a secret `x` may read a public array); `x <=> m[e]` of a secret `x` (the data memory is public); a public `local` or `let` initialized from, or a `local` closed with, a secret expression. A call or uncall passes arguments by reference, and both directions write them, so each argument's secrecy is its parameter's exactly: a secret argument to a public parameter could be moved into a public word, and a public argument to a secret parameter could receive a secret the callee writes into it. A struct argument is matched leaf by leaf. `out_commit` requires a public word. To release a secret, copy it into a public word through `declassify(...)`.
- **What is allowed.** Contract clauses read secrets freely (they are proved, never run; `declassify(e)` in a clause is `e`). Public words flow into secrets. `park`, `wake` and the zero assertions the reader writes (a `delocal`, a `let`, a bounds check, `parkz`/`wakez`) are correctness assertions that hold on every run, not choices, as in termination-insensitive noninterference; a run that fails one stops.
- **Inverses.** core.bend's `inv` keeps each statement's reads and writes (an update's inverse reads and writes what it does, a swap is its own inverse) and swaps an `if`'s or a loop's two conditions, both checked, so `uncall` and the uncomputation of a `with` satisfy L8 when the source does.
- **Erasure.** The qualifier and `declassify` are erased as the program is read: the core terms, R-MIR, PISA-T, energy counts (`energy.lock`) and run lines are those of the same program without them, and a program with no `secret` reads as before.

## Expressions

Expressions are core `Exp` and are read-only (R-EXP). There are exactly the core operators, and the derived forms `~`, unary `-`, `!=`, `>`, `<=`, `>=`, `&&`, `||`, `<$`, `<=$`, `>$`, `>=$` and `>>$`, which the reader writes as core operators in statements and contract clauses alike (`crates/recant-syntax/src/derived_ops.rs`, `crates/recant-syntax/src/signed.rs`), so the check, the printer, the lowerings, PISA-T and the contract prover see core operators only, and a derived form costs what its core operators cost. `old(x)` and raw memory reads `m[e]` are expressions of [contracts](#contracts) only. Scalar-array reads use dedicated xor/exchange statements; record-array field expressions are also supported (see [Edition 2027](#edition-2027)). A word is true when it is not zero; `!`, every comparison, `&&` and `||` give 1 or 0.

**Precedence**, loosest first: `||` · `&&` · `==` `!=` `<` `<=` `>` `>=` `<$` `<=$` `>$` `>=$` · `|` · `^` · `&` · `<<` `>>` `>>$` · `+` `-` · `*` `*^$` `*^` `/` `%` `/$` `%$` · `as` · `!` `~` `-`

Edition `"2027"` supports explicit scalar conversions: `expr as T`. The target is `bool`, an integer scalar type, or a scalar type alias. Casts chain to the left and bind between unary operators and multiplication. They preserve the source and erase no bits of stored state. They preserve secret taint; only `declassify` releases a secret. Contracts currently reject casts.

Conversion to `bool` tests the whole value for nonzero and produces 0 or 1. Conversion from `bool` first normalizes it to 0 or 1. Narrow unsigned targets mask the low bits; narrow signed targets sign-extend the low bits into their 32-bit store word. Widening an integer normalizes its declared width, then sign-extends signed sources or zero-extends unsigned sources. A 64-bit to 32-bit cast keeps the low word. Same-width signed and unsigned casts preserve the bit pattern. Thus `-1 as u64` is `0xFFFF_FFFF_FFFF_FFFF`, `255 as i8` is -1, and `(w >> 32) as u32` extracts the high word of a `u64`. Constant expressions use the same conversion rules. See [scalar_casts.rc](ed2027/scalar_casts.rc) for executable examples.

(This line is checked against the expression levels of `grammar.ebnf` by `tests/readme.rs`.)

| Syntax | Core form | Meaning |
|---|---|---|
| `12`, `0xff`, `0b1010`, `1_000` | `ELit{lit(v)}` | a 32-bit literal (`_` a digit separator) |
| `x` | `EVar{i}` | the variable with index `i` |
| `( e )` | `e` | grouping |
| `declassify(e)` | `e` | the value of `e`, made public: the explicit release of a secret ([Secrets](#secrets)) |
| `!e` | `ENot{e}` | logical not: 1 if `e` is 0, else 0 |
| `~e` | `EXor{e, ELit{lit(4294967295)}}` | bitwise complement, a derived form: `e ^ 0xFFFFFFFF` |
| `-e` | `ESub{ELit{lit(0)}, e}` | two's-complement negation modulo 2^32, a derived form: `0 - e`; a literal `e` folds (`-1` is `ELit{lit(4294967295)}`, `-0x80000000` is `0x80000000`) |
| `e1 * e2` | `EMul{e1, e2}` | the low 32 bits of the product (R-MUL) |
| `op.half(a0, a1, b0, b1)` | no core.bend form | one 32-bit lane (`half` is `lo` or `hi`) of the 64-bit operation `op` on `a1:a0` and `b1:b0`: `udiv64`, `urem64`, `sdiv64`, `srem64` (quotient and remainder, signed ones truncated toward zero), `umulhi64` or `smulhi64` (the high 64 bits of the 128-bit product). A zero divisor, and `sdiv64` or `srem64` of the signed minimum by -1, stop with `SAssert` before the update. Edition 2027 writes it for `/`, `%`, `/$`, `%$`, `*^` and `*^$` on 64-bit operands; see [wide_lanes.rc](arithmetic/wide_lanes.rc) |
| `e1 + e2`, `e1 - e2` | `EAdd`, `ESub` | modular sum and difference |
| `e << k`, `e >> k` | `EShl{e, k}`, `EShr{e, k}` | constant shift fast path (R-SHIFT); `>>` is logical; `k` ≥ 32 gives 0 |
| `e >>$ k` | `ESub{EShr{EXor{e, ELit{lit(2147483648)}}, j}, ELit{lit(2147483648 >> j)}}`, `j = min(k, 31)` | arithmetic (sign-filling) right shift by the constant `k`, a derived form: `((e ^ 0x80000000) >> j) - (0x80000000 >> j)`, which is floor(e / 2^j) for the signed word `e`; `k` ≥ 31 gives the sign fill, 0 or 0xFFFFFFFF |
| `e1 & e2` | `EAnd` | bitwise and |
| `e1 ^ e2` | `EXor` | bitwise exclusive or |
| `e1 \| e2` | `EOr` | bitwise or |
| `e1 == e2`, `e1 < e2` | `EEq`, `ELt` | equality and **unsigned** less-than |
| `e1 != e2`, `e1 > e2` | `ENot{EEq{e1, e2}}`, `ELt{e2, e1}` | inequality and **unsigned** greater-than, derived forms |
| `e1 <= e2`, `e1 >= e2` | `ENot{ELt{e2, e1}}`, `ENot{ELt{e1, e2}}` | **unsigned** less-or-equal and greater-or-equal, derived forms |
| `e1 && e2`, `e1 \|\| e2` | `ENot{EOr{ENot{e1}, ENot{e2}}}`, `ENot{ENot{EOr{e1, e2}}}` | logical and and or, derived forms: pure words, both operands always evaluated (no short circuit, no control flow), each 1 or 0 for any words. When both operands are already 1 or 0 (a comparison, a `!`, a literal 0 or 1, or a `&`/`\|` of those) they are `EAnd{e1, e2}` and `EOr{e1, e2}`; when one is, the other is made 1 or 0 by `ENot{ENot{e}}` |
| `e1 <$ e2`, `e1 >$ e2` | `ELt{EXor{e1, s}, EXor{e2, s}}`, `ELt{EXor{e2, s}, EXor{e1, s}}`, `s = ELit{lit(2147483648)}` | **signed** (two's complement) less-than and greater-than, derived forms: the sign bit flipped maps the signed order onto the unsigned one; a literal operand is biased when read (`x >$ 5` is `2147483653 < x ^ 2147483648`) |
| `e1 <=$ e2`, `e1 >=$ e2` | `ENot{e2 <$ e1}`, `ENot{e1 <$ e2}` | **signed** less-or-equal and greater-or-equal, derived forms |

The binary operators other than the comparisons group to the left: `a - b - c` is `ESub{ESub{a, b}, c}`, `x >> 3 << 3` is `EShl{EShr{x, 3n}, 3n}` and `a || b || c` is `(a || b) || c`. A comparison does not chain: `a == b == c` is a syntax error; write `(a == b) == c`. `&&` binds tighter than `||`, and both are looser than every comparison: `a < b && c != d || e` is `((a < b) && (c != d)) || e`. A unary `-` stands where an operand starts and a binary `-` after one: `a - -b` is `a - (0 - b)`, `-a * b` is `(0 - a) * b`. Shift counts may be expressions. Logical shifts by 32 or more give zero. Arithmetic right shifts by 31 or more give the sign fill. Division and remainder retain both operands and truncate signed quotients toward zero. A zero divisor or signed minimum divided by -1 stops with `SAssert` before the update.

## Diagnostics

Every diagnostic is an error with a stable code (`R-SYN-001`), a short name (`syntax`), a message and a span: the byte offsets `start..end` of the token found, of the name, or of a point (the end of the input is the point just after the last token; `no-main` is the point at the start of the file). The line and column are those of the span's start; columns count characters, from 1. The codes, their meanings and their core rules are listed in [DIAGNOSTICS.md](DIAGNOSTICS.md), which `scripts/generate/all.sh` writes from the one table of codes in the recognizer (`CODES` in `crates/recant-syntax/src/diag.rs`).

- **Renderings.** For people, `LINE:COLUMN: CODE NAME: MESSAGE` (the binary puts `FILE:` in front). As JSON, an object `{"code", "name", "severity", "message", "span": {"start", "end"}, "line", "column", "expected", "hint", "laws"}`, where `severity` is `"error"` and `expected` lists, for a syntax error, every terminal (quoted) or token class that could come where it was found, sorted; it is empty for the other codes. `hint` is the code's fix hint and `laws` the built-in laws that list the code ([laws.json](laws.json), from `crates/recant-syntax/src/laws.rs`). `recant-syntax --json` writes one line per file, `{"file": FILE, "diagnostics": [...]}`.
- **Syntax errors.** A syntax error names every terminal or token class that could come at the furthest point the parse of the broken construct reached, and the token found there.
- **Recovery.** The parse does not stop at a syntax error; it reports every independent error in one pass:
  - a statement that does not parse is skipped to the next statement boundary (`;`, `else`, `fi`, `loop`, `until`, `delocal`, `rof`, `do`, `end`) outside the `if ... fi`, `from ... until`, `local ... delocal`, `for ... rof` and `with ... end` blocks it is in, including the blocks it opened before the error; when the error expected the closing `fi` or `until` of the block it is in, that terminal is taken as missing, so the rest of the procedure is still read;
  - text after a statement of a procedure body that cannot follow it is skipped to the next `;`, where the body goes on;
  - a procedure that does not parse (for example, with a keyword for a name) is skipped to the next `procedure`;
  - every skip stops at `procedure` and at the end of the input.
- **Cascades.** An error found in a construct that already has a reported error is not reported: the construct is the broken statement or procedure, or the statement before text that cannot follow it, from its start to the error, and the earlier error is one found in it, or one whose skip goes past its start, or one found at the same token. So an error inside an `if` or a `from` hides the block's own later errors (a missing `fi` or exit assertion), not the errors of the statements after the block. A syntax error found at a token with a lexical error, or just after one, is not reported either. A lexical error in text skipped after an earlier syntax error is not reported. A lexical error does not stop the lexer: the bad text is one token that the parser reads as an identifier or a number.
- **The check.** A program with no lexical or syntax error is checked, and every violation of the check is reported, in the order the check finds them. The bound on operator chains (`too-deep`, 1000 operators) is also checked only then.
- **The park flags.** A program the check accepts is lowered to R-MIR, and its park flags are checked (`crates/recant-mir`, module `park`; codes `R-CHG`): a program that could stop with `SParked` (a read or write of a parked variable, a wake of a live one or in the other mode, a park of a parked one, flags that differ after an `if` or around a loop, a call whose flags are not the callee's, or `main` ending with a parked variable) is refused, each with the span of its statement, condition or procedure name, in source order. `SNull` stays a run-time stop.
- **Bound.** At most 100 diagnostics are reported: when there are more, the first 99 in source order and then `too-many`, and reading stops. `too-deep` on nesting also stops reading: nothing after it is reported.

## Recognizer

`crates/recant-syntax` is a lexer and parser for exactly this grammar, with the static check above, a printer and a lowering to core.bend terms.

- **One source.** `scripts/generate/all.sh` runs `recant-grammar`, which reads `grammar.ebnf`, checks it (every name is defined once and used, every terminal of the syntactic productions has a name, every production is lexical or syntactic but not both, no left recursion, no alternative that matches the empty input before another, no literal alternative that hides a later one, special sequences only where the engine reads them) and writes `crates/recant-syntax/src/grammar.rs`: each production as data, the terminal table, and a constant for each terminal. A grammar engine runs those productions over characters (the lexer) and tokens (the parser). The keywords, symbols, productions and expression levels come from the generated tables; no Rust table restates them. `scripts/generate/all.sh --check` and the crate's tests fail if `grammar.rs` is stale.
- **Grammar facts still in Rust.** Some rules about how to read the grammar are in the code, because EBNF cannot state them:
  - the roles of the productions `program` (the start), `module header` (imported declaration-only files), `identifier`, `number` and `string literal` (the token classes) and `layout` (skipped before each token) (`tablegen.rs`, and `Rule::Identifier`, `Rule::Number`, `Rule::StringLiteral` in the lexer and parser);
  - the longest-token rule, and the bad-literal rule (a number followed by a `name`) (`lexer.rs`);
  - the radix of each literal production: `hex literal` is base 16, `decimal literal` base 10 (`lexer.rs`);
  - the role of each statement production and of its parts (which expression is the condition, which body the then-branch): this is the core mapping, not syntax (`parse.rs`);
  - left grouping of the binary operators: `{ op, x }` in EBNF does not say how to group, so the parser folds each level to the left (`parse.rs`);
  - the depth limit (`engine.rs`, `MAX_DEPTH`);
  - the recovery rules above: which productions are statements and procedures, the statement boundaries and the blocks (`RECOVERY` in `parse.rs`, run by `engine/recover.rs`);
- the derived forms and their scope rules (`scoped.rs`, called by `read.rs`), and the core operators of the signed forms (`signed.rs`, called by `read.rs` and `contracts_read.rs`).
- **Tests.** Every example parses and passes the check; the printed form of each example parses to the same tree; the lowering of the core.bend examples equals core.bend's own terms (`procs`, `prog`, `lprocs`, `lprog`, `dprocs`, `dprog`, `sprog`); malformed programs (each one mistake in a real example) give the expected code, span, position and message; programs with several mistakes in real examples give exactly the expected set of diagnostics, in both renderings (the JSON is parsed back and compared); truncated and mutated examples never crash, end, and give at most 100 diagnostics; the span of every name, statement, expression and procedure of every example is its source text; the round trip compares trees through their span-free view (`Program::unspanned`); deep and long programs give `too-deep` or succeed, and never crash; edited grammars that the generator must refuse are refused; the keyword, symbol and precedence lists of this README agree with the grammar, and DIAGNOSTICS.md with the code table; each annotated example is the same tree and core terms as its source with the contract clauses cut out, its clauses hold on its stated runs, and every contract code comes from one mistake in a real contract or body (`tests/syntax/contracts.rs`). The stated results of the examples are checked on the real core semantics by `tests/bend.rs` (ignored by default, because it needs Bend 2; run `cargo test -p recant-syntax --test bend -- --ignored`).
- **Known limits.** A UTF-8 byte order mark is a `bad-character` (the grammar does not allow it). The generator does not find every alternative that hides a later one: it finds the literal and empty cases, not one hidden through repetition (`decimal literal | hex literal` would read `0` from `0x1f`).
- **Use.**

```bash
cargo run -p recant-syntax -- spec/lang/examples/*.rc             # parse and check
cargo run -p recant-syntax -- --print spec/lang/examples/fibonacci.rc  # print back
cargo run -p recant-syntax -- --core spec/lang/examples/call_swap.rc   # core.bend terms
cargo run -p recant-syntax -- --json spec/lang/examples/*.rc      # diagnostics as JSON
```

## Examples

The edition 2027 showcases are listed first; the later table is relative to `examples/`.

| File | Shipped capabilities |
|---|---|
| [ed2027/pipeline.rc](ed2027/pipeline.rc) | Braces, borrows, enum match, I/O horizons, wide arithmetic and automatic branch tokens. |
| [ed2027/range_totals.rc](ed2027/range_totals.rc) | Exclusive and inclusive ranges. |
| [ed2027/qualified_aliases.rc](ed2027/qualified_aliases.rc) | Aliases and qualified imports with private module namespaces. |
| [ed2027/secret_aliases.rc](ed2027/secret_aliases.rc) | Secrecy through aliases, arrays and enum payloads. |
| [ed2027/pattern_matching.rc](ed2027/pattern_matching.rc) | Reversible if let, OR-patterns, partial payloads and indexed enum subjects. |
| [ed2027/scalar_match.rc](ed2027/scalar_match.rc) | Scalar constants, OR-patterns, ranges, exhaustive domains and indexed scalar matches. |
| [ed2027/record_arrays.rc](ed2027/record_arrays.rc) | SoA structs/enums, nested records, wide leaves and whole-element exchanges. |
| [ed2027/const_generics.rc](ed2027/const_generics.rc) | Explicit and inferred const parameters across modules. |
| [ed2027/const_exprs.rc](ed2027/const_exprs.rc) | Expressions in lengths, ranges, const arguments and budgets. |
| [ed2027/impl_methods.rc](ed2027/impl_methods.rc) | Receivers, associated functions, nested calls, const methods and contracts. |
| [ed2027/local_records_and_indexed_methods.rc](ed2027/local_records_and_indexed_methods.rc) | Scoped records and indexed receivers. |
| [ed2027/local_arrays.rc](ed2027/local_arrays.rc) | Scoped fixed arrays, array-bearing records, and automatic uncomputation. |
| [ed2027/multi_dim_arrays.rc](ed2027/multi_dim_arrays.rc) | Row-major matrices, per-axis bounds, transpose, and nested constant tables. |
| [ed2027/array_expr_reads.rc](ed2027/array_expr_reads.rc) | Scalar array expressions, shared reads, nested indices, wide values and reversible conditions. |
| [ed2027/const_arrays.rc](ed2027/const_arrays.rc) | Typed constant tables, reversible runtime lookup and bulk array updates. |
| [ed2027/const_generic_types.rc](ed2027/const_generic_types.rc) | Generic structs, enums and implementations. |
| [ed2027/stdlib_showcase.rc](ed2027/stdlib_showcase.rc) | Bits, vectors, fixed-point, crypto and ring modules. |
| [ed2027/stdlib_v2_showcase.rc](ed2027/stdlib_v2_showcase.rc) | Wave 9 wavelets, hashing and reversible search. |
| [ed2027/matrix_showcase.rc](ed2027/matrix_showcase.rc) | Rectangular signed matrix products, row shear and trace. |
| [ed2027/bignum_showcase.rc](ed2027/bignum_showcase.rc) | Zero-erasure multi-limb arithmetic and modular addition. |
| [ed2027/swaps_len_assoc_consts.rc](ed2027/swaps_len_assoc_consts.rc) | Composite swaps, array lengths and associated constants. |
| [ed2027/runtime_for_loops.rc](ed2027/runtime_for_loops.rc) | Runtime bounds and reversed iteration. |
| [ed2027/const_fn_enums.rc](ed2027/const_fn_enums.rc) | Constant enum values, payload matching, enum `impl` const functions and constant enum locals. |
| [ed2027/self_and_slices.rc](ed2027/self_and_slices.rc) | Self types, variants and calls, type-alias calls and all six slice operations. |
| [io/stream.rc](io/stream.rc), [io/until_end.rc](io/until_end.rc), [arithmetic/words.rc](arithmetic/words.rc) | I/O boundaries and variable arithmetic. |

`recant lint FILE --fix` offers edition 2027 rules `manual-uncompute` (LINT-001), `redundant-skip` (LINT-005), and `identity-cast` (LINT-006). A matching initialized `local`/`delocal` becomes a `with { let ... } do { ... }` block only when reparsing preserves exact R-MIR control and data. The same check applies to removing brace-block `skip` and identity casts to `u32`, `i32`, `u64`, `i64` or scalar aliases. Untyped literal casts and narrow/boolean normalization casts remain. Composite locals without `= e` and legacy empty-block `skip` remain. Fixes are applied and checked one at a time, including chained casts.

In both editions, `zero-update` (LINT-007) and `inverse-pair` (LINT-008) report reversible no-ops under Law L1. Zero updates include parenthesized integer zero literals and explicit integer casts. Inverse pairs must be adjacent in one statement sequence and use token-identical operands: addition/subtraction, two XOR updates, or opposite rotations. Indexed places, array or memory reads, partial division and remainder operators, and call/uncall pairs are excluded. Rotations use `rotl=` and `rotr=`. Self-swaps remain errors under R-WF-005; typed suffix literals and symbolic rotation assignments are not language syntax. Fixes preserve comments and statement separators; a legacy block with no remaining statements gets `skip`. Each edit must parse and check, preserve valid energy budgets, add no burns, and preserve forward/backward R-MIR results on all declared run vectors (or the zero state when there are no vectors).

`unused-const-mut` (LINT-009) reports an edition 2027 `const fn` `mut` binding (a `let`, a `for` loop pattern, a tuple, struct or array destructuring name, a parameter binding, or a `mut self` receiver) that no assignment in its scope targets: plain or compound assignment to the name, a field, a tuple index or an element. The fix removes `mut` and must keep the exact R-MIR. `redundant-rotate` (LINT-010) reports `rotl=`/`rotr=` on a non-indexed place by a constant non-zero multiple of the width: 32 for `word`, `u32` and `i32`; 64 for `u64` and `i64`. A rotation by 32 on a 64-bit place swaps its halves and is kept; a rotation by zero is `zero-update`. `unused-local` (LINT-011) reports a `local` whose body never names the variable and whose initial and delocal values are the same literal expression (or are both omitted). Unequal values assert and are kept; variables, reads, division and remainder in the values are excluded, and so are array locals, which use memory. The fix replaces the block with its body; an empty body is removed (`skip` in a legacy block). Rotation and local fixes use the zero-update execution checks.

`self-swap` (LINT-012) reports a swap whose operands are token-identical, and `double-swap` (LINT-013) reports two adjacent swaps of the same two operands in either order (`x <=> y; x <=> y` or `x <=> y; y <=> x`), in both editions under Law L1. Plain self-swaps remain R-WF-005 errors, so LINT-012 reports indexed forms such as `a[i] <=> a[i]`. A pair whose index expression names a swapped operand is not reported. Swaps with an array element or a memory word are advisory, because their bounds check and memory access can stop the program; only swaps of non-indexed places are fixed. The fix removes the pair with the zero-update execution checks and keeps comments. `unused-const-let` (LINT-014, Law L11) reports an edition 2027 `const fn` `let` name, including tuple, array and struct destructuring names, that nothing after it in its block names: a read, an assignment, a method receiver, a shorthand field `P { x }`, a match guard or a comprehension. A field after `.`, a path segment after `::` and an explicit field label `P { x: 1 }` are not uses. Names that start with `_` are ignored. LINT-014 has no fix, because removing a `let` can remove an `assert` or a failing call in its initializer. `empty-else` (LINT-015, Law L1) reports an edition 2027 statement `if`, `if let` or `const fn` `if` that ends in an empty `else {}`. A comment in the removed text keeps the block. The fix deletes ` else {}` and must keep the exact R-MIR. `redundant-match-guard` (LINT-016, Law L1) reports an edition 2027 match guard that is a literal: an integer literal, or `true` or `false` in a `const fn`. A true guard is removed; a false guard is reported only, because its arm can never run. `redundant-assert` (LINT-017, Law L1) removes a run-time `assert` of a non-zero integer literal; a legacy block that loses its only statement keeps `skip`. Constant assertions are not reported. `double-negation` (LINT-018, Law L1) replaces `~~e` with `e`, and `!!e` with `e` only when `e` is already 0 or 1: a comparison, `&&`, `||`, another `!`, or `true` or `false` in a `const fn`. The result keeps parentheses around a compound `e`. `zero-shift` (LINT-019, Law L1) removes `<< 0`, `>> 0` or `>>$ 0` for an integer zero literal. These fixes keep comments and pass the zero-update execution checks.

`empty-with` (LINT-020, Law L1) reports an edition 2027 `with {} do { ... }` whose setup has no statement. The fix replaces the block with its body and removes `with {} do {}`. `identity-op` (LINT-021, Law L1) reports `e + 0`, `0 + e`, `e - 0`, `e | 0`, `0 | e`, `e ^ 0`, `0 ^ e`, `e * 1`, `1 * e` and `e / 1` in both editions, and the fix removes the literal and its operator. The literal must be an integer `0` or `1` without a cast; parentheses are permitted. `0 - e`, `1 / e`, `e * 0` and `e & 0` are not reported. `redundant-bool-cmp` (LINT-022, Law L1) reports an edition 2027 constant `==` or `!=` comparison against `true` or `false` in a `const fn`, a `const` or a `const assert`. The fix keeps `e` for `e == true` and `e != false`, and writes `!e` or `!(e)` for `e == false` and `e != true`. Runtime code is not reported, because a program can declare a variable named `true`. `self-comparison` (LINT-023, Law L1) reports a comparison of a plain place with itself, such as `x == x` or `p.a < p.a`, in both editions. Its message states whether the result is always true or always false. It has no fix. Indexed reads and calls are not reported. LINT-021 to LINT-023 ignore `requires`, `ensures`, `invariant` and `decreases` clauses. A LINT-020 to LINT-022 fix that would lose a comment is not applied; the lint is reported only. These fixes pass the zero-update execution checks.

`idempotent-op` (LINT-024, Law L1) reports `x & x` and `x | x` on a plain place, including field paths, parentheses and chains such as `a & x & x`, in both editions. The fix removes the operator and the repeated operand. `self-cancel` (LINT-025, Law L1) reports the leftmost pair of `x - x` or `x ^ x` on a plain place, such as `x - x + y`, as always zero. It has no fix. `a - x - x`, `a + x - x` and `a ^ x ^ x` are not reported, because the pair is not evaluated first. `redundant-bool-logic` (LINT-026, Law L1) reports a `&&` operand that is the uncast literal `1` and a `||` operand that is `0`, in both editions; in a `const fn`, a `const` or a `const assert`, `true` and `false` are also matched. Runtime `true` and `false` are not matched, because a program can declare variables with those names. The fix removes the operand only when the result stays a boolean: two or more other operands remain, or the sole other operand is a comparison, `&&`, `||`, `!` or a constant boolean literal. `5 && 1` and `x && 1` are not reported. `noop-const-assign` (LINT-027, Law L1) reports an edition 2027 `const fn` assignment to a non-indexed place or receiver that keeps its value: `+=`, `-=`, `^=`, `|=`, `<<=`, `>>=`, `rotl=` or `rotr=` with `0`, `*=` or `/=` with `1`, and `=`, `&=` or `|=` with the target itself. The fix removes the statement. Indexed targets, cast literals, `%= 1`, `*= 0` and `&= 0` are not reported. LINT-024 to LINT-026 ignore contract and loop clauses. A fix that would lose a comment is not applied; the lint is reported only. These fixes pass the zero-update execution checks.

`avoidable-burn` (LINT-002) also supports edition 2027 fixes. It reverses a proven update or removes a proven zero burn. The existing normalized R-MIR and execution checks apply; a successful rewrite can replace a backward burn horizon with recovery of the input. Run vectors that explicitly require that horizon prevent the rewrite.

Use `recant lint FILE --rule zero-update,LINT-008 --exclude inverse-pair --fix` to select rules. Repeat `--rule` and `--exclude` to extend their lists; exclusions take priority and apply to detection, fixes, reports, and the exit code. Unknown or empty rule names are usage errors. `--format human|json|sarif` selects the report format; `--json` is an alias for `--format json`. SARIF 2.1.0 reports contain warning rule IDs, 1-based source regions, and `fixable`/`fixed` properties. Exit 0 means no selected unfixed lint remains and no source check failed.

`recant doc FILE --format md`, `--format html`, and `--json` preserve tuple signatures, nested tuples, tuple arrays, const-generic tuple members and multidimensional arrays across declarations and parameters. Documentation accepts all 15 standard library catalog modules, including the legacy `signed` module. Edition 2027 output also lists free and `impl` `const fn` signatures (`Owner::name`), top-level `const assert` declarations with their messages, and the compiler-evaluated value of each constant when it differs from the source expression (`"value"` in JSON). The HTML `index.html` has an offline search box over every module and item; each result links to a stable `id` anchor on the module page.

`recant-lsp` provides `workspace/symbol`, `textDocument/foldingRange`, `textDocument/signatureHelp` and `textDocument/selectionRange` over JSON-RPC stdio. Workspace search matches names without case sensitivity across open files and transitive local imports; methods and associated constants name their owning type. Folding covers declarations, control blocks, multiline constant values, comments and imports in both editions, with recovery for incomplete source. Signature help preserves parameter syntax for reversible, qualified, const-generic, method, associated and compile-time calls, including unfinished argument lists; method calls omit the implicit receiver. Selection ranges form strictly nested token, expression, statement, block, declaration and document ranges. Positions and ranges use UTF-16; selection requests retain one result per input position, with invalid positions clamped to the document.

The v4 language server also provides `textDocument/typeDefinition`, `textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls`, and `textDocument/codeLens`. Type navigation follows typed bindings and fields to structs, enums or type aliases, including imported types, record arrays and `Self`; primitive types have no target. Call hierarchy supports reversible calls in both editions, receiver and associated methods, qualified imports and const functions. Results group call sites by caller or callee, keep methods on different types separate, and deduplicate shared imports. Search covers open documents and their transitive local imports, not other closed importers. Live lenses show inferred erased-bit and data-event bounds plus distinct caller counts. Const functions show a compile-time badge. When checking fails or no energy bound is available, lenses retain caller counts. Navigation and call-site ranges use UTF-16 coordinates; malformed or unknown targets produce no navigation result.

The v5 language server adds evaluated constant values to hover at declarations and references, including qualified imports. On checked documents, inlay hints show `= value` after computed constant initializers, const-function calls, records, tuples, arrays and comprehensions. Single scalar literals and negative scalar literals do not get value hints. Arrays show at most six entries followed by the total length; nested values have a display depth limit. Value hints respect the requested UTF-16 range.

Cleanup code actions use `refactor.rewrite`: zero updates, adjacent inverse pairs, edition 2027 redundant `skip`, identity casts to `u32`, `i32`, `u64` or `i64`, and the LINT-009 to LINT-013 and LINT-015 to LINT-022 rewrites (`Remove unused mut`, `Remove redundant rotate`, `Remove unused local`, `Remove no-op self-swap`, `Remove cancelling swap pair`, `Remove empty else block`, `Remove always-true guard`, `Remove always-true assert`, `Remove double negation`, `Remove shift by zero`, `Remove empty with setup`, `Remove identity operation`, `Remove boolean literal comparison`), and the LINT-024, LINT-026 and LINT-027 rewrites (`Remove idempotent operation`, `Simplify boolean logic`, `Remove no-op const assignment`). `self-comparison` (LINT-023) and `self-cancel` (LINT-025) have no code action. Narrow and boolean casts retain their normalization behavior. Indexed targets, partial division/remainder expressions, indexed reads and reversible call pairs are excluded. Edits preserve comments and valid block syntax; legacy empty blocks retain `skip`. Each edit runs through the LSP parser, static checks, MIR well-formedness and park checks before it is offered. Cleanup requires a document with no diagnostics and respects the request range and `context.only`; diagnostic quick fixes remain separate.

The v7 language server adds reversible refactors on documents with no diagnostics. `Invert reversible statement` applies to the statement at the cursor, and `Invert selected reversible statements` applies to a selection of complete sibling statements in one block. The edit reverses the statement order and inverts each statement in both editions: `+=` and `-=` swap, `rotl=` and `rotr=` swap, `cant`/`call` and `recant`/`uncall` swap, `retag` swaps its variants, `if` swaps its entry and `fi` conditions, `from` swaps its entry and `until` conditions, `local` swaps its initial and `delocal` values, `with` keeps its setup and inverts its body, an edition 2027 `for` range toggles `.rev()`, and `match` inverts each arm. `^=`, `<=>`, `skip` and `assert` stay. Two applications restore the first text. The server does not offer the edit for `burn`, `park`, `wake`, `in_exch`, `in_end`, `out_commit`, `let`, a loop with `invariant` or `decreases` clauses, a legacy `for`, a partial selection, or a result equal to the source. `Flip swap operands` exchanges the two sides of the `<=>` statement that holds the cursor or the selection. In edition 2027, `Wrap in with auto-uncompute block` moves the selected statements into the setup of a new `with` block with an empty body. These three actions use `refactor.rewrite`. `Extract to reversible procedure` uses `refactor.extract` in edition 2027: it moves the selected statements of a top-level `fn` into a new `fn extracted` (or `extracted_1`, and so on) before that `fn` and replaces them with a `cant` call. Parameters, locals, `let` temporaries and `for` cursors that the selection names become parameters with their declared type: `&mut T` when the selection writes them, `&T` when it only reads them, and `secret` when the declaration is secret. A `for` cursor becomes an untyped `&i` word parameter. Globals do not become parameters. The server does not offer the extraction in an `impl` method, for a selected `let`, or for a binding without a declared type. Each edit runs through the same checks as the cleanup actions before the server offers it.

The v8 language server adds edition 2027 actions for constant code. `Add missing match arms` is a quick fix for a `const fn` `match` statement or a `match` value expression that does not cover each enum variant: it adds `Enum::Unit`, `Enum::Tuple(_, _)` and `Enum::Record { .. }` arms before the closing brace and keeps the qualifier of an imported enum, such as `lib::Option::None`. A variant that only a guarded arm covers gets an unguarded arm. `Add wildcard match arm` adds `_` to a scalar constant `match` that is not exhaustive, including one that has only a guarded `_`. A statement arm gets `{}` or a `return` of a default value; a value arm gets a default value of the expected type. `Fill missing struct fields` is a quick fix for a constant struct literal: it adds each absent field with `0`, `false`, `[value; N]`, a tuple, a nested struct literal or the first unit variant of an enum. `Convert if let to match` and `Convert match to if let` (`refactor.rewrite`) apply when the cursor is on the head of a constant or runtime `if let` without an `else if` chain, or of a `match` with two arms, no guard and a bare `_` second arm. An empty `_ => {}` statement arm becomes an `if let` without `else`. The server does not offer a conversion that drops a comment. `Add explicit type annotation` (`refactor.rewrite`) adds `: T` to an untyped `let x` or `let mut x` in a `const fn` when the cursor is on the name; it does not apply to `_` or to a destructuring pattern. The server offers each of these edits only when the edited document has no diagnostics.

`textDocument/documentLink` returns canonical file URIs for resolved relative, `std/` and manifest package imports, with UTF-16 ranges covering the quoted path. Missing imports are skipped; unknown documents return an empty list and malformed parameters return `INVALID_PARAMS`.

Run a showcase with `recant check FILE` and `recant test FILE --engine both`; add `--prove` for contracts. `recant test` also accepts `--opt` (each vector also runs on the optimized R-MIR), `--list` (list files and vector counts, run nothing), `--format junit` (JUnit XML) and `--fail-fast` or `-x` (stop after the first failing file). See [AGENT_GUIDE.md](AGENT_GUIDE.md#toolchain-workflow) for formatting, documentation, host bindings and the language server.

Each example states its results in `// run: START -> RESULT` lines (a store is `[w0, w1, ...]`, the variables in order, optionally followed by `m [m0, m1, ...]`, its data memory; in a program with declared arrays (hidden ones too), the memory may leave out trailing words: a left-out word is 0 at the start, and in an end store it must be 0 at the end, on every engine and in both directions (#2012). The variables are always given in full, and a store that leaves one out is refused with the names of those it leaves out. In a program with raw `m[e]` and no arrays, the memory is the words the store gives; the examples that use the memory, park and burn are in `examples/memory/`, and those of the derived forms, whose stores end with their slots, in `examples/scoped/`) (with `with fuel N` or `with budget N` when the run needs more than core.bend's defaults, fuel 4 and budget 0, and `with horizon` when the run passes a `burn`). Those lines are the one place the results are written. `tests/bend.rs` runs each one in Bend 2 with core.bend's `exec` on the example's lowered terms, and checks the result and that the inverse run after it gives back the start (or, `with horizon`, stops with `SHorizon`). For the core.bend examples, the results are the ones core.bend states.

| File | Constructs |
|---|---|
| `call_swap.rc` | `+=`, `^=`, `if`, `call`, `<=>` (core.bend `procs`, `prog`) |
| `sum_loop.rc` | `from ... until`, `skip`, `call` (core.bend `lprocs`, `lprog`); the iteration budget it needs |
| `dot_product.rc` | `x += y * z` (MAC), `uncall` (core.bend `dprocs`, `dprog`) |
| `chacha_quarter_round.rc` | `+=`, `^=`, `rotl=` (core.bend `qround`) |
| `chacha_quarter_round_inverse.rc` | `-=`, `^=`, `rotr=` |
| `shift_rotate.rc` | `<<`, `>>`, `rotl=` (core.bend `sprog`) |
| `expressions.rc` | every expression operator, hex and decimal literals; three updates that leave their targets as they are |
| `fibonacci.rc` | recursion, `if` with an exit assertion that differs from the entry condition, `-=`, `<=>`, a run that stops for lack of fuel |
| `loop_stops.rc` | a loop's stops: `SAssert` on a return to the top, and the entry assertion checked before the body's fuel |
| `nested_loops.rc` | a loop inside a loop: the outer loop gets the run's budget, the inner loop its body's fuel |
| `called_loop.rc` | a loop inside a called procedure: its budget is the callee's fuel, not the run's budget |
| `assert_call.rc` | an `if` whose exit assertion can be false (`SAssert`), with a `call` in one arm |
| `spill_call.rc` | thirty variables, more than fit in registers, across nested calls: the backend spills nine to its frame below the stack |
| `contract_main.rc` | a `requires` and an `ensures` on `main` that name the declared variables (erased before the run; `recant check --prove` proves them) |
| `rec_in_loop.rc` | a recursive call inside a loop: the loop, the call and the saved link in one procedure; a nested loop entry that stops with `SAssert` |
| `scoped/popcount.rc` | `for`: a bit kernel, the population count by 32 rotations; a run that stops with `SFuel` and one whose slot is not zero (`SAssert`) |
| `scoped/fir.rc` | `local` inside `for`: a four-tap FIR filter over the data memory, the index as address and weight |
| `scoped/arx_hash.rc` | `for` in a called procedure and its inverse by `uncall` (Bennett's compute, copy, uncompute); `~` |
| `scoped/nested_locals.rc` | nested `local`s and their inverse by `uncall`; a slot that is not zero on entry (`SAssert`) |
| `scoped/recursive_frames.rc` | a `local` and a `for` index kept across a recursive call, an indirect cycle, and `uncall`, through the hidden frame stack; a recursion past its 64 words (`SAssert`) |
| `scoped/slice_params.rc` | slice parameters `array a[]`: a recursive divide-and-conquer reverse of `g[lo..hi]`, two disjoint slices of one array in one call, and stops for a reversed range, a range past the end and an overlap (`SAssert`) |
| `scoped/chacha_qr_proc.rc` | parameterized `procedure qr(a, b, c, d)` called on two disjoint 4-tuples and uncalled (RFC 8439 section 2.1.1) |
| `scoped/param_swap_rot.rc` | nested parameterized procedures with `local`, `for`, `~`, `<=>`, passing an in-scope `local` as an argument, and `uncall` |
| `scoped/fir_array.rc` | named fixed-length arrays `array x[4]` and `array h[4]`: 4-tap FIR dot product over `for i = 0 to 3` with `^= a[i]` and an out-of-bounds `SAssert` run |
| `scoped/array_mix_proc.rc` | parameterized procedure over two disjoint `array` parameters using `a[i] +=`, `a[i] rotl=`, `t <=> a[i]`, `local`/`delocal`, `call`/`uncall`, and an out-of-bounds `SAssert` run |
| `scoped/crc32_byte.rc` | IEEE 802.3 CRC-32 (`#44` Stdlib v0) using `const` words in expressions/`for`/`array`, `struct Crc32 { reg, count }`, and a `struct`-parameterized in-place reversible byte-update procedure matching `recant-workloads` |
| `scoped/pid_struct.rc` | discrete fixed-point Q16.16/Q15 PID controller (`#44` Stdlib v0) in the signed 32-bit domain (`>$`, `>>$`) over two disjoint structs (`PidGains`, `PidState`), in closed loop with Baseline A's plant for 32 samples (`meas[i + 1] +=`), `const` shift/rounding/saturation/clamping/count words, reversible Q15 output saturation and integrator anti-windup clamping, struct field updates/swaps/`park`/`wake`, and `array` traces matching `recant-workloads` (Baseline A's whole closed loop among its runs) |
| `scoped/signed.rc` | the signed derived forms `<$`, `<=$`, `>$`, `>=$` and `>>$` on the two's-complement corners, and a 16-bit sign extension `a << 16 >>$ 16` |
| `scoped/siphash_round.rc` | HalfSipHash 32-bit ARX round and one-block compression (not a finalized digest; `#44` Stdlib v0) over `struct SipState { v0, v1, v2, v3 }` with `const` rotation/IV words, disjoint struct-field scalar helper calls, and Bennett compute/copy/`uncall` |
| `scoped/q16_import.rc` | multi-file `import "q16_sat.rc"` (#1023): reuses imported `struct Sat`, `q16_mul` (with transitive `mulhi_s`), and `q16_add` while keeping `q16_sat.rc`'s own test store and `main` private, with hygienic root variable names `a` and `b` and a Z3-provable contract on `main` |
| `scoped/frame_codec.rc` | #1054: a reversible telemetry frame bitfield encoder and decoder (`uncall`) with `const` mask expressions (`(1 << 8) - 1`), binary and `_`-separated literals, `!=`, `>`, `<=`, `>=`, `&&`, `\|\|`, unary `-`, `assert` (runs that stop with `SAssert`), a `from ... until` without `loop`, and a Z3-provable contract |
| `scoped/clamp_if.rc` | ergonomic `if` (#1053): reversible signed upper-clamp and conditional shift using optional `else`, optional `fi` (with struct-field-precise call invariance), and both omitted together, with zero extra ancillae and Z3-provable contracts |
| `scoped/frame_struct.rc` | nested `struct` and `array` fields inside `struct`s (#1058): packet frame (`Header` with `array tag[2]` nested inside `Frame` with `array payload[4]`), sub-struct and array-field parameter passing, contiguous memory layout, and Z3-provable contracts |
| `scoped/typed_packet.rc` | explicit scalar types (`bool`, `i8`, `u8`, `i16`, `u16`, `i32`, `u32`, #1061): typed struct fields, typed array field, typed parameters and locals, signed `<$`/`>>$` vs unsigned `<`, 32-bit `rotl=`, and Z3-provable contracts |
| `scoped/with_feistel.rc` | safe automatic uncomputation (Law L6, #1067): a four-round Feistel cipher whose round function lives in typed (`let t: u32`, `let odd: bool`) and untyped `let` temporaries of a multi-statement `with` setup (update, nested `with`, `if` with omitted `fi` around a helper `call`, `for`), uncomputed automatically after the body; round keys borrowed from an `array` by an exchange in a `with` setup; Z3-provable contracts; run backward, it decrypts |
| `scoped/secret_arx_mac.rc` | constant power (Law L8, #1071): a keyed ARX tag with a `secret array` key, a `secret struct` state and `secret` parameters; round functions in `let secret` temporaries of a `with` setup (L6 with L8), a masked key add in place of a branch on a secret bit, a public `for` index, constant rotations, and one `declassify` that releases the tag; Z3-provable contracts; run backward, it takes the tag back |
| `linear_layer.rc` | a linear layer: only `^=`, constant `rotl=` and `<<` (the Serpent cipher's linear transformation), the exclusive-or swap, and a constant `^=` before a `rotl=` of the same word; the input of the linear-region pass (`crates/recant-opt`) |

Three files of `examples/memory` are written to stop with `SParked`, and the park-flag check (Diagnostics) refuses each before a run: `park_cross.rc` with `R-CHG-003` (`wake-mode`), `park_stops.rc` with `R-CHG-001` (`parked-access`) and `R-CHG-008` (`end-parked`), and `parked_bounds.rc` with `R-CHG-005` (`join-flags`). Their run lines are checked through the libraries, not `recant run`: in Bend by `tests/bend.rs`, on the R-MIR interpreter (crates/recant-mir), by recant-backend's `tests/memory` (the emulator against the interpreter, both ways) and by the `lower` certificates (crates/recant-smt).

`chacha_quarter_round.rc` writes the twelve steps as one sequence; core.bend groups them in four `qstep` calls, so its term is grouped differently but runs the same.

## Open design points

Fixed-point type annotations and source-level law/proof declarations remain deferred (#8, #33); slices of run-time length are shipped (Slices, above). Edition 2027 blocks, symmetric calls, scalar types, enums, borrows, aliases, SoA record arrays, const generics, const expressions and inherent methods are shipped features, documented above. This section is not a list of restrictions on those features.

Edition "2027" scalar match patterns accept integer and character literals, negative signed literals, scalar limits, named constants and associated constants. Use | for alternatives, lo..hi for an exclusive upper bound, and lo..=hi for an inclusive upper bound. Endpoints must fit the scrutinee type; typed constants must have that exact type. Empty ranges, overlapping alternatives and arms after _ are errors. A match needs _ unless its intervals cover the whole type domain. An exhaustive match without _ traps with SAssert on an invalid runtime word, in either direction.

Scalar subjects can be expressions such as `x & 3`, `(x >> 2) & 3`, `a + b`, `wide & 7`, `narrow as u32`, or `arr[i] & 1`, including struct and tuple fields and multiple array dimensions. Every arm must preserve all variables, arrays and indices read by the subject, including writes through procedure calls (L2). Secret subjects and secret indices are refused (L8). Expression values are computed into clean temporary words and uncomputed after the arm, with zero erasure. Bounds, division by zero and signed division overflow use `SAssert` stops. Scalar patterns require edition "2027". Plain enum places and enum array elements retain payload patterns; payload patterns are not valid on scalar expressions. See [scalar_match.rc](ed2027/scalar_match.rc) and [expr_match_showcase.rc](ed2027/expr_match_showcase.rc).

## Structural tuples (edition 2027)

Use `(u32, u64)` for an anonymous record with two or more elements. A trailing comma is optional. Empty and single-element tuples are not supported. Aliases preserve structural identity: `type Pair = (u32, u64)` is the same type as `(u32, u64)`. Element order, types, and arity must match.

Access fields by position: `p.0`, `nested.0.1`, `node.pos.1`, or `pairs[i].0`. Positions must be canonical decimal integers. Leading zeroes, radix prefixes, and digit separators are not valid. Named records do not accept numeric fields; tuples do not accept named fields. Edition 2026 and unversioned files reject these forms.

Tuples work in globals, shared and mutable parameters, aliases, struct fields, nested tuples, local and let bindings, fixed arrays, and const-generic types such as `([u32; N], u32)`. Existing record depth, leaf, and array-layout limits apply. Secret qualifiers apply to each affected leaf.

Use positional updates and swaps, whole-tuple swaps, or whole-tuple `+=`, `-=`, and `^=` updates. Bulk updates require matching types and disjoint operands. Enum-bearing tuples reject bulk updates. Boolean leaves reject arithmetic bulk updates. Shared borrows cannot be modified. Secret data cannot flow to public leaves or public addresses.

Native C99 and Rust bindings use deterministic generated records with fields `f0`, `f1`, and so on. Arrays retain the native array-of-record layout. The formatter and editor services support tuple types and numeric fields. See [tuples.rc](ed2027/tuples.rc) for executable examples.

## Compile-time functions and tables (edition 2027)

Use `const assert condition` or `const assert condition, "message"` at the top
level of edition `"2027"`. Assertions run after all module declarations resolve,
so they can refer to later constants and functions, imported declarations, and
`len(...)`. Imported modules also check their assertions. A false or zero
condition reports `InvalidConst` with `const assert failed` and the optional
message. Assertions do not create store fields or runtime instructions.

Inside a `const fn`, use `assert condition` or `assert condition, "message"`.
Conditions must be `bool`, `word`, or an untyped integer; typed integer scalars
and composite values are invalid. The compiler checks types in unused functions
and untaken branches. Only executed assertions can fail, with `const fn assert
failed` and the optional message. An assertion uses one evaluation step and does
not return a value. See [const_assert_showcase.rc](ed2027/const_assert_showcase.rc).

Declare a pure compile-time function with `const fn name(arg: u32) -> u32 { ... }`.
Mutable constant-function places support `=`, `+=`, `-=`, `^=`, `*=`, `/=`,
`%=`, `&=`, `|=`, `<<=`, `>>=`, `rotl=`, and `rotr=`. Places include mutable
locals, receiver fields, tuple fields, and indexed array elements. Each operator
uses the corresponding constant scalar operation. As with `/` and `%`, `/=`
and `%=` require unsigned scalars or words. Division by zero and invalid shift
counts are errors. Rotations use the target's 32-bit or 64-bit width. Typed
rotation counts must be below that width; word rotation counts wrap.
Runtime reversible updates retain their existing operator set.

Edition "2027" constant expressions and `const fn` bodies also accept built-in
methods on integer scalars: `count_ones`, `count_zeros`, `leading_zeros` and
`trailing_zeros` return `u32`; `reverse_bits`, `swap_bytes`,
`rotate_left(n: u32)` and `rotate_right(n: u32)` return the receiver type;
`min(other)`, `max(other)` and `clamp(lo, hi)` compare signed or unsigned by
type; `abs()` accepts only `i8`, `i16`, `i32` and `i64`. Each method uses the
exact width of the receiver (8, 16, 32 or 64 bits); a word or untyped value uses
32 bits, or 64 bits when it is too large for 32. `.len()` returns the outer
length of a constant array, record array, byte string or `[T; N]` parameter as
`u32`. Calls chain (`x.rotate_left(7).count_ones()`) and accept fields and
indexed elements as receivers. Const arguments, wrong arity, `bool` receivers,
`abs()` on unsigned types or the signed minimum, `clamp` with `lo > hi`,
mismatched operand types and unknown methods are R-WF-017 errors. Struct and
enum receivers use only their own `impl` methods. In `recant-lsp`, dot
completion, hover and signature help show these built-in methods.

Edition "2027" adds more built-in integer methods. `pow(exp: u32)` wraps at the
receiver width. `abs_diff(other)` returns the exact distance as the unsigned
type of the same width (`i8` gives `u8`). `signum()` accepts only signed types.
`is_power_of_two()`, `next_power_of_two()` and `ilog2()` accept only `u8`,
`u16`, `u32` and `u64`. A narrow receiver is masked or sign-extended to its
width first, so a value that wrapped before the call gives the same result. A
negative or non-`u32` exponent, `next_power_of_two()` past the type maximum and
`ilog2()` of zero are R-WF-017 errors. Constant arrays (including nested,
struct, tuple, enum and `[T; N]` parameters) and byte strings accept `first()`,
`last()`, `reverse()`, `contains(x)`, `count(x)` (returns `u32`),
`starts_with(prefix)` and `ends_with(suffix)`. On a byte string, `first()` and
`last()` return `u8`, and an empty byte string is an R-WF-017 error. On a nested
array, `reverse()` reverses the outer rows. Arguments must match the element
type, and untyped literals must fit it (`[u8; 2]` rejects `contains(256)`). A
prefix or suffix may be longer than the receiver; the result is then `false`.
A byte string compares only with a byte string or a `u8`. `sum()` returns the
wrapping sum of an integer array at the element width.

Edition "2027" also adds integer arithmetic methods. `wrapping_add(rhs)`,
`wrapping_sub(rhs)`, `wrapping_mul(rhs)` and `wrapping_neg()` wrap at the
receiver width, so `(-128 as i8).wrapping_neg()` is `-128`.
`saturating_add(rhs)`, `saturating_sub(rhs)` and `saturating_mul(rhs)` compute
the exact result and clamp it to the range of the type. `div_ceil(rhs)` rounds
the quotient up, and `next_multiple_of(rhs)` returns the smallest multiple of
`rhs` that is not less than the receiver; these two accept only `u8`, `u16`,
`u32`, `u64`, a word or an untyped integer. The argument and the result have the
type of the receiver, as for `min`. Two untyped integers in `0..=u32::MAX` wrap
or saturate as a word; other untyped values need a cast such as `as i64`. A zero
divisor, `next_multiple_of` past the type maximum, a signed receiver for
`div_ceil` or `next_multiple_of`, a `bool` or composite receiver, mismatched
types and an incorrect number of arguments are R-WF-017 errors.

Edition "2027" also adds overflow-reporting integer methods that return the
tuple `(Self, bool)`, as in Rust. `overflowing_add(rhs)`, `overflowing_sub(rhs)`,
`overflowing_mul(rhs)` and `overflowing_neg()` return the result wrapped at the
receiver width and `true` when the exact result is not in the range of the type:
`(250 as u8).overflowing_add(10)` is `(4, true)` and `i8::MIN.overflowing_neg()`
is `(i8::MIN, true)`. An unsigned `overflowing_neg()` reports `true` for each
value that is not `0`. `carrying_add(rhs, carry)` returns `self + rhs + carry`
and the carry out, and `borrowing_sub(rhs, borrow)` returns
`self - rhs - borrow` and the borrow out; these two accept only `u8`, `u16`,
`u32`, `u64`, a word or an untyped integer, and `carry` and `borrow` must be
`bool`. Two untyped integers in `0..=u32::MAX` calculate as a word; other
untyped values need a cast. Read the parts with a pattern or a tuple index:
`let (sum, carry) = a.overflowing_add(b)`, `a.overflowing_add(b).0.count_ones()`
and `a.carrying_add(b, true).1`. A `bool` or composite receiver, a signed
receiver for `carrying_add` or `borrowing_sub`, a `carry` or `borrow` that is
not `bool`, mismatched types, a const argument and an incorrect number of
arguments are R-WF-017 errors.

Edition "2027" also adds five methods for the signed types `i8`, `i16`, `i32`
and `i64`, as in Rust. `is_positive()` and `is_negative()` return `bool`, and
`0` is not positive and not negative. `saturating_abs()` and `saturating_neg()`
return the receiver type and do not overflow: `i8::MIN.saturating_abs()` and
`i8::MIN.saturating_neg()` are `i8::MAX`. `unsigned_abs()` returns the unsigned
type of the same width (`i8` gives `u8`) and is exact for each value:
`i8::MIN.unsigned_abs()` is `128`. As with `abs()` and `signum()`, an unsigned
receiver, a word and an untyped integer are R-WF-017 errors, thus write a cast:
`(-5 as i16).unsigned_abs()`. `div_euclid(rhs)` and `rem_euclid(rhs)` accept all
signed and unsigned types, a word and an untyped integer, and return the
receiver type. The remainder is not negative: `(-7 as i32).div_euclid(4)` is
`-2` and `(-7 as i32).rem_euclid(4)` is `1`. Two untyped integers in
`0..=u32::MAX` calculate as a word; other untyped values need a cast. A divisor
of `0`, `T::MIN` with a divisor of `-1`, a `bool` or composite receiver,
mismatched types, a const argument and an incorrect number of arguments are
R-WF-017 errors.

Edition "2027" also adds widening multiplication, two more absolute values and
six shifts, as in Rust. `widening_mul(rhs)` and `carrying_mul(rhs, carry)`
accept the unsigned types `u8`, `u16`, `u32` and `u64`. They return the tuple
`(Self, Self)` of the low half and the high half of the full product, and
`carrying_mul` adds `carry` (type `Self`) to the product. The result cannot
overflow: `(200 as u8).widening_mul(200)` is `(64, 156)` and
`u64::MAX.carrying_mul(u64::MAX, u64::MAX)` is `(0, u64::MAX)`. Untyped
integers in `0..=u32::MAX` calculate as a word, as for `carrying_add`.
`wrapping_abs()` and `overflowing_abs()` accept only the signed types, as
`abs()` does. `T::MIN.wrapping_abs()` is `T::MIN`, and `overflowing_abs()`
returns `(Self, bool)` with a flag that is `true` only for `T::MIN`.
`wrapping_shl(n)`, `wrapping_shr(n)`, `overflowing_shl(n)`,
`overflowing_shr(n)`, `unbounded_shl(n)` and `unbounded_shr(n)` accept all
signed and unsigned types and an untyped integer in `0..=u32::MAX`. The shift
count `n` is a `u32`, as for `rotate_left`. A right shift keeps the sign of a
signed receiver. The wrapping shifts use `n % T::BITS`, thus
`(1 as u8).wrapping_shl(9)` is `2`. The overflowing shifts return
`(Self, bool)` with a flag that is `true` when `n >= T::BITS`. The unbounded
shifts do not wrap the count: when `n >= T::BITS`, `unbounded_shl` gives `0`
and `unbounded_shr` gives `0`, or `-1` for a negative signed receiver. A signed
receiver for the multiplications, an unsigned or untyped receiver for the
absolute values, a `bool` or composite receiver, a shift count that is negative,
larger than `u32::MAX` or not a `u32`, mismatched types, a const argument and
an incorrect number of arguments are R-WF-017 errors.

Edition "2027" also adds two sign casts, three powers and four wrapping
divisions, as in Rust. These nine methods need a typed integer receiver; an
untyped integer, a `bool` and a composite receiver are R-WF-017 errors.
`cast_signed()` accepts only `u8`, `u16`, `u32` and `u64`, and
`cast_unsigned()` accepts only `i8`, `i16`, `i32` and `i64`. Each one takes no
arguments and returns the same bits as the type of the other sign and the same
width: `(255 as u8).cast_signed()` is `-1` as `i8`, and
`i64::MIN.cast_unsigned()` is `0x8000000000000000` as `u64`. `wrapping_pow(exp)`,
`saturating_pow(exp)` and `overflowing_pow(exp)` accept all signed and unsigned
types, and `exp` is a `u32`, as for `pow`. `wrapping_pow` wraps at the receiver
width, thus `(2 as u64).wrapping_pow(64)` is `0`. `saturating_pow` clamps to
`T::MIN..=T::MAX`: a negative base gives `T::MAX` for an even `exp` and
`T::MIN` for an odd `exp`, thus `(-2 as i8).saturating_pow(8)` is `127` and
`(-2 as i8).saturating_pow(9)` is `-128`. `overflowing_pow` returns
`(Self, bool)` with a flag that is `true` when the exact power does not fit.
`wrapping_div(rhs)`, `wrapping_rem(rhs)`, `wrapping_div_euclid(rhs)` and
`wrapping_rem_euclid(rhs)` accept all signed and unsigned types, and `rhs` has
the receiver type. They give the results of `/`, `%`, `div_euclid` and
`rem_euclid`, but `T::MIN` with a divisor of `-1` does not fail: the quotient
wraps to `T::MIN` and the remainder is `0`. A divisor of `0`, a sign cast on
the incorrect sign, an `exp` that is negative, larger than `u32::MAX` or not a
`u32`, mismatched types, a const argument and an incorrect number of arguments
are R-WF-017 errors.

Edition "2027" also accepts a byte string where the declared type is
`[u8; N]`. This applies to a typed constant, an element of a typed tuple or
array, a struct field, a `const fn` parameter, a `const fn` result and a typed
`let`: `const P: ([u8; 2], u32) = (b"hi", 1)`,
`const G: [[u8; 2]; 2] = [b"ab", b"cd"]` and
`const H: Hdr = Hdr { magic: b"RECA", ver: 1 }`. The value becomes a `[u8; N]`
array, and `N` must be the length of the byte string. `==` and `!=` also
compare a byte string with a `[u8; N]` array of the same length, thus
`P.0 == b"hi"` and `P == (b"hi", 1)` are `true`. A different length gives
`constant array length mismatch`, and a different element type such as
`[u32; 2]` or `[i8; 2]` gives `constant structural type mismatch`; the two are
R-WF-017 errors.

Edition "2027" also adds exact integer methods. `leading_ones()` and
`trailing_ones()` count the one bits at the receiver width and return `u32`.
`midpoint(rhs)` returns the exact average rounded toward zero, so
`(-1 as i32).midpoint(0)` is `0` and `i64::MIN` with `i64::MAX` gives `0`; it
does not overflow. `isqrt()` returns the integer square root, so
`u64::MAX.isqrt()` is `4294967295`. `ilog10()` and `ilog(base)` return the
logarithm rounded down as `u32`. These methods accept all signed and unsigned
types, a word and an untyped integer; `midpoint` needs a cast for an untyped
value outside `0..=u32::MAX`. `is_multiple_of(rhs)` returns `bool` and accepts
only `u8`, `u16`, `u32`, `u64`, a word or a non-negative untyped integer.
`0.is_multiple_of(0)` is `true`, and another value is not a multiple of `0`.
The argument of `midpoint`, `ilog` and `is_multiple_of` has the type of the
receiver. A negative receiver for `isqrt`, a receiver `<= 0` for `ilog10` or
`ilog`, a base less than 2, a signed receiver for `is_multiple_of`, a `bool` or
composite receiver and mismatched types are R-WF-017 errors.

Edition "2027" also adds sequence update methods for constant arrays of each
element type and for byte strings. They do not change the receiver; each one
returns a new sequence of the same type and length. `a.set(index, value)`
replaces one element, `a.swap(i, j)` exchanges two elements (`i == j` changes
nothing), and `a.fill(value)` sets every element. Thus `[1, 2, 3].set(1, 9)` is
`[1, 9, 3]`, `b"abc".swap(0, 2)` is `b"cba"` and `b"".fill(0)` is `b""`. An
index is an integer in `0..len`. A value must have the element type: a byte
string and a `[u8; N]` array accept a `u8` or an untyped integer in `0..=255`,
and an array of nested arrays, tuples, structs or enums accepts a value of
that element type. A negative index, an index `>= len`, an index that is not an
integer, a value of a different type, a scalar, struct, tuple or enum receiver,
a const argument and an incorrect number of arguments are R-WF-017 errors.

Edition "2027" also adds ASCII byte methods for `u8`, `[u8; N]` and byte
strings. `is_ascii()` returns `true` when each byte is at most `0x7f`;
`b"".is_ascii()` is `true`. `to_ascii_uppercase()` changes `a..=z` to `A..=Z`
and `to_ascii_lowercase()` changes `A..=Z` to `a..=z`; all other bytes,
including `0x80..=0xFF`, stay the same, and the result has the type of the
receiver. `eq_ignore_ascii_case(other)` returns `bool`. On a `u8`, `other` is a
`u8` or an untyped integer in `0..=255`. On a `[u8; N]` array or a byte string,
`other` is a `[u8; M]` array or a byte string; different lengths give `false`.
Write a cast for an untyped receiver: `(65 as u8).is_ascii()`. A receiver of a
different type (such as `65`, a word, `i8`, `u16`, `u32`, `bool`, `[u16; N]` or
a struct array), an argument of a different type, a const argument and an
incorrect number of arguments are R-WF-017 errors. The methods chain:
`b"ab".set(0, 'Z').swap(0, 1).to_ascii_lowercase()` is `b"bz"`.

Edition "2027" also adds seven ASCII character-class predicates for `u8`,
`[u8; N]` and byte strings. Each one takes no arguments and returns `bool`, as
the Rust method of the same name does: `is_ascii_digit()` (`0..=9`),
`is_ascii_alphabetic()` (`A..=Z` or `a..=z`), `is_ascii_alphanumeric()` (a
letter or a digit), `is_ascii_hexdigit()` (`0..=9`, `A..=F` or `a..=f`),
`is_ascii_uppercase()` (`A..=Z`), `is_ascii_lowercase()` (`a..=z`) and
`is_ascii_whitespace()` (`0x09`, `0x0A`, `0x0C`, `0x0D` or `0x20`; the vertical
tab `0x0B` is not whitespace). On a `[u8; N]` array or a byte string, the
result is `true` when each byte is in the class, thus `b"".is_ascii_digit()` is
`true`. The receiver rules and the R-WF-017 errors are those of `is_ascii()`:
write `(65 as u8).is_ascii_uppercase()` for an untyped receiver.

Edition "2027" also adds the three remaining ASCII predicates with the same
receiver rules and errors: `is_ascii_control()` (`0x00..=0x1F` or `0x7F`),
`is_ascii_graphic()` (`0x21..=0x7E`; the space is not graphic) and
`is_ascii_punctuation()` (a graphic character that is not a letter or a digit).

Edition "2027" also adds the bit width `T::BITS` for the integer types `u8`,
`i8`, `u16`, `i16`, `u32`, `i32`, `u64` and `i64`. Its value is `8`, `16`, `32`
or `64`, and its type is `u32` for each `T`, as in Rust: `u8::BITS == 8` and
`let n: u32 = i64::BITS` are correct, and `let n: u64 = u64::BITS` in a
`const fn` is a type mismatch. `T::BITS`, `T::MIN` and `T::MAX` work in `const`,
`const assert`, `const fn`, match patterns, array lengths
(`[u8; u8::BITS]`), runtime expressions (`out += u64::BITS`) and as the
receiver of a method (`u64::BITS.trailing_zeros()`). `T::BYTES` is the byte
width (`1`, `2`, `4` or `8`), also a `u32`, and works in the same positions:
`u64::BYTES == 8` and `u64::BYTES.count_ones()`. `bool::BITS`, `bool::BYTES`,
`bool::MIN`, `bool::MAX` and a different name after `T::` are R-WF-017 errors.

Edition "2027" also gives constant arrays and byte strings eleven combinators.
Some of them take const arguments in a turbofish, and the compiler checks every
length and bound.

| Call | Result | Conditions |
| --- | --- | --- |
| `a.concat(b)` | `[T; M + N]`, or a byte string for two byte strings | The element types must be the same. An array does not join a byte string. |
| `a.slice::<START, LEN>()` | `[T; LEN]`, or a byte string of length `LEN` | `START + LEN <= a.len()`. An array needs `LEN >= 1`; a byte string permits `LEN == 0`. |
| `a.take::<K>()` | `[T; K]`, or a byte string of length `K` | The same as `a.slice::<0, K>()`. |
| `a.skip::<K>()` | `[T; N - K]`, or a byte string of length `N - K` | The elements from index `K`. An array needs `K < N`; a byte string permits `K == N`. |
| `a.split_at::<K>()` | `([T; K], [T; N - K])`, or a tuple of two byte strings | The same as `(a.take::<K>(), a.skip::<K>())`. An array needs `1 <= K < N`; a byte string needs `K <= N`. |
| `a.chunks::<K>()` | `[[T; K]; N / K]` | `K >= 1` and `N` divisible by `K`. |
| `a.windows::<K>()` | `[[T; K]; N - K + 1]` | `1 <= K <= N`. |
| `a.flatten()` | `[T; N * M]` from `[[T; M]; N]` | The receiver must be a two-dimensional array. It is the inverse of `chunks::<M>()`. |
| `a.repeat::<K>()` | `[T; N * K]`, or a byte string of length `N * K` | An array needs `K >= 1`; a byte string permits `K == 0`. A nested array repeats its outer rows. |
| `a.enumerate()` | `[(u32, T); N]` | The index is the first tuple field. |
| `a.zip(b)` | `[(T, U); N]` | The two lengths must be equal. |

`chunks`, `windows`, `enumerate` and `zip` read a byte string as `[u8; N]`, and
they reject an empty byte string. `flatten` rejects a byte string. A typed
array keeps its element type: `[u8; 4]` joined with `[1, 2]` is `[u8; 6]`, and
a literal that does not fit the element type is an error. A result has 1 to
1024 scalar leaves, as each constant array has, and a repeated byte string has
at most 1024 bytes. The sum `START + LEN` cannot
overflow. A const argument must be a `u32` constant; in a generic `const fn` it
can be a const parameter, and `a.take::<K>()` then has the type `[T; K]`. When
a result length depends on a const parameter in a different way, the compiler
checks the lengths at each call of the generic function. The combinators chain
with the other methods, and their results work in `for` loops, comprehensions
and destructuring: `for (i, x) in a.enumerate() { ... }`,
`[x ^ y for (x, y) in a.zip(b)]`, `a.chunks::<2>().flatten().reverse()` and
`[1, 2, 3].concat([4, 5]).slice::<1, 3>()`. An incorrect number of const
arguments, a length or bound that is not permitted, different element types
and an incorrect receiver are R-WF-017 errors. `skip` stays a reserved word:
it is a method name only directly after a dot, as in `a.skip::<K>()`. The two
parts of `split_at` work in destructuring and with a tuple index:
`let (head, tail) = b"hello".split_at::<2>()` and `a.split_at::<1>().0`. When
`K` or the length of the receiver is a const parameter, the compiler checks
`skip` and `split_at` at each call of the generic function.

Edition "2027" also adds `a.split_first()` and `a.split_last()` for constant
arrays and byte strings. They take no arguments. `split_first()` returns the
tuple `(T, [T; N - 1])` of the first element and the remaining elements.
`split_last()` returns the tuple `([T; N - 1], T)` of the leading elements and
the last element. A byte string gives a `u8` and a byte string, and the
remaining byte string can be empty: `b"x".split_first().1` is `b""`. An array
of one element and an empty byte string are R-WF-017 errors, because an array
cannot have a length of zero. The parts work in destructuring, with a tuple
index and in method chains: `let (head, tail) = a.split_first()`,
`ps.split_first().0.x` and `ps.split_last().0.first().x`. When the length of
the receiver is a const parameter, the compiler checks the length at each call
of the generic function.

Edition "2027" also adds `a.transpose()` for constant arrays of two or more
dimensions. It takes no arguments and exchanges the two outer dimensions:
`[[T; C]; R]` becomes `[[T; R]; C]`, and element `[i][j]` moves to `[j][i]`.
The element type `T` can be a scalar, a struct, an enum, a tuple or an array,
thus `[[[u16; 2]; 3]; 4]` becomes `[[[u16; 2]; 4]; 3]`. For `G` of type
`[[u32; 3]; 2]`, `G.transpose()` has type `[[u32; 2]; 3]` and
`G.transpose().transpose() == G`. A one-dimensional array, a byte string, a
scalar, a value argument and a const argument are R-WF-017 errors, as for
`flatten()`. The dimensions can be const parameters:
`const fn flip<const R: u32, const C: u32>(a: [[u32; C]; R]) -> [[u32; R]; C] { a.transpose() }`.

Edition "2027" also adds byte serialization, array ordering and array
rotation. `x.to_le_bytes()` and `x.to_be_bytes()` accept only an integer
receiver. They return the two's-complement bytes of the value in little-endian
or big-endian order: `u8` and `i8` give `[u8; 1]`, `u16` and `i16` give
`[u8; 2]`, `u32`, `i32`, a word and an untyped integer give `[u8; 4]`, and `u64`
and `i64` give `[u8; 8]`. An untyped integer that is too large for 32 bits is
an R-WF-017 error; cast it with `as u64` first. On a constant array or a byte
string, `rotate_left(n: u32)` and `rotate_right(n: u32)` turn the elements by
`n % len` and keep the receiver type; an empty byte string stays empty. These
two methods keep their bit meaning on an integer receiver. On an integer array
or a byte string, `min()` and `max()` take no argument and return the smallest
or largest element (`u8` for a byte string); on an integer, they still take one
argument. `sort()` returns the elements in ascending order with the receiver
type, and `is_sorted()` returns `true` when the elements do not decrease. An
empty byte string or an array with one element is sorted. All of these
comparisons are signed for `i8`, `i16`, `i32` and `i64` elements and unsigned
for the other types. `product()` returns the wrapping product of an integer
array at the element width, as `sum()` does. These methods chain with the
others: `(0x01020304 as u32).to_be_bytes().reverse()` and
`a.sort().rotate_left(1)`. A `bool` receiver or element, a struct, tuple or
nested element, `product()` on a byte string, `min()` or `max()` of an empty
byte string and an incorrect number of arguments are R-WF-017 errors.

Edition "2027" also adds the integer byte-order constructors
`T::from_le_bytes(bytes)` and `T::from_be_bytes(bytes)`, where `T` is `u8`,
`i8`, `u16`, `i16`, `u32`, `i32`, `u64` or `i64`. They are the inverse of
`to_le_bytes()` and `to_be_bytes()`: `T::from_le_bytes(x.to_le_bytes()) == x`
and `T::from_be_bytes(x.to_be_bytes()) == x` for each value `x` of type `T`.
The one argument is a `[u8; W / 8]` array, an array literal of untyped integers
in `0..=255`, or a byte string of `W / 8` bytes, where `W` is the width of `T`:
1 byte for `u8` and `i8`, 2 for `u16` and `i16`, 4 for `u32` and `i32`, and 8
for `u64` and `i64`. The first byte is the least significant byte for
`from_le_bytes` and the most significant byte for `from_be_bytes`. The result
has the type `T` and the exact two's-complement value, so
`i8::from_le_bytes([0xFF]) == -1` and `i16::from_be_bytes([0x80, 0]) == i16::MIN`.
The constructors are valid where a constant expression is valid: a `const`
declaration, a `const fn` body (also a generic one), `const assert`, an array
comprehension, an array length, a const argument, a match pattern and a
constant operand of a procedure statement:

```recant
edition "2027"

const SIGMA: [u32; 4] = [u32::from_le_bytes(w) for w in b"expand 32-byte k".chunks::<4>()]
const MAGIC: u32 = u32::from_be_bytes(b"\xde\xad\xbe\xef")
const ROUNDTRIP: i64 = i64::from_le_bytes((-42 as i64).to_le_bytes())
const assert SIGMA == [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]
const assert MAGIC == 0xDEADBEEF && ROUNDTRIP == -42

out: u32

fn main() {
  out ^= u32::from_le_bytes(b"expa")
}
```

Method calls, indexes and fields chain after the call:
`u32::from_be_bytes(b"ABCD").swap_bytes()`. `bool::from_le_bytes`, an unknown
function such as `u32::nope(...)`, const arguments (`::<4>`), an incorrect
number of arguments, an incorrect number of bytes, an untyped element that is
not in `0..=255`, an element type that is not `u8`, an argument that is not an
array or a byte string, and a run-time variable argument are R-WF-017 errors.
In a generic `const fn`, a `[u8; N]` parameter is accepted and its length is
checked for each instance. The limits `T::MIN` and `T::MAX` are not changed.

A method call, an index, a field or a tuple index can also follow a number, a
byte string, an array literal or comprehension, a record literal, a tuple
literal or a parenthesized expression: `16.ilog2()`, `[1, 2, 3].reverse().first()`,
`[1, 2, 3][1]`, `b"abc".starts_with(b"a")`, `(a + b).count_ones()`,
`Point { x: 3, y: 4 }.norm()` and `(10, 20).1`. These suffixes chain, and they
bind tighter than a prefix operator and `as`: `-2.pow(2)` is `-(2.pow(2))`, and
`255.count_ones() as u8` casts the count. Use parentheses to call a method on a
negative or cast value: `(-3 as i8).pow(3)`. An index `[i]` must start on the
line of its receiver. The receiver must be a constant: a receiver that reads a
run-time variable is an R-WF-017 error. An array length or a const argument
accepts the number and parenthesized forms, for example `[u32; 2.pow(3)]`.

A method call can also follow a constant with more than one index, a tuple
index, or a mix of indexes and fields, without parentheses:
`grid[0][1].count_ones()`, `pair.0.len()`, `rows[0].0.len()`,
`p.items[0][1].abs()` and `rows[0].0[1].count_ones()`. Each index `[i]` must
start on the line of its receiver. A reversible `cant` or `recant` method call
keeps its receiver forms: a struct place or one index, then fields.

An index can also follow a field of an indexed constant without parentheses
and without a method call: `rows[0].0[1]`, `ps[0].arr[1]`, `rows[0].0[1][2]`
and `alias::ROWS[0].0[1]`. The chain must contain an index, then a field, then
an index. It reads a constant or a `const fn` local in `const` items,
`const assert`, `const fn` bodies, `let` values, array lengths, `match`
subjects and patterns, and procedure expressions. Each `[i]` must start on the
line of its receiver. Statement targets, borrows and `cant` or `recant` calls
keep the forms `a[i].f` and `p.f`; `cant ps[0].arr[1].bump()` is an R-SYN-001
error.

A byte string can be an element of a constant tuple at any depth:
`(b"hi", 42 as u32)` and `((b"a", b"b"), 2)`. `==` and `!=` compare these
tuples element by element, thus `b"abc".split_first() == ('a', b"bc")`,
`b"ab".split_at::<1>() == (b"a", b"b")` and `(b"hi", 1) != (b"ho", 1)` are
`true`. Read an element with `.0` or `.1`, call its methods
(`(b"hi", 1).0.len()`), and bind it with `let (a, b) = (b"hi", 1)` or
`let ((x, y), n) = ((b"a", b"b"), 2)`. A byte string has no type name, thus
write these tuples without a type: `const P = (b"hi", 1)`. A declared type
(`const P: ([u8; 2], u32) = (b"hi", 1)`), a `const fn` parameter or result of
such a type, an operator other than `==` and `!=`, and a byte string compared
with an array or a scalar element are R-WF-017 errors. In `recant-lsp`, dot
completion and hover follow these chains and tuple elements, and completion
shows `transpose` and `flatten` only on an array of two or more dimensions.

Edition "2027" also permits `const fn` in a local struct's `impl` block.
`Point::new(3, 4)` calls an associated function. A first parameter `self` or
`mut self` permits `p.norm2()` or `p.shifted(1)`. Both copy the receiver;
`mut self` changes only the copy. Reference receivers are not permitted.
`Point::norm2(p)` is the equivalent explicit receiver call.

`Self` names the owning type in parameters, return types, record literals,
destructuring, and associated item paths. Methods support const parameters
such as `p.repeat::<3>()`. Const-generic owners support `Vec::<4>::zeros()`.
Calls can be chained with other calls, fields, and array indices. Imported
associated functions use the module prefix, for example `lib::Point::new(1, 2)`.
All bodies and branches are checked, including unused functions and untaken
branches. These functions produce no runtime procedure or host binding.
See [the associated constant function showcase](ed2027/const_impl_fn_showcase.rc).

### Constant enum values

Edition "2027" accepts enum values in every constant context. A declared enum
with unit, tuple, or record variants can be the type of a top-level `const`,
a `const fn` parameter, result, `let` binding, or mutable local, and a struct
field, tuple element, or fixed array element such as `[Option; 4]`. Payload
fields can be scalars or structs; a secret payload field is refused.

Build a value from its variant: `Color::Red`, `Option::Some(42)`,
`Op::Add { a: 3, b: 4 }`, or shorthand `Op::Add { a, b }`. Imported enums use
the module prefix, for example `lib::Option::Some(x + 1)`. Inside an `impl`,
use `Self::None`, `Self::Some(v)`, and `Self::Add { a, b }`. A single-field
shorthand in a general expression needs a trailing comma, as for structs.
A variant has no `..base` update. Unknown variants, a payload on a unit
variant, a bare tuple or record variant, wrong arity, unknown, missing, or
duplicate fields, and payload type mismatches are `R-WF-017`.

`==` and `!=` compare two values of the same enum: they are equal when the
variant and its payload are equal. Two different enums, an enum value and an
integer, and all other operators are refused. An enum value has no fields:
read the payload with `match`.

In edition `"2027"` constant code, `==` and `!=` also compare two structs of
one type, two tuples, two arrays, and two byte strings, and give `bool`.
Structs and tuples compare field by field, arrays element by element at any
depth, and byte strings byte by byte (`b"a" != b"ab"`). An inline literal
compares with a typed value on either side in `const assert` and `const fn`:
`A == [1, 2, 3]`, `Point { x: 1, y: 2 } == P`, `(1, true) == T` (in a
top-level `const` initializer, put the named constant on the left or wrap a
leading struct, tuple, or array literal in parentheses, e.g.
`(Point { x: 1, y: 2 }) == P`). Ordering and arithmetic on
these values, different struct types, a struct and a tuple, different tuple
arity, array length or element type, different `[T; N]` lengths, an aggregate
and a scalar, and an untyped element out of the typed range are `R-WF-017`.

A bare unit variant keeps its scalar meaning. `const T: u32 = Color::Red`,
`match tag { Color::Red => ... }` on a `u32`, and `state.tag == Color::Red`
read the tag word. The same `Color::Red` is an enum value where the context
has type `Color`. A bare tuple or record variant such as `Option::Some` is
only a tag word. Two bare unit variants of different enums do not compare:
`Color::Red == Option::None`, and a `match` on a unit binding such as
`let c = Color::Blue` with a pattern of another enum, are `R-WF-017`.
A bare unit variant is also a method receiver: `Option::None.unwrap_or(3)`,
`Color::Blue.code()`, `lib::Option::None.unwrap_or(3)`, and inside an `impl`
`Self::None.unwrap_or(3)` call the `const fn`, and calls chain.

`match` in a `const fn`, as a statement or as a value, accepts unit patterns
(`Option::None`, `Color::Red | Color::Blue`), tuple payload patterns
(`Option::Some(v)`, `Pair::Both(a, _)`), record payload patterns
(`Op::Add { a, b }`, `Op::Add { a, .. }`, `Op::Add { .. }`), and `_`. A match
that covers every variant needs no `_`; a missing variant, a variant matched
twice, an arm after `_`, a pattern of another enum, wrong arity, and unknown
fields are errors. Payload names are immutable, have the exact payload type,
and are in scope in their arm only. They cannot repeat or shadow a local, and
an OR-pattern cannot bind names.

An arm of a constant `match` can have a guard: `Option::Some(v) if v > 10 =>
v`, `0..=255 if x % 2 == 0 => 1`, `1 | 2 if flag => 0`, and `_ if flag => 0`.
The guard follows the `const if` condition rule and can read the payload
names of its arm. An arm is selected only when its pattern matches and its
guard is true; if the guard is false, the next arms are tested. A guarded arm
does not cover its pattern. Thus later arms can repeat its variants, values,
or ranges, and the match must be exhaustive without its guarded arms. An arm
after an unguarded `_`, or on an unguarded variant or value, is an error. The
reversible `match` statement in a procedure has the same guard syntax and
coverage rules (Tagged enums and reversible match).

`if let Option::Some(v) = opt { v + 1 } else { 0 }` tests one pattern in a
`const fn` body or a constant expression. `while let Step::Next(n) = step(cur)
{ cur = n }` evaluates its value before each iteration and stops at the first
value that does not match. Both accept the `match` patterns for enums and
scalars: `Phase::Idle`, `Packet::Data { len, .. }`, `1..=3`, and `1 | 2`.
An `else` can continue with `if let` or `if`. Payload names are in scope in
the matched block only, not in `else` and not after the statement. In a value
position `if let` requires `else`, and both branches must have one type. A
bare `_` pattern is an error, because it always matches. A `while let` that
never stops fails at the 100,000-step limit.

`impl Option { const fn some(v: u32) -> Self { Self::Some(v) } }` adds
associated constructors, and a `self` or `mut self` receiver adds methods:
`Option::some(5).unwrap_or(0)` and `opt.unwrap_or(0)`. `Self` works in types,
variant values, and patterns, also across imports.

A runtime enum local accepts a constant initializer:
`local opt: Option = Option::Some(42) { ... } delocal opt = Option::Some(42)`
or `local opt: Option = make_opt(7) { ... } delocal opt = make_opt(7)`. The
initializer sets the tag word and the active payload words; unused payload
words stay zero. The `delocal` value must restore all words to zero, or the
run stops with `SAssert` in both directions. A runtime enum place of exactly
the same enum type is also a valid initializer: `let e: Mode = mode` in a
`with` setup, or `local e: Mode = mode { ... } delocal e = mode`. A local
cannot have the name of an open local of any kind (`R-WF-007`). Enum
constants, constant functions, and their methods produce no runtime procedure
and no host binding.
See [the constant enum showcase](ed2027/const_fn_enums.rc).


Const functions can declare `u32` const parameters:
`const fn sum<const N: u32>(a: [u32; N]) -> u32 { ... }`.
Call `sum(a)` to infer `N` from the array length, or use `sum::<4>(a)`.
Inference follows nested arrays, record arrays, and tuple fields. All uses of
one parameter must infer the same length. A parameter used only in the result
needs an explicit argument, for example `iota::<6>()`. Explicit arguments can
use constant expressions, including an enclosing const parameter: `f::<N + 1>()`.
Each argument must be a constant in the `u32` range. Array lengths must be
positive and satisfy the existing 1024 scalar leaf limit.

Const parameters are immutable and cannot share a name with a function parameter
or local. They can occur in types, local annotations, loop bounds, repeats,
comprehensions, assertions, and nested const calls. The compiler checks every
body when declared, including unused functions and untaken branches. It retains
symbolic lengths until a call supplies them, then checks concrete types and
bounds. Imported calls such as `lib::sum(a)` and `lib::iota::<6>()` use the
callee's module constants and helpers. Const parameters and functions produce
no runtime storage or host binding declarations. See
`ed2027/const_fn_generics_showcase.rc` for complete examples.
Functions accept zero to eight scalar, struct, tuple, or fixed-size array parameters,
including type aliases and imported types, and return any of these types.
A parameter is a binding pattern with a type: a name, `mut` name, `_`, or a
tuple, struct, or array pattern, as in
`const fn dot((a, b): (u32, u32), [c, d]: [u32; 2]) -> u32` and
`const fn area(Rect { w, h }: Rect) -> u32`. A parameter binding is immutable
unless it has `mut`. A `mut` binding is a copy, so an assignment does not change
the caller's value. Parameter names must be unique across all parameters, and a
local cannot shadow them. `self` is valid only as the `self` or `mut self`
receiver. Local bindings support `let`,
`let mut`, optional type annotations, and assignments `=`, `+=`, `-=`, and `^=`.
Bindings also accept `_`, tuple patterns with at least two elements, and struct
patterns: `let (mut q, r) = divmod(17, 5)` and
`let Point { x, y: mut py, .. } = point`. An array pattern
`let [a, mut b, _] = arr` binds every element of a fixed-size array. Its
element count must equal the array length, also when a const-generic `[T; N]`
gets its length from a call. A byte string is not an array for this pattern.
Patterns can nest. Struct names can
be qualified imports or type aliases. Use `..` to discard remaining fields;
without it, list every field once. A trailing comma is permitted. An optional
`: Type` checks the whole right-hand value before destructuring. Each binding
has its own `mut`; `let mut _` is invalid. Duplicate names, duplicate or unknown
fields, wrong shapes, missing fields, and local shadowing are errors in all
branches, including unused functions. The right-hand expression is evaluated
once. Composite bindings are independent value copies. See
[const_fn_destructure_showcase.rc](ed2027/const_fn_destructure_showcase.rc).
Use `if`/`else if`/`else`, bounded `for i in lo..hi` or `lo..=hi`, and `return`.
A final expression returns its value. Empty loop ranges run zero times.
Use `while condition { ... }` for condition-controlled iteration. Conditions use
the same bool/word checks as `if`. `break` exits the innermost `for` or `while`;
`continue` starts its next iteration. Both are invalid outside loops, even in
unused functions or untaken branches. `return` exits the whole function.
Loops can run zero times and do not guarantee a return. Every condition check
and control transfer counts toward the 100,000-step evaluation limit.
Changes to outer mutable locals persist; loop-local bindings end with each
iteration. Bindings can hide top-level constants, but cannot shadow another
local or parameter. These statements are available only in `const fn` bodies;
runtime reversible procedures are unchanged. All constant work is removed
before R-MIR and host binding generation.
See [const_fn_while_control.rc](ed2027/const_fn_while_control.rc) for GCD, modular
inverse, integer square root, early search, and nested loop control.
Struct and tuple literals can occur in bindings, returns, and arguments.
Fields can be in any order, and literals can have trailing commas. A single
`(e)` remains a parenthesized expression. Read nested fields with `line.a.y`
or `t.0.1`, including on call results: `make_point(3, 4).x` and `divmod(17, 5).1`.
Use `let mut` for field updates (`p.x += 1`, `t.0 = 2`) or whole value assignment.
Values are copied: changing `b.x` after `let mut b = a` leaves `a.x` unchanged.
All declarations and branches are type checked, including unused functions.
Secret types and runtime state are not valid function inputs. Enum values
are valid; see Constant enum values.
Composite comprehensions such as `[make_point(i, i * i) for i in 0..4]` retain
the 1024 scalar-leaf limit. Use their constants for reversible bulk updates.
See [const_fn_records.rc](ed2027/const_fn_records.rc) for composite functions,
record tables, and reversible runtime updates.
Fixed-size arrays include nested arrays, record arrays, and tuple arrays. Each array
must be nonempty and have at most 1024 scalar leaves. Array literals, repeats, and
comprehensions work in bindings, returns, and call arguments. Read call results with
`fib_table()[7]`, `matmul2(A, B)[1][0]`, or `make_pts()[2].x`; `len(fib_table())`
returns the first axis length. Mutable locals support indexed updates such as
`a[i] += e`, `m[r][c] = e`, and `pts[i].x ^= e`, plus whole-array assignment.
Copies do not share mutations, including nested array elements. Parameters and
immutable bindings cannot be updated. Invalid indices and type or length mismatches
are errors.
Use `match x { 0 => { return 1 }, 1 | 2 => { return 2 }, _ => { return 3 } }`
for scalar dispatch. Patterns support constants and inclusive or exclusive ranges.
Arms must be disjoint and exhaustive; empty ranges are errors. A match definitely
returns only when every arm definitely returns. Static checks include unused
functions and untaken branches. Match execution uses the constant evaluation budget.
See [const_fn_arrays_match.rc](ed2027/const_fn_arrays_match.rc) for Fibonacci tables,
inverse permutations, matrix multiplication, and scalar classification.
Conditions follow the existing bool/word rules; typed integers require a comparison.

Edition "2027" also permits compile-time value expressions:
`const MASK: u32 = if WIDE { 65535 } else { 255 }` and
`const N: u32 = match MODE { 0 => 7, _ => { let n = 8; n } }`.
Use these in constants, array elements and comprehensions, and in const function
bindings, assignments, assertions, arguments, returns, and block tails.
An `if` value requires `else`; `else if` chains are allowed. Each block must
end with a value expression without a semicolon. Use explicit returns in
statement branches, not inside a value branch.
Branch types must agree, including record identity, tuple fields, and array
lengths. An untyped integer can take the scalar type of another branch.
Match patterns must cover the complete scalar domain or end with `_`.
Overlapping patterns, empty ranges, out-of-range patterns, and arms after `_`
are errors. All branches are checked, including unused functions and untaken
arms. Only the selected branch executes, under the constant evaluation budget.
Thus `if d != 0 { n / d } else { 0 }` is safe when `d` is zero.
Block locals do not escape and cannot shadow outer locals. Only mutable locals
can change. Runtime reversible expressions and legacy syntax do not accept
these forms. See [const_value_expr_showcase.rc](ed2027/const_value_expr_showcase.rc).

Calls may refer to later functions, recurse, and use imported functions and constants.
They are accepted in constant initializers, array lengths, const-generic arguments,
scalar match patterns, and runtime expressions whose arguments are constant.
The compiler replaces each call with its value. There is no runtime
procedure, host binding, state field, or erasure cost for the function.
`cant` and `recant` cannot call a compile-time function. A compile-time function
cannot call a reversible procedure or read runtime state.

Use `[expression for i in lo..hi]` or `[expression for i in lo..=hi]` in a typed
constant array initializer. Nested comprehensions build matrices; outer loop
variables are visible in inner values and bounds. Each range must be nonempty
and match its declared axis. The total array size cannot exceed 1024 scalar
elements. The compiler checks the size before it allocates the element vector.
Loop variables cannot shadow an enclosing binding.

A `const fn` loop and a comprehension can also read the elements of a constant
array or byte string: `for x in xs { ... }` and `[expression for x in xs]`.
The source is a constant expression: an array constant or parameter, a
const-generic `[T; N]` parameter, an array literal, a call result, a field, or
`b"..."`. A nested array gives its rows, a record or tuple array gives its
elements, and a byte string gives untyped bytes, as `b"..."[i]` does. The
binding is a `let` pattern: a name, `mut` name, `_`, a tuple pattern
`(a, b)`, a struct pattern `Point { x, .. }`, or an array pattern `[a, b]`.
A `mut` binding is a copy
for one iteration; a comprehension binding cannot be `mut`. A range loop
accepts a name, `mut` name, or `_`. Append `.rev()`, `.step_by(K)`,
`.rev().step_by(K)`, or `.step_by(K).rev()` to the source; the modifiers
select element positions as they select range values. The source is evaluated
one time. A loop over `b""` does nothing. A comprehension needs 1 to 1024
elements. Over a const-generic `[T; N]` parameter a comprehension keeps the
length `N` and accepts `.rev()` but not `.step_by(K)`. A source that is not an
array or byte string, a pattern that does not match the element, and a
shadowed or duplicate name produce `R-WF-017`.

Evaluation permits at most 64 nested calls and 100000 steps per constant expression.
Statements, calls, loop iterations, and comprehension elements consume steps.
The expression nesting limit also applies. Invalid types, nonconstant arguments,
out-of-bounds indices, invalid shifts, division by zero, signed minimum divided
or reduced modulo minus one, dependency cycles, and exhausted limits produce
`R-WF-017` (`invalid-const`). Arithmetic uses the existing scalar word semantics;
signed operators retain their `$` spelling. Division and shifts are checked.

See [const_fn_tables.rc](ed2027/const_fn_tables.rc) for an IEEE CRC-32 table,
a popcount table, recursive Fibonacci, a matrix, and a reversible caller.
### Constant records and tuples (edition 2027)

`const ORIGIN: Point = Point { x: 1, y: 2 }` and
`const PAIR: (u32, u64) = (10, 20)` define typed compile-time values.
Fields can contain nested records, tuples, scalar arrays, earlier constants,
and `const fn` calls. Fields may be reordered; explicit fields must be unique.
Field shorthand `Point { x, y }` means `Point { x: x, y: y }`. A final `..base`
fills omitted fields from a value of exactly the same struct type, including
constant arguments: `Point { x: 9, ..base }`. Explicit fields override base
fields. The base is checked and evaluated even when all fields are explicit.
There is no comma after `..base`. Unknown and duplicate fields are errors.
Without a base, all fields are required. These forms support imported types,
nested records, arrays and tuples of structs, and `Self` in an implementation.
They also work in constant initializers of runtime locals. Single-field
shorthand is `Wrap { x }` in a constant or local initializer. In a general
expression, use `Wrap { x, }` to distinguish it from a block such as
`if flag { x } else { y }`. See `ed2027/const_struct_assign.rc`.
A tuple literal has at least two elements. `(expr)` remains a scalar expression.

Record and tuple arrays accept literals, repeats, and comprehensions:
`const PTS: [Point; 4] = [Point { x: i, y: i + 1 } for i in 0..4]`.
The total scalar leaf count cannot exceed 1024. The limit is checked before
array expansion. Enum elements and fields use variant values; see Constant
enum values.

Read fields with `ORIGIN.x`, `PAIR.0`, or `PTS[index].y`. Constant indices fold;
runtime indices use bounds-checked reversible lookup. `len(PTS)` returns the
outer length. These values are also available through imports and associated
constants, such as `Point::ZERO` and `lib::ORIGIN`.

Matching runtime records, tuples, and arrays support `+=`, `-=`, and `^=` with
constant values, including indexed records such as `p ^= PTS[index]`. Nominal
record types and tuple element types must match exactly. Boolean leaves permit
only `^=`. Constant values do not allocate runtime globals or host State fields.
See [const_records.rc](ed2027/const_records.rc) for forward and reverse execution
with a zero-erasure budget.


### Strided ranges

Edition "2027" ranges accept .step_by(K), .step_by(K).rev(), and
.rev().step_by(K) in for loops, const fn loops, and array comprehensions.
K must be a positive compile-time integer (literal, const, or const fn call).
Runtime loops require K <= u32::MAX. Zero, negative, and runtime strides
are rejected with InvalidConst.

Modifier order matters: (0..11).step_by(3).rev() visits 9, 6, 3, 0;
(0..11).rev().step_by(3) visits 10, 7, 4, 1. Inclusive ranges include the
upper endpoint before modifiers apply. Empty strided loops do nothing.
Constant strided loops expand at compile time, with a limit of 4096 expanded
iterations. Dynamic bounds use a nonempty guard and a zero-based trip counter,
so the cursor cannot wrap at u32::MAX. A stride of one uses the unit-stride
lowering. Power-of-two strides use shifts for offsets. The body must not write
the bounds or loop index. Secret runtime bounds are rejected.

Comprehensions must be nonempty and match their declared dimensions. Scalar,
nested, record, and tuple arrays retain the 1024-element or scalar-leaf limit,
checked before allocation. Constant function loops use signed i128 cursors
and retain the MAX_CONST_STEPS execution limit. Strides and range types are
checked even in unused constant functions. See
[strided_loops.rc](ed2027/strided_loops.rc).

## Execution trace and stop backtrace

Use `recant run FILE.rc --trace` to inspect execution on R-MIR. Each event gives
its step number, procedure, direction, call depth, source line and column, and
changed words or park flags. Backward events point to the same source statements
as their forward counterparts. Memory changes use `m[address]`; park flags use
`park(name)` with 0 for live, 1 for peak, and 2 for NullZero.

`--trace-limit N` retains at most N events (default 1000, minimum 1). Execution
continues after this cap; the report gives the full step count and marks a
truncated trace. A stop reports its source location, active call stack from
`main` inward, and live store. Waiting callers point to their call statements.
The exit remains 0 on success and 3 on a runtime stop.

Add `--json` for deterministic JSON. It also works without tracing on both
`--engine mir` and `--engine emu`. The object contains `ok`, `direction`,
`engine`, `steps`, `vars`, `memory`, and numeric `parks`. Success includes
`final_store`; failure includes `stop`, `stop_location`, `backtrace`, and
`store_at_stop`. Store objects contain `vars`, `memory`, and `parks`. Trace
reports also include `events` and `truncated`; emitted I/O appears in `outputs`.
Emulator reports use null source locations and an empty backtrace. With
`--opt`, source locations are unavailable and appear as null in JSON or `?:?`
in text. `--trace` requires the MIR engine; `--trace-limit` requires `--trace`.
Without `--trace` or `--json`, the run output is unchanged.

## Named store

`recant run`, `recant debug`, `recant bench`, and `recant profile` accept
repeatable `--set PATH=VALUE` instead of positional `--store` words. A path
names one declared scalar: a global (`x`), a struct or tuple field (`p.x`,
`s.inner.y`, `t.0`), or an array element (`a[2]`, `grid[1][2]`, `pts[1].x`).
Values are checked against the declared type: `bool` takes `true`, `false`,
`0`, or `1`; integers take decimal or `0x` hex, and signed types take a
leading `-`. `u64` and `i64` fill their low and high words. Every other word,
including compiler scratch words and array memory, starts at 0. The last value
for a repeated path wins. An unknown path, an out-of-bounds index, a wrong
index count, a whole struct or array, an out-of-range value, or `--set` with
`--store` or `profile --lift` exits 2.

A unit-only enum path (`mv`, `modes[1]`, `cfg.mode`, `pairs[0].0`) takes its
nominal variant, `Mode::B` or `lib::Mode::B` for an imported enum, and writes
its tag word. An enum `.tag` path (`mv.tag`, `t.tag`) takes an integer or the
variant of its own enum. Another enum's variant, an unknown variant, a bare
integer on a unit-only enum path, and a whole enum with payload variants (set
`t.tag` and its payload fields) exit 2. The debugger compares a unit-only enum
path with `==` or `!=` against a variant of its enum or a value of the same
enum (`break 12 if modes[0] != Mode::A`); `fuzz` draws every enum tag word,
also in enum arrays and nested fields, below its variant count.

A `// run:` line can write either store, or both, with the same paths:
`// run: { PATH = VALUE, ... } -> { PATH = VALUE, ... }` (an optional trailing
comma is allowed). Unnamed words are
0, and `{}` is the all-zero store. A named side can face a flat `[...]` side,
and the line takes the same `in [...]`, `out [...]`, `stop REASON`, `with fuel
N`, `with budget N` and `with horizon` as a flat line. A path given twice
(also as `arr[01]` and `arr[1]`), an unknown or composite path, a bad index,
an out-of-range value, or a malformed `{ ... }` fails that vector. `recant
test`, `fuzz`, `check`, `diff`, `lint` and `harness --vectors` read named
lines. When a named vector fails, `recant test` prints the wanted and actual
stores decoded on one line, for example `{ x: 4, p: { x: 3, y: -6 } }`; flat
vectors keep their word lists.

```recant
edition "2027"
struct Point { x: i32, y: i32 }
x: u32
p: Point
fn main() { x += 1; p.y -= 1 }
// run: { x = 3, p.y = -5 } -> { x = 4, p.y = -6 }
// run: {} -> { x = 1, p.y = -1 } with fuel 8
```

`recant run --named` prints the run line, then one `name = value` line per
declared global in source order, for example `p = { x: 3, y: -4 }`,
`t = (1, -4)`, `grid = [[1, 2], [3, 4]]`, or `(no globals)`. With `--json`,
the report adds `named`, an object with JSON numbers, booleans, arrays, and
objects (tuples are arrays); it is null when the run stops. With `--trace`,
the named lines follow the trace.

## Reversible debugger

`recant debug FILE.rc` opens a trace session at step 0, with the initial store.
It accepts `--store W,W,...`, `--input W,W,...`, `--backward`, `--fuel N`,
`--budget N`, `--opt`, `--max-events N` (default 100000, minimum 1), and
`--named`.
Memory words follow the variable words in `--store`, as for `run`; with declared arrays, left-out trailing memory words are 0.
Execution completes before the session opens. The event cap retains a prefix;
status distinguishes the retained step count from the full execution count.
A truncated prefix does not claim completion or show a later runtime stop.

Use `step [N]` (`s`) and `back [N]` (`b`) to move through instructions and block
ends. `next [N]` (`n`) and `rnext [N]` (`rn`) step over calls in either direction.
`finish` exits the active frame; `rfinish` rewinds past its entry. In `main`,
these reach the end or step 0. `continue` (`c`) and `rcontinue` (`rc`) move at
least one step, then stop on a breakpoint, a watch change, or a trace boundary.
All these commands honor breakpoints and watches. Counts must be positive.
`until COND` runs forward and `runtil COND` runs backward, at least one step,
until COND holds on the resulting state; the status then shows `hit until COND`
or `hit runtil COND`. A breakpoint or a watch stops them first, and a trace
boundary stops them with no hit. COND has the breakpoint condition form below.
`goto STEP` and `restart` ignore breakpoints and watches. Rewind applies the
recorded changes in reverse order, including memory and park flags. It does
not execute the program again or repeat input/output effects.

`break LINE` or `break PROC` returns an ID; `breaks` lists IDs and `delete ID`
removes one. `break LINE if COND` and `break PROC if COND` stop only when COND
holds on the state after the step (in reverse, the rewound state before the
reversed step ran). COND is `LHS OP RHS` with OP one of `==`,
`!=`, `<`, `<=`, `>`, `>=`. LHS is a scalar source path (`p.x`, `t.1`,
`pts[0].y`, `grid[1][2]`), a lowered word (`s__x`), or `m[ADDR]`. RHS is a
decimal or `0x` literal, `true`, `false`, or another scalar. Values compare by
declared type, signed and 64-bit included. The literal must fit the LHS type;
bool takes only `==` and `!=` against bool. Composite paths, unknown names, bad
indices and malformed conditions are refused, and no breakpoint is added.
The literal can be on either side (`3 < x`), but not on both. A bool path
alone is a condition (`flag`). `!`, `&&`, `||`, and `( )` combine conditions
in that precedence: `!(x == 1 && !flag) || mv == Mode::B`.
Line breakpoints match the executed event, after its changes in
either direction. Procedure breakpoints stop after forward entry. In reverse,
they stop when crossing either the return or the entry boundary of that frame.
`watch TARGET` accepts a variable, a struct prefix (matching `s__*`),
`m[ADDR]`, or a source path. A path watches every word under it: a field,
an element (its memory word), a record element, an array slice (`grid[1]`), or
both halves of a 64-bit value. Word and park changes trigger watches in both directions.
`watch TARGET if COND` stops only when TARGET changes and COND holds on the
resulting state (in reverse, the rewound state). A second `watch` on the same
target replaces its condition. Use
`watches` and `unwatch TARGET` to inspect or remove them.

`print [VAR]` (`p`) shows decimal and hexadecimal words and park status; for a
source path such as `p.x` or `pts[0]`, it prints `PATH = VALUE` decoded with
the declared type. `state` prints each declared global as `name = value`, and
`state PATH` prints one global, field, tuple position, element or slice;
`mem [ADDR [LEN]]` shows up to 16 words by default. `bt` (`backtrace`) shows the
active frames from `main` inward, their directions, depths, and source sites.
Waiting callers point to their call instruction; the innermost frame points
to the next instruction, or to the failing site at a stop. A completed run has
no active frames. `list [RADIUS]` (`l`, `where`) shows source around that site.
`status` (`info`) reports the cursor, last operation and changes, and any stop.
Use `help` (`?`) for commands and `quit` (`q`) to leave. Source mapping follows
`run --trace`; `--opt` has no source map or line breakpoints.

Command verbs ignore case. Empty input repeats the last `step`, `back`, `next`,
`rnext`, `continue`, or `rcontinue`. Piped stdin works without prompts.
`--commands "step 3; print; back 3; status"` runs a script without reading
stdin; semicolons and newlines separate commands. `--json` emits NDJSON: one
`event: start` object, then one object per command with `command`, `ok`,
`output` or `error`, and the current state (`step`, `total_steps`,
`executed_steps`, `phase`, `truncated`, `vars`, `memory`, `parks`, `backtrace`,
`last`, `line`, `col`, `stop`, `hit`). With `--named`, each record also
has `named`, the decoded globals, and each human status ends with them. Bad commands report errors without
changing the session. Runtime stops remain inspectable and can be rewound;
leaving the debugger returns 0. Invalid CLI arguments return 2.
