# Recant for coding agents

Start new kernels with `edition "2027"`. Use typed declarations, brace blocks, `fn`, `cant` and `recant`. Omit the header, or use `edition "2026"`, for legacy `procedure`/`call`/`uncall` syntax. Imported modules select their own edition.

[README.md](README.md) is the language reference; [grammar.ebnf](grammar.ebnf) defines syntax and [DIAGNOSTICS.md](DIAGNOSTICS.md) lists errors. Every `recant` fence below is a complete program. The syntax tests check all blocks; `crates/recant-cli/tests/cli/harness.rs` checks them with `recant check` and runs their vectors on R-MIR and the PISA-T emulator.

## A complete kernel

```recant
edition "2027"
struct Pair { sum: u32, diff: u32 }
x: u32
y: u32
out: Pair

fn sum_diff(a: &u32, b: &u32, r: &mut Pair)
  requires r.sum == 0
  requires r.diff == 0
  ensures r.sum == a + b
  ensures r.diff == b - a
  ensures a == old(a)
  ensures b == old(b)
{
  local t: u32 = a {
    r.sum += t + b
    r.diff += b - t
  } delocal t = a
}

fn main() { cant sum_diff(&x, &y, &mut out) }
// run: [5, 7, 0, 0, 0] -> [5, 7, 12, 2, 0]
// run: [0xFFFFFFFF, 1, 0, 0, 0] -> [0xFFFFFFFF, 1, 0, 2, 0]
```

The store is `x`, `y`, `out.sum`, `out.diff`, then the scratch slot `t`. Arithmetic here wraps modulo 2^32. `local` checks that its slot starts at zero and returns to zero after the stated `delocal` value is removed.

## Toolchain workflow

Use `recant init app --template lib --json` to start a project. Templates are
`minimal` (edition 2026 unless `--edition 2027`), and the edition 2027
`crypto`, `dsp`, `ecc` and `lib`. Each generated file passes check, test, fmt,
lint and doc. Init refuses to replace files and removes its partial output.

Use `recant fuzz kernel.rc --opt --engine both --json` to check the optimizer
against unoptimized execution on R-MIR and PISA-T. The command also checks
contracts and reversal. Use the reported `--replay W,W,...` command to check a
counterexample again. Replay uses the exact store, including scope slots and
memory, and does not shrink it. Invalid preconditions fail; malformed words or
wrong store widths are usage errors. JSON includes `opt` and `replay`.
Fuzz inputs follow the declared types (`bool`, 8/16-bit ranges, full 64-bit
pairs), and shrinking keeps them in range. Use repeatable `--set PATH=VALUE`
to pin a value in every input, `--replay '{ PATH = VALUE, ... }'` to replay a
named store, and `--named` to print the decoded counterexample
(`failure.named_input` in JSON).

Use `recant bench kernel.rc --engine both --compare-opt --round-trip --json` to
measure a kernel. It verifies the baseline and optimized runs before timing,
then reports exact step and cycle deltas with wall-clock statistics.

Use `recant repl --load kernel.rc --json --commands ':set x 5; :run; :back'` to
try a kernel on a live store. Expressions use the compiler's constant
evaluator. `:back` reverses the last `:run`, and failed definitions leave the
session unchanged. `:set w 0x123456789abcdef0`, `:set pts[1].x -7` and
`:set grid[1][2] = 5` set typed paths; `:state` decodes the store. Use `:lint`,
`:fmt`, `:opt on` and `:save kernel.rc` to export a session that passes
`recant check` and `recant fmt --check`. In `--json` mode these add `named`,
`lints`, `source`, `opt` or `path` to the object.

Use `recant mir kernel.rc --dot` for a Graphviz CFG with procedure clusters and
dashed call/uncall edges. Use `--json` for variable names, memory size, summary
counts and procedure blocks. Add `--opt` to inspect the optimized program.
Choose one export format; without either flag, the original text format stays
unchanged. Block heads, instructions and tails use canonical R-MIR text in the
JSON export. Memory size is in words, or null for raw memory with no run vector.

Save the kernel as `kernel.rc`, then use:

```sh
recant check kernel.rc --json
recant test kernel.rc --engine both --prove
recant fmt --check kernel.rc
recant doc kernel.rc --out docs --format html
recant bindgen kernel.rc --lang c --out kernel.h
recant bindgen kernel.rc --lang rust --out kernel.rs
recant bindgen kernel.rc --lang cpp --name kernel --out kernel.hpp
recant bindgen kernel.rc --lang go --name kernel --out kernel.go
recant bindgen kernel.rc --lang ts --name kernel --out kernel.ts
recant bindgen kernel.rc --lang js --name kernel --out kernel.mjs
recant bindgen kernel.rc --lang c --opt --consts --out kernel.h
```

`check` reports diagnostics; an empty JSON array and exit 0 mean the check passed. `test` runs `// run:` vectors forward and backward on both engines; `--prove` also proves contracts with Z3. `recant test --opt` also runs each vector on the optimized R-MIR and reports mismatches as `mir-opt` or `emu-opt`. `--list` prints each selected file, its kind and its vector count, and runs nothing; add `--json` for a parsable listing. `--format junit` prints JUnit XML for CI; library files show as skipped. `--fail-fast` (`-x`) stops after the first failing file and still prints a complete report. Fix the first diagnostic using its `hint`, then repeat. `recant fmt kernel.rc` prints canonical source; `recant fmt -` reads stdin. `recant fmt --check [PATH...]` lists files with formatting drift. `recant fmt --write [PATH...]` updates changed files after all inputs parse. Both flags accept recursive directories, skip hidden directories and target, and default to manifest test roots or the current directory. The standalone `recant-fmt` tool remains available. `recant doc` extracts documentation, contracts, costs, `const fn` signatures, `const assert` declarations and evaluated constant values; its HTML index has an offline search. `bindgen` emits host bindings. Configure the editor to start `recant-lsp` over standard input/output for diagnostics, navigation, document and range formatting, references, rename, document highlights, inlay hints, and full semantic tokens. Highlights distinguish reads from writes in the active file. Inlay hints show inferred binding types and call parameter names, including associated and receiver constant functions. Completion triggers on dots and colons; dot completion includes receiver methods and fields. Hover shows evaluated ground constant calls, with runtime-dependent calls omitted. Organize imports sorts standard-library imports first and removes duplicate statements when the import block has no comments. Edition 2027 field shorthand rewrites are checked before they are offered. Quick-fix edits can add missing match arms or an edition 2027 header, change a shared parameter to an exclusive borrow, and correct a mismatched delocal name. The server checks each edit with the parser before it offers the fix. References and rename search imported modules and open documents; closed importers outside those graphs are not searched. Rename preserves `self` and `Self`, rejects reserved names and declaration-scope collisions, and supports `prepareRename`. Semantic tokens use UTF-16 positions with declaration, readonly and secret modifiers. `recant doctor`, `recant editions --json` and `recant --help` show tools, editions and options.

For task-owned acceptance inputs, use `recant harness kernel.rc --vectors VECTORS.txt --budgets BUDGETS.txt --prove --json`. It checks static rules, both engines, contracts and budgets; the candidate cannot replace the supplied vectors with its own. Use `recant test --engine both` for I/O vectors: the acceptance harness does not support input/output streams. `recant run kernel.rc --store 5,7,0,0,0 --engine emu` runs one input; add `--backward` to reverse it.

Workspace symbol search covers open documents and their local transitive imports, with case-insensitive name matching and owning types for methods and associated constants. Folding ranges cover declarations, control blocks, multiline constants, comment groups and import groups in both editions, including incomplete buffers. Signature help supports reversible, qualified, const-generic, method, associated and const-function calls during typing; method argument positions exclude the implicit receiver. Selection ranges expand from tokens and expressions through statements, blocks and declarations to the full document. All ranges use UTF-16 positions.

LSP v4 adds `textDocument/typeDefinition` for typed variables, parameters, local and with bindings, fields and constants at declaration and use sites. It resolves structs, enums and aliases, including imported types, record arrays and `Self`; scalar primitives return no target. Use `textDocument/prepareCallHierarchy` followed by `callHierarchy/incomingCalls` or `callHierarchy/outgoingCalls` for reversible, method, qualified and const-function calls. The server groups and deduplicates call sites across open files and transitive local imports, preserving each method's owning type. Closed importers outside those graphs are not searched. `textDocument/codeLens` reports live erased-bit and data-event bounds with distinct caller counts above callable declarations. Const functions show a compile-time badge. Unavailable energy analysis falls back to caller counts. These endpoints use UTF-16 positions and handle malformed requests without terminating the server.

LSP v5 shows evaluated constants in hover at declaration and reference sites, including imported constants. Value inlay hints follow non-trivial initializers; scalar literals stay uncluttered. Records, tuples, arrays, comprehensions and const-function results use compact values, with arrays limited to six displayed entries and a total length. On clean documents, request `refactor.rewrite` or `refactor` code actions for zero updates, adjacent inverse pairs, redundant edition 2027 `skip`, same-type 32-bit or 64-bit casts, unused `const fn` `mut`, redundant rotations and unused locals. Narrow and boolean casts keep their normalization. Cleanup excludes indexed targets, partial division/remainder, indexed reads and call pairs. Every offered edit preserves comments and passes the full LSP check pipeline. Apply the workspace edit through `didChange` and check the published diagnostics. Omitted or empty `context.only` allows cleanup and diagnostic fixes; `quickfix` does not include cleanup. Use `textDocument/documentLink` for canonical file targets of relative, standard library and named package imports. Ranges cover the quoted import path in UTF-16; unresolved imports produce no link.

LSP v7 adds reversible refactors on clean documents. Put the cursor in a statement for `Invert reversible statement`, or select complete sibling statements for `Invert selected reversible statements`: the edit reverses the order and inverts each statement in both editions, and a second application restores the source. `Flip swap operands` exchanges the sides of the `<=>` statement that holds the cursor or the selection. In edition 2027, `Wrap in with auto-uncompute block` puts the selection in the setup of a new `with` block. Request these with `refactor.rewrite` or `refactor`. `Extract to reversible procedure` (`refactor.extract`, edition 2027) moves the selection of a top-level `fn` into a new `fn extracted` and calls it with `cant`; captured bindings become `&mut T` or `&T` parameters and keep `secret`, a `for` cursor becomes an untyped `&i` word parameter, and globals stay global. The server offers no inversion for `burn`, `park`, `wake`, `in_exch`, `in_end`, `out_commit`, `let`, loop specifications, a legacy `for` or a partial selection, and no extraction in an `impl` method or for a binding without a declared type. Every offered edit passes the full LSP check pipeline.

LSP v8 adds edition 2027 actions for constant code. Request `quickfix` on a non-exhaustive `const` `match` for `Add missing match arms` (enum variants, with `_` and `{ .. }` payloads and the import qualifier) or `Add wildcard match arm` (scalar subjects), and on a constant struct literal with absent fields for `Fill missing struct fields`. Request `refactor.rewrite` with the cursor on the `if` or `match` keyword for `Convert if let to match` and `Convert match to if let`; the `match` must have two arms, no guard and a bare `_` second arm, and the `if let` must have no `else if`. Put the cursor on the name of an untyped `let` in a `const fn` for `Add explicit type annotation`. The server offers an edit only when the result has no diagnostics, and it does not offer a conversion that drops a comment.

## Program shape and expressions

`recant lint kernel.rc --fix` parses and checks every rewrite. Manual uncompute, redundant exit assertions, redundant `skip`, and identity casts must preserve exact R-MIR control and data. In edition 2027, it can replace matching initialized `local`/`delocal` expressions with a `with` block, remove redundant `skip`, and remove same-type `u32`, `i32`, `u64` and `i64` casts (including scalar aliases). It keeps untyped literal casts, narrow and boolean normalization casts, and zero-initialized composite locals without an initializer. Legacy empty blocks keep `skip`. `recant doc` preserves tuple, nested tuple, tuple-array, const-generic tuple and multidimensional array types in Markdown, HTML and JSON.

Both editions support `zero-update` (LINT-007) and `inverse-pair` (LINT-008). They exclude indexing, partial division/remainder expressions, and calls. Adjacent inverse updates require token-identical pure operands. Rotations use `rotl=`/`rotr=`; zero casts use `0 as <integer-type>`. Swap pairs belong to `double-swap` (LINT-013), not `inverse-pair`. Plain self-swaps remain rejected by R-WF-005; `self-swap` (LINT-012) reports indexed self-swaps such as `a[i] <=> a[i]`. Swaps with array elements or memory words are advisory because their bounds check and memory access can stop the program. Fixes preserve comments, valid budgets, burn counts, and forward/backward R-MIR results on declared run vectors or the default zero state. `unused-const-mut` (LINT-009) removes a `const fn` `mut` that no assignment in scope targets, including `for mut x in xs`, `for (mut a, b) in pairs` and `for Point { x: mut px, y } in pts` loop patterns. `redundant-rotate` (LINT-010) removes a rotation by a non-zero multiple of the place width (32 or 64); `rotl= 32` on `u64` is kept. `unused-local` (LINT-011) unwraps a `local` whose body never names it and whose initial and delocal values are the same literal; array locals are kept. `unused-const-let` (LINT-014) reports a `const fn` `let` name that nothing after it names; it has no fix, and `_` names are ignored. `empty-else` (LINT-015) removes an edition 2027 `else {}` from a statement `if`, `if let` or `const fn` `if` when no comment is lost. `redundant-match-guard` (LINT-016) removes a literal true guard and only reports a false one; `redundant-assert` (LINT-017) removes `assert 1`; `double-negation` (LINT-018) removes `~~e`, and `!!e` only when `e` is a comparison, `&&`, `||` or `!`; `zero-shift` (LINT-019) removes a shift by a zero literal. `empty-with` (LINT-020) replaces an edition 2027 `with {} do { ... }` with its body; `identity-op` (LINT-021) removes `+ 0`, `- 0`, `| 0`, `^ 0`, `* 1`, `/ 1` and a leading `0 +`, `0 |`, `0 ^` or `1 *`, but never `0 - e` or `1 / e`; `redundant-bool-cmp` (LINT-022) rewrites a constant comparison against `true` or `false` to `e` or `!e`; `self-comparison` (LINT-023) reports `x == x` on a plain place and has no fix. `idempotent-op` (LINT-024) removes the repeated operand of `x & x` or `x | x`; `self-cancel` (LINT-025) reports the leftmost `x - x` or `x ^ x` as always zero and has no fix (`a - x - x` is not reported); `redundant-bool-logic` (LINT-026) removes `&& 1` or `|| 0` (and `true` or `false` in constant code) only when the result stays a boolean; `noop-const-assign` (LINT-027) removes an edition 2027 `const fn` assignment such as `a += 0`, `a *= 1` or `a = a` on a non-indexed target. LINT-021 to LINT-026 ignore contract and loop clauses. A fix that would lose a comment is not applied. Edition 2027 also supports `avoidable-burn` fixes through the normalized R-MIR and burn execution checks. An explicit backward-horizon expectation blocks a rewrite that would remove that horizon.

Select rules by name or code with repeatable, comma-separated `--rule` and `--exclude` flags. Exclusions take priority, including during `--fix`. Use `--format human|json|sarif`; `--json` aliases JSON. SARIF 2.1.0 includes warning IDs, 1-based regions, and fixable/fixed properties. Exit 0 requires no selected unfixed lints and no source errors.

- Put imports first, then constants, type definitions and store declarations, then functions and `impl` blocks. `fn main()` has no parameters and cannot be called. Declarations do not initialize the input store.
- Newlines or semicolons separate statements. A trailing semicolon and an empty block are valid in edition 2027. Comments start with `//`.
- Scalar types are `bool`, `i8`/`u8`, `i16`/`u16`, `i32`/`u32` and `i64`/`u64`. Types must match. Narrow integers use 32-bit words; a `+`, `-`, `*`, `<<`, unary `-` or `~` result is masked or sign-extended to its width before `/`, `%`, `>>`, `>>$`, a comparison, a cast, an index or a rotation count reads it. An untyped subexpression (`250 + 10`, `1 << k`, `len(s)`) is a 32-bit word and is not wrapped. Stores, updates and `let`/`local` initializers keep the 32-bit word; constrain run-time ranges with contracts or assertions. A wide scalar has low and high 32-bit store words and wraps modulo 2^64.
- `x += e`, `x -= e`, `x ^= e`, `x rotl= e` and `x rotr= e` are reversible updates. `e` must not read `x`. `x <=> y` exchanges storage. There is no ordinary destructive assignment.
- Shifts accept expressions such as `x << k`. Unsigned comparisons, shifts and division use `<`, `<=`, `>`, `>=`, `>>`, `/`, `%`; signed forms use `<$`, `<=$`, `>$`, `>=$`, `>>$`, `/$`, `%$`. Signed division truncates toward zero. A zero divisor or signed minimum divided by -1 stops with `SAssert`.
- `&&` and `||` evaluate both operands and return 0 or 1; they do not short-circuit. Comparisons do not chain. See the reference for precedence.
- In edition `"2027"`, use `expr as T` for explicit scalar conversion. Scalar aliases are valid targets. Casts bind after unary operators and before multiplication, and chain to the left. Narrow casts keep low bits; signed widening sign-extends, unsigned widening zero-extends, and `as bool` produces 0 or 1. Casts preserve secret taint and erase no stored state. They are not supported in contracts. Use `(wide >> 32) as u32` for the high word of a `u64`. See `ed2027/scalar_casts.rc`.
- Numbers may be decimal, hexadecimal or binary with `_` between digits. Character literals are ASCII byte values. Byte strings support escapes, constant indexing and `len`.

```recant
edition "2027"
const MSG = b"abc"
out: u32
fn main() {
  out += 'a'
  out += b"abc"[1]
  out += len(MSG)
}
// run: [0] -> [198]
```

Use `bytes ^= MSG` (also `+=` or `-=`) for element-wise updates to an equal-length `u8` or untyped array. Literal indices must be constant and in bounds. General scalar-array reads use `tmp ^= a[i]` or `tmp <=> a[i]`; arbitrary `out += a[i]` is not supported. Record-array fields support expressions such as `out += points[i].x`.

## Initialized composite locals

In edition `"2027"`, use `with { let p: Point = Point { x: input, y: 2 } } do { ... }` to copy values into a scoped struct. Tuples use `(a, b)`; fixed arrays use `[a, b]` or `[value; length]`. Literals can nest. Runtime and constant composites, including record-array elements, support copy initialization. Field names, types, arities, and lengths must match exactly. Later bindings can read earlier ones, but later setup statements and the body must preserve initializer dependencies. Do not reference the new local in its own initializer. Use `let secret` or `local secret` for secret values.

For an in-place transformation, use `local p: Point = initial { ... } delocal p = final`. Each end XORs the stated leaves against zero. Omit either initializer to require zero at that end. A mismatch stops with `SAssert`. Both forms reverse without runtime erasure. See [composite_locals.rc](ed2027/composite_locals.rc) for a complete example.

## Enum patterns

Edition 2027 accepts `if let State::Value(v) = state { out += v } else {}`. The alternative can be another `if let` or an ordinary `if`. A bare `_` is not an `if let` pattern. Both entry and exit check that the enum tag is valid. Neither branch can change the tag, directly or through calls.

Use `State::Idle | State::Done` for one body that handles several variants. OR-patterns cannot bind variables or contain `_` as an alternative. Each variant can occur only once in a match. All listed variants count toward exhaustiveness. `State::Value(_)` skips a tuple binding; tuple arity must still match. `State::Pair { a, .. }` binds only `a`; `..` must be last. Unknown and repeated fields are errors.

Both forms accept an indexed subject, such as `match states[i]` or `if let State::Value(v) = mesh.states[i + 1]`. The compiler exchanges the element into a zero local slot, runs the branch, and exchanges it back. The index must be in bounds. The body cannot change the index or access the matched array while the element is exchanged out, including through calls. A shared array borrow permits payload reads but no payload writes. Tags and indices must be public; payload fields can be secret.

See [pattern_matching.rc](ed2027/pattern_matching.rc) for these forms, `Self::Variant`, aliases, shared borrows and forward/inverse calls with zero erasure.

Use `retag state: State::Idle -> State::Active` for a zero-erasure variant transition in edition 2027. Both variants must belong to the target enum and must differ. The source tag and all payload words must pass the entry checks: every payload word is zero, even unused words, secret fields and the high half of a `u64`. The tag changes by XOR. Mirror checks protect the reverse direction. A wrong tag or dirty payload stops with `SAssert` without changing the state.

`retag` accepts globals, mutable enum parameters, nested fields, local enums, `self`, aliases, const-generic instances and indexed enum elements. Use `Self::From -> Self::To` inside an enum `impl`. Indexed transitions check bounds before access and preserve the original state on a failed word check. Tags and indices must be public. Shared borrows and writes to a matched tag or matched array are errors. A public tag with secret payload fields is allowed. Never target `state.tag`, `state.p0` or a selector after an indexed element.

Use `with { retag state: State::Idle -> State::Active } do { if let State::Active(v) = state { out += v } }` to restore `Idle` after the body. See [retag_fsm.rc](ed2027/retag_fsm.rc). Legacy code can still use `retag` as an identifier.

## Methods and compute, copy, uncompute

`cant` runs forward; `recant` runs the inverse, with the same arguments. The inverse reverses statement order, exchanges `+=`/`-=`, exchanges rotations and reverses nested calls. A method passes its receiver implicitly:

```recant
edition "2027"
struct Point { x: u32, y: u32 }
p: Point
delta: u32
out: u32

impl Point {
  fn add(&mut self, dx: &u32)
    ensures self.x == old(self.x) + dx
  { self.x += dx }
  fn sum(&self, dst: &mut u32) { dst += self.x + self.y }
  fn init(dst: &mut Point) { dst.x += 2 }
}

fn main() {
  cant Point::init(&mut p)
  cant p.add(&delta)
  cant p.sum(&mut out)
  recant p.add(&delta)
  recant Point::init(&mut p)
}
// run: [0, 3, 4, 0] -> [0, 3, 4, 9]
```

`&self` permits reads, `&mut self` permits writes, and bare `self` is an exclusive reference, not a move. Secret receivers use `secret &self`, `secret &mut self` or `secret self`. An associated function has no receiver: `Point::init` updates its argument; it does not return a value. Methods can have const parameters, contracts and attributes. Define an `impl` only for a struct or enum declared in that module, not an imported type or an alias.

Prefer `with { setup } [do] { body }` for automatic uncomputation. `do` is optional. `let` declares a fresh scratch value only inside the setup. The body can read setup values but cannot change storage the setup reads or writes. The setup must have no erasure, charge transitions or I/O horizons, including through calls.

```recant
edition "2027"
secret key: u32
secret out: u32
fn main() {
  with { let secret t: u32 = key; t rotl= 7 } {
    out ^= t
  }
}
// run: [1, 0, 0] -> [1, 128, 0]
```

## Borrows, charge and secrets

Use `src: &T` for shared reads and `dst: &mut T` for exclusive access. Shared arguments may alias each other. An exclusive argument must not overlap another argument or storage used globally by the callee, including nested calls (Law L2). This applies to record fields, arrays and receivers. A shared reference cannot be mutated, parked, burned or passed to an exclusive parameter. Bare parameters retain exclusive reference semantics.

The four charge states are Live, ParkedPeak, NullZero and Borrowed. A shared parameter is Borrowed during its call. A parked word keeps its value but cannot be accessed until the matching wake. `parkz` additionally requires zero. All paths must restore the correct charge state.

```recant
edition "2027"
x: u32
y: u32
z: u32
fn main() {
  park x
  y += 1
  parkz z
  wake x
  y += x
  wakez z
}
// run: [3, 4, 0] -> [3, 8, 0]
```

Law L8 propagates `secret` through fields, aliases, arrays, payloads, parameters and receivers. Use `type Key = secret u32` to retain secrecy at each use. Calls require matching secrecy on each leaf. Secret values cannot control branches, match tags or memory addresses, flow into public words, be burned or committed to output, or select rotation amounts. Division operands must be public. `declassify(e)` is an explicit release into public data; contracts may read secrets. Use masks instead of secret-dependent branches.

## Enums and reversible match

Enum tags start at zero. Payload bindings refer to storage, not copies. Cover each variant exactly once or end with `_`. Do not change the tag in an arm: the inverse must select that same arm. An invalid tag without a wildcard stops.

```recant
edition "2027"
enum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }
mode: Mode
out: u32
fn main() {
  match mode {
    Mode::Idle => {},
    Mode::Add(value) => { out += value },
    Mode::Pair { x, y } => { out += x + y },
  }
}
// run: [1, 5, 0, 0] -> [1, 5, 0, 5]
// run: [2, 3, 4, 0] -> [2, 3, 4, 7]
```

Use `mode.tag` for the tag and `Mode::Add` for its numeric constant. Secret payloads keep their secrecy; a secret tag cannot select an arm.

In edition 2027, add a guard to a runtime arm with `Mode::Add(v) if v > 10 => { ... }`, `Mode::Idle | Mode::Stop if flag => { ... }`, `0..=15 if flag => { ... }` or `_ if flag => { ... }`. Guards work for `match mode`, `match modes[i]`, scalar and range matches, and expression subjects such as `match a + b`. The guard is an `if` condition: it can read the payload names of its arm and array elements such as `tab[v]`, and it cannot read a secret. A false guard continues with the next arm. A guarded arm covers nothing: repeat its pattern in a later unguarded arm or end with an unguarded `_`.

```recant
edition "2027"
enum Mode { Idle, Add(u32) }
mode: Mode
limit: u32
out: u32
fn main() {
  match mode {
    Mode::Add(value) if value > limit => { out += 2 },
    Mode::Add(value) => { out += 1 },
    Mode::Idle => {},
  }
}
// run: [1, 5, 3, 0] -> [1, 5, 3, 2]
// run: [1, 2, 3, 0] -> [1, 2, 3, 1]
```

Do not change a value that a guard reads in the guarded arm or in a later arm of the same `match`; the compiler reports `R-WF-026`. In the example, no arm can write `value` or `limit`. Move such an update after the `match`.

## Arrays, const parameters and aliases

In edition 2027, scalar array elements are values in expressions: `out += a[i] * b[j]` and `dst[i] += a[i] + b[j]`. This includes shared parameters, struct fields, local arrays, matrices and 64-bit elements. The compiler loads each element into zero scratch words and uncomputes the reads after use. The update cannot write an array or index that its expression reads (Law L2). Nested indices such as `b[a[i]]` are supported. Indices must be public; secret elements retain their secrecy (Law L8). The direct `x ^= a[i]` form keeps its existing layout with no scratch words.

Array reads also work in assertions, local initializers, delocal expressions, loop bounds and both `if` and `fi`. Each condition treats every nonzero word as true. Without `fi`, neither branch may change any array or variable read by the entry condition, including through calls or swaps. With `fi`, the exit condition is read after the branch; its truth value must match the entry condition or execution stops with `SAssert`. Loop bodies must preserve their bound arrays and indices. Bounds and exit checks run in both directions. See [the scalar array expression example](ed2027/array_expr_reads.rc).

Declare a fixed table with `const K: [u32; 4] = [1, 2, 3, 4]` or `const PAD: [u8; 4] = [0x5A; 4]`. Array aliases, imported tables and associated tables such as `Self::SBOX` work. Use `len(K)` for its length. The length must be 1 through 1024 and must match the initializer. Every element must fit its type. A constant index folds to a typed value. A public runtime index uses a bounds-checked reversible binary tree and automatic uncomputation. Secret indices are refused. Do not write an index used by the same lookup or by a loop bound. Constants are immutable. Bulk `dst ^= K`, `dst += K` and `dst -= K` require a mutable destination of the same type and length. See [the runnable constant-array example](ed2027/const_arrays.rc).

Use nested fixed arrays such as `[[u32; 4]; 3]` for scalar matrices in edition 2027. Each axis must be positive; total memory must fit a 32-bit address. Index every axis for scalar operations. Each index has its own bounds check before address multiplication. Shapes must match exactly at calls and bulk constant updates. `len(mat)` gives the outer dimension; `len(mat[0])` gives the next dimension. Nested constant initializers must match every axis and contain at most 1024 scalar elements. See [the matrix example](ed2027/multi_dim_arrays.rc).

Use `a <=> b` in edition 2027 to swap whole fixed arrays with the same element type and exact shape. Scalar matrices, wide values, record arrays and enum arrays are supported. Whole-record swaps include every array field. Both operands must be mutable and disjoint, with secrecy matched leaf by leaf.

Use `dst += src`, `dst -= src` or `dst ^= src` for whole arrays and structs. The source must be a bare place of the same type and shape, and can use a shared borrow. The destination must be mutable. Each scalar leaf and array element is updated, with 64-bit carry and borrow preserved. Boolean leaves support only `^=`. Rotations, overlap, enums and any direct or transitive enum fields (including enum arrays) are refused. Secret sources require secret destination leaves; public sources may update secret leaves. Constant-array and byte-string updates retain their existing rules.

Globals, nested fields, locals, `self`, and const-generic functions and types all support these operations. Each operation covers at most 4096 physical leaf words; larger operations receive `TooDeep`. Zeroed scratch words and automatic uncomputation give zero erasure and no loop budget. See [bulk_composite_ops.rc](ed2027/bulk_composite_ops.rc) for forward and reverse vectors and `with` setup updates.

`[Point; N]` and `[Mode; N]` use Structure of Arrays (SoA): each scalar leaf, including enum tag and payload lanes, has its own array. Access `points[i].x`, or exchange a whole element with `point <=> points[i]`. For enum arrays, exchange into an enum variable, match it, then exchange back. Record elements can contain nested records and wide scalars, but not fixed-array fields. All element accesses are bounds checked.

```recant
edition "2027"
type Word = u32
struct Point { x: Word, y: Word }
type Points = [Point; 2]
points: Points
out: Word

#[budget(data <= N * 4 + 1, erased_bits <= 0)]
fn sum<const N: u32>(src: &[Point; N], dst: &mut Word) {
  for i in 0..N { dst += src[i].x }
}

fn main() {
  cant sum(&points, &mut out)
  recant sum::<2>(&points, &mut out)
}
// run: [0, 0, 0] m [3, 5, 0, 0] -> [0, 0, 0] m [3, 5, 0, 0] with fuel 16
```

`sum` infers `N` from the argument length; `::<2>` supplies it explicitly. Const parameters are `u32` values, resolved before execution. They work in `[u32; N * 2]`, `[Point; N + 1]`, `0..N - 1`, `cant f::<N / 2>(...)` and `#[budget(data <= N * 4)]`. Parenthesize shifts and comparisons in these positions, for example `::<(N >> 1)>`. Inference can bind a bare length `N`; it does not solve `N * 2`. Supply const arguments if needed. Constants use 32-bit modular arithmetic; lengths must still be positive and ranges valid.

`type Word = u32`, `type P = Point` and `type Points = [P; 2]` are aliases, not new types or conversions. `import "path.rc" as lib` exposes `lib::Word`, `lib::Point`, `lib::Mode::Add` and `cant lib::step(...)`. Without `as`, names are flat. Each module keeps its own import aliases, store and `main` private. A file that the root imports, or that modules import with an alias, is one module along all those paths, so its types are the same types along each path; `b::a::P` is not a path. An import with no alias inside a module gives that module its own copy of the file under the module's prefix, with other types. One file under two root aliases gives two types, and a module's import of that file uses the first root alias. Use [ed2027/qualified_aliases.rc](ed2027/qualified_aliases.rc) as a complete multi-file example; `recant.toml` provides named package dependencies.

## Scoped records, indexed calls and generic types

Use `local tmp: Point { ... } delocal tmp` for a zero record, or `let tmp: Point` inside a `with` setup. Restore every leaf before `delocal`; `with` uncomputes its setup automatically. Scalar locals still need `= expression`. Structs, enums, nested records, wide leaves, and fixed scalar-array fields are supported. Borrow an SoA element directly with `cant points[i].add(&delta)` or `cant Point::add(&mut points[i], &delta)`. `recant` reverses either form. Indices are public and bounds checked. Exclusive array receivers cannot overlap another argument. See [the runnable record example](ed2027/local_records_and_indexed_methods.rc).

Use `local buf: [u32; 4] { ... } delocal buf` or `let buf: [u32; 4]` for a scoped fixed array. All scalar element types, const lengths and expressions, `len(...)`, and array aliases work. The array starts at zero and must end at zero. The compiler checks all word lanes on entry and exit, in both directions, without erasure. Array-bearing records also support `local tmp: Self` inside an implementation. Array and record locals do not take `= expression`; zero lengths and local arrays of records are refused. Hidden local memory follows the declared arrays and is not a host state field. `secret` applies to local and let arrays and records. In a `with`, the body may read setup arrays and records but cannot modify them, including through calls. See [the runnable local array example](ed2027/local_arrays.rc).

With #1222, declare `struct Ring<const N: u32> { buf: [u32; N], head: u32 }`, then use `Ring<4>` or `type Ring4 = Ring<4>`. Enums accept the same parameters, including nested payload types such as `enum Choice<const N: u32> { Empty, Data(Ring<N>) }`. `impl<const N: u32> Ring<N>` supplies generic methods. A method can introduce further const parameters. Disjoint concrete blocks such as `impl Ring<2>` and `impl Ring<4>` can reuse a method name; overlapping definitions cannot. Implementations belong in the type's defining module. See [the runnable generic-type example](ed2027/const_generic_types.rc).

## Reuse the edition 2027 library

Use qualified imports such as `import "std/bits.rc" as bits` and `cant bits::gray_encode(&mut word)`. These resolve to the modules below in `examples/scoped/`, or to `RECANT_STDLIB` when set. [stdlib_showcase.rc](ed2027/stdlib_showcase.rc) is the complete consumer: run `recant test spec/lang/ed2027/stdlib_showcase.rc --engine both`. Its vectors test both directions. The CLI suite also compiles and executes generated C99 with UBSan and safe Rust bindings.

| Module | Use |
|---|---|
| [`std/bits.rc`](examples/scoped/bits.rc) | Gray encode/decode through `cant`/`recant`, bit reversal, population count, parity, ARX mixing and const-generic prefix XOR |
| [`std/vec.rc`](examples/scoped/vec.rc) | `Vec2`/`Vec3` arithmetic, `dot_acc`, `scale_acc<K>` into a disjoint vector, and `translate_all2<N>`/`translate_all3<N>` over SoA arrays |
| [`std/fixed.rc`](examples/scoped/fixed.rc) | Raw `Q16` add/subtract, absolute/clamp/half accumulators, and `PidState::step<KP, KI, KD>` |
| [`std/crypto.rc`](examples/scoped/crypto.rc) | Secret-safe RFC 8439 ChaCha quarter round, keyed Feistel rounds and 32-bit HalfSipHash round |
| [`std/ring.rc`](examples/scoped/ring.rc) | `Ring<N>` write/peek XOR and wrapping advance; Adler-32 and XOR block checksums |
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
| [`std/arena.rc`](examples/scoped/arena.rc) | `Arena<N>` bump allocation into run-time slices, `release` as `recant alloc` with zero erasure, and `free` and `reset` priced as burns |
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

`std/poly1305.rc` computes the RFC 8439 Poly1305 tag of `len` bytes of a little-endian `[u32; N]` message under a `secret` one-time key, `r` then `s` in eight words; the message bytes at and past `len` are read as zero. Numbers modulo 2^130 - 5 are five 26-bit limbs in 32-bit words, as in `recant_workloads::poly1305`, and each limb product is four 13-bit products, so every sum stays within 32 bits. There is no table, branch or index on a secret word. An accumulator step is not a bijection (`r` can be zero), and a secret word cannot be burned (R-SEC-003). Thus `poly1305_absorb` writes each accumulator into its own zero row of a history of `poly1305_history(N)` words, five for each 16-byte block, and `poly1305_tag` gives the tag from the last row. Put both in the setup of the `with` that releases the tag with `declassify`: the setup is then uncomputed, so the history costs memory and a second pass, but no erasure. `poly1305_mac` is that `with` for a secret tag. `poly1305_absorb` requires `len <= 4 * N` and a zero history, and stops with SAssert otherwise. `std/aead.rc` is AEAD_CHACHA20_POLY1305 (RFC 8439 section 2.8), with the one-time key from ChaCha20 block 0 and the text from blocks 1, 2 and so on. Its ChaCha20 state is four `std/crypto.rc` `ChaChaQuad` records, one for each column, so a column round is four secret quarter rounds and a diagonal round follows a rotation of rows 1 to 3. `chacha20_block` leaves the key stream in the records, and the caller uncomputes it. `aead_seal::<A, N>` XORs the ciphertext of a secret plaintext and the tag into zero public outputs, through one `declassify` each. `aead_open::<A, N>` releases one bit into a zero `ok`, 1 when the received tag matches, and decrypts into a zero secret plaintext masked with `ok`: on a mismatch the plaintext stays zero, and the run has the same steps. Both require `aad_len <= 4 * A`, `len <= 4 * N` and zero outputs (`ct` and `tag` for `aead_seal`, `pt` and `ok` for `aead_open`); both directions stop with SAssert otherwise. Every procedure of the two modules has a zero-erasure budget. The run lines of `std/poly1305.rc` check the section 2.5.2 vector and the eleven Appendix A.3 vectors. Those of `std/aead.rc` seal and open the section 2.8.2 and Appendix A.5 vectors, and open the A.5 text with one tag bit changed, which gives `ok = 0` and a zero plaintext. `const assert` lines check the one-time keys of sections 2.6.2 and 2.8.2 and of Appendix A.5 with a reference ChaCha20 `const fn`. Each A.5 run line takes about 630,000 of the one million PISA-T steps of `recant test`.

`std/x25519.rc` computes X25519 (RFC 7748 section 5) of a `secret` scalar and a public u-coordinate, each 32 little-endian bytes in eight `u32` words, bit-exact with `recant_workloads::x25519`. Its field, `std/x25519_field.rc`, holds a number modulo 2^255 - 19 as 22 secret digits of 12 bits in 32-bit words: each digit product and each column sum of 22 products fits 32 bits, so PISA-T computes a product in one `MAC`. A product, a square or a product by `a24` leaves digits of at most 4160, and `x25519_encode` reduces fully. The ladder clamps the scalar and swaps by a mask of two scalar bits; the inverse is `z2^(p - 2)` by the 254 squares and 11 products of the ref10 addition chain. No table, branch, index or shift amount reads a secret word. A ladder step is not a bijection, and a secret word cannot be burned (R-SEC-003), so `x25519_work` writes each ladder state and each row of the inversion chain into its own zero row of `X25519_WORK` (28380) words. PISA-T takes at most 32767 words of memory and frame together, so a state keeps only its four coordinates and the products inside a step are the setup of a `with`. Put `x25519_work` and `x25519_finish` in the setup of the `with` that releases the result with `declassify`; `x25519` is that `with` for a secret result. `x25519_work` requires a zero work and stops with SAssert at a nonzero row. Every procedure of the two modules has a zero-erasure budget. One scalar multiplication takes about 12 million R-MIR steps and 130 million PISA-T steps, more than `recant test` gives PISA-T, so the modules have no run lines: `crates/recant-cli/tests/cli/stdlib_x25519.rs` checks the RFC 7748 section 5.2 and 6.1 vectors through `recant run --steps`. A program that imports both modules has two `Fe` types and cannot pass one to the other (R-WF-020).

The 44 modules above include [the sorting showcase](ed2027/sort_showcase.rc). `std/sort.rc` provides ten zero-erasure procedures. `NET4` and `NET8` are constant tuple arrays with 5 and 19 comparators. Start the selected trace bits clear to sort; upper bits are preserved. Keep the trace with the result: `recant` restores the exact input order and clears those bits. Key-value sorting preserves pairs but does not promise stable order for equal keys. The three `cswap` procedures require `bit < 32`; both directions stop with SAssert otherwise. `is_sorted_u32::<N>` XORs sortedness into its output. `count_inversions_u32::<N>` adds the pairwise inversion count modulo `2^32`. Arrays require `N >= 1`; a single element is sorted and has no inversions. `median3_acc_u32` XORs the median into its destination and preserves all three inputs through Bennett uncomputation. Tests execute all ten procedures on MIR, PISA-T, C99 with UBSan, safe Rust and Python, including all 24 four-word permutations and all 256 binary eight-word vectors.

The [Galois showcase](ed2027/galois_showcase.rc) runs FIPS-197 Appendix B round 1 (`SubBytes`, `ShiftRows`, `MixColumns`), IEEE CRC-32 on `123456789`, and a Reed-Solomon syndrome step; `recant test --engine both` checks both forward execution and full reversal. `std/galois.rc` uses the AES polynomial `0x11B`; inverse maps zero to zero. Accumulator procedures XOR into their destination. In-place multiplication and Reed-Solomon steps require a nonzero multiplier and stop with SAssert otherwise, in both directions. AES state arrays use column-major order. `recant` applies the inverse AES transform or restores the previous CRC and syndrome. Every procedure has a zero-erasure budget. Compile-time functions generate the S-boxes and 16-entry CRC tables. `SBOX_WORDS` and `INV_SBOX_WORDS` hold four S-box bytes per word. The table AES procedures read these 64-word tables, and the CRC step its 16-entry tables, with runtime table selection, so their bytes must be public. Use the `_ct` AES procedures (`aes_sbox_acc_ct`, `aes_inv_sbox_acc_ct`, `aes_sub_byte_ct`, `aes_sub_bytes_ct`, `aes_shift_rows_ct`, `aes_mix_column_ct`, `aes_mix_columns_ct` and `gf256_xtime_acc_ct`) for secret bytes: they take `secret` parameters, and the S-box inverse is computed in GF((2^4)^2) with no table and no branch. The other field operations use algebra. CRC callers supply the initial value and final XOR.

Use `std/bignum.rc` for little-endian `[u32; N]` integers with `N >= 1`; four limbs hold a `u128`, and eight hold a `u256`. All procedures have zero-erasure budgets. Addition and subtraction wrap at `32*N` bits and XOR carry or borrow into the caller's flag. Use `add_limbs_wrap` when no flag is needed. Comparison, equality and zero predicates XOR their result into an output. `rotl1_limbs` rotates the whole integer; `recant` rotates right. Widening multiplication adds into a `2*N`-limb output and checks its size; `recant` subtracts the product.

For `mod_add_limbs`, both operands must be below a positive modulus. Invalid inputs stop with SAssert. `recant` performs modular subtraction. All local carry and reduction history returns to zero. The [big-integer showcase](ed2027/bignum_showcase.rc) has forward and reverse vectors. Four-engine tests include Curve25519's `2^255 - 19` prime, saturated carry chains, and maximal widening products. These procedures do not promise constant-time execution.

The [codec showcase](ed2027/codec_showcase.rc) runs a zero-erasure codec pipeline. ZigZag uses unsigned `u32` and `u64` containers for signed two's-complement bit patterns, including each signed minimum. Encoders and decoders XOR into outputs; start outputs at zero for the encoded or decoded value. `recant` restores the previous output. Morton encoding requires two 16-bit inputs; byte packing requires four values below 256. Invalid inputs stop with SAssert. Delta coding works in place with wrapping subtraction; `recant` restores the original series. Packet whitening uses four sweeps of adjacent Feistel pairs with addition, rotation and XOR. A one-word packet is unchanged. Whitening is reversible scrambling, not authenticated encryption.

`recant bindgen` supports file-relative imports, `std/` imports and named imports from `recant.toml`. It emits C99, C++20, Go, safe Rust, Python 3.10+, TypeScript or JavaScript bindings for the combined kernel. Recursion and I/O horizons are refused.

Add `--opt` to apply the verified R-MIR optimizer used by `recant run --opt` before host code is generated; the state layout and results are unchanged. Add `--consts` to also export evaluated top-level constants in source order: `bool`, 8- to 64-bit integer and `word` scalars, byte strings as `u8` arrays, unit-only enum values as their `u32` tag, and any nesting of multidimensional arrays, tuples and structs built from those. Payload enums, empty arrays and symbolic values are skipped. C uses `static const` with the `--name` prefix (`kernel_ROUNDS`), nested `[D0][D1]` arrays and anonymous structs (tuple fields `_0`, `_1`, ...); C++ uses `inline constexpr`, nested `std::array` and one generated struct per distinct struct or tuple shape in the namespace; Rust uses `pub const`, nested arrays, native tuples and one `Copy`/`Eq` struct per struct shape; Go uses exported `Kernel` + PascalCase names (`const KernelRounds uint32`, `var KernelSbox = [4]uint8{...}`) and inline struct types with exported fields (tuple fields `F0`, `F1`, ...); Python uses annotated `int`, `bool` and nested `tuple` values with one `NamedTuple` class per struct shape; TypeScript and JavaScript export numbers, `bigint` for 64-bit values, and arrays, tuples and objects frozen at every depth with exact `readonly` annotations in TypeScript. C and Rust bindgen still refuse kernels that declare an enum. A name that collides with a keyword or a generated symbol gains a `const_` prefix. Without `--consts` the output is unchanged.

Use `--lang ts` (`typescript`) or `--lang js` (`javascript`) for zero-dependency ES modules. With `--name kernel`, import `createKernelState`, `kernel_forward`, `kernel_backward`, `RecantStop` and `RecantError`. TypeScript adds record interfaces, `KernelState` and `RecantStopCode`; it uses erasable syntax without enums or constructor parameter properties. Run `.ts` files directly in Node.js 23.6+/24+, Deno or Bun; Node.js 22.6–23.5 needs `--experimental-strip-types`. Use `.mjs` for JavaScript ESM. State factories allocate independent records and arrays. Fields use `number` for 8/16/32-bit integers, `bigint` for 64-bit integers, and `boolean` for `bool`. Both entry points check plain records, exact array lengths and scalar ranges before execution. A stop throws `RecantError` and leaves state unchanged. Array shape errors raise `SMem`; invalid types, ranges, flag lengths or flag values raise `SCheck`. Flags must be integers in 0 through 2. Reserved names, prototype names and binding API collisions are refused before output. Source constants, constant functions and constant assertions do not become host declarations. Raw memory and 64-bit division remain unsupported. Use distinct prefixes for multiple kernels in one runner.

Use `--lang go` for a standalone file with no imports or external dependencies. With `--name kernel`, call `kernel.Forward(&state)` or `kernel.Backward(&state)` on a `kernel.State`. Check `status.Ok()` or compare with `kernel.StopOk`. `Stop` implements `error` and retains the R-MIR stop codes. Every stop leaves state unchanged; nil state and invalid `RecantFlags` return `StopSCheck`. Records and fixed arrays have valid zero values and support `==`. Native scalar fields retain width and signedness. Tuples and tagged enums use record storage. State includes `RecantSlots` and `RecantFlags`; execution uses local word arrays without heap allocation. Source record and field names capitalize the first letter. Go keywords, predeclared identifiers, binding API names, names starting with `recant_`, and capitalization collisions are refused. Package names use lowercase ASCII letters, digits and underscores and start with a letter; `init` and `main` are refused. The default is `recant`. Constants and constant functions do not appear in the API. Put separate generated kernels in separate Go packages. Run `go vet ./...` and `go test -race ./...` on the host module. Raw memory and 64-bit division remain unsupported; array bounds failures return `StopSAssert`.

Use `--lang cpp` or `--lang c++` for a standalone C++20 header. With `--name kernel`, call `kernel::forward(state)` and `kernel::backward(state)` on a `kernel::State`. Check the return value with `kernel::ok(status)` or compare it with `kernel::Stop`. These functions are `noexcept`; every stop leaves the state unchanged. The header uses only `<array>`, `<cstddef>` and `<cstdint>`, with no heap allocation, exceptions or RTTI. State and record aggregates have zero defaults and value equality. Arrays use `std::array`, signed fields use signed C++ integers, and boolean fields use `bool`. Tagged enum storage contains the tag and payload fields. Imported types and anonymous tuples receive valid, distinct host names. C++ keywords, reserved identifiers, C standard macros and binding API names are refused. Constants and constant functions do not appear in the header. Use different namespace prefixes to include multiple generated headers in one translation unit.

Use `recant bindgen kernel.rc --lang python --name kernel --out kernel.py` (`--lang py` is an alias). Import `KernelState`, `kernel_forward`, `kernel_backward`, `RecantError` and `RecantStop` from the module. State records use dataclasses, arrays use independent lists, and scalar fields use Python `bool` or signed/unsigned `int` values of the source width. Python keywords in field names gain a `_recant_` prefix, for example `from` becomes `_recant_from`. Record names that conflict with the state or error types gain a `_recant_type_` prefix. Enum records expose their tag and payload fields. A stop raises `RecantError` with its `stop` code and leaves the entire state unchanged. Arrays must retain their declared lengths; a length mismatch raises `SMem`. Constants and constant functions are compiled into the kernel and do not become state fields or public functions.

The [matrix showcase](ed2027/matrix_showcase.rc) combines a rectangular product, signed row shear and trace. Accumulators preserve inputs and subtract on inverse execution. Equal indices make row/column swaps no-ops; row shear requires distinct rows. Invalid indices stop with SAssert. Signed arithmetic wraps modulo 2^32 with exact inverse recovery.

Run [Wave 9 showcase](ed2027/stdlib_v2_showcase.rc) for the three new libraries. Wavelet coefficients stay interleaved; CDF 5/3 uses whole-sample symmetric extension. Rotation steps 0 through 7 mean 0, 15, 30, 45, 60, 75, 90 and -45 degrees. Coordinates are integers with Q16.16 shear coefficients; keep products in signed 32-bit range for geometric accuracy. Every operation has zero erasure and exact inverse recovery.

ChaCha20 XORs sixteen little-endian block words into the output; the API declares its key public. CRC needs initial and final XOR values of 0xFFFFFFFF and byte-valued input words. PRESENT needs nibbles below 16. Binary search needs a sorted prefix of at most 1024 words, returns the first match and leaves outputs unchanged on a miss. Extrema need a nonempty prefix and return first indices on ties. Pair sorting needs a false history flag; four-word sorting needs clear low six history bits. Keep the returned history for recant. The CLI suite checks both interpreters and compiled C99/UBSan and safe Rust bindings.

Wave 6 supports whole-record and array-element swaps, including `p <=> q`, `p <=> points[i]` and `a[i] <=> a[j]`. Bounds are checked in both directions. `len(a)` and `len(self.buf)` return fixed array lengths. An `impl` can define associated constants such as `const CAPACITY = N`; use `Ring::<4>::CAPACITY`, an alias, or `Self::CAPACITY` inside the implementation.

In Wave 7, `Self` names the owning struct or enum within an `impl`, including generic and concrete specializations. It works in shared, mutable and secret parameter types, arrays of records, local records and `let` records. Existing record-layout restrictions still apply. Use `Self::Variant` for enum patterns and tag values. Use `cant Self::method(...)` and `recant Self::method(...)`, with optional method const arguments `::<K>`. Type aliases support the same associated calls, including imported `lib::Alias::method`. Edition 2027 rejects `Self` outside an implementation; edition 2026 keeps the old variable spelling.

Import `std/slice.rc` for six zero-erasure array operations. `reverse` takes half-open `lo` and `hi` bounds; `reverse_all` covers the whole array. `rotate_left` takes a count from zero through the length; `recant` rotates right. `swap_ranges` requires in-bounds, disjoint regions and checks bounds without overflow. `prefix_sum` accepts zero through the length and uses wrapping addition. `xor_range` keeps its source array. Bounds are shared public `u32` references. Invalid bounds or overlap stop with `SAssert`; empty and singleton regions are valid. Fixed arrays still require positive lengths.

Run [self_and_slices.rc](ed2027/self_and_slices.rc) for the complete example, and [runtime_for_loops.rc](ed2027/runtime_for_loops.rc) for runtime and reversed iteration. The nine standard modules are `bits`, `crypto`, `fixed`, `ring`, `vec`, `slice`, `dsp`, `hash` and `search`.

All core methods have zero-erasure budgets. Use disjoint accumulators and retain inputs needed by the inverse. `Q16::half_acc` uses signed floor division by two; `abs_acc` wraps for `INT_MIN`. PID gains are shift counts. `step` takes mutable `err`, accumulates the genuine new-minus-previous error derivative, then swaps `err` with `prev_err`. The returned `err` is the displaced previous sample and must be kept for `recant`.

Use positive ring lengths and a head below the length. `peek_acc` uses XOR. Adler inputs are byte-valued words and state fields are residues below 65521; initialize `a=1, b=0` for the standard digest. Crypto functions are round primitives rather than complete security protocols. Secret keys use the array qualifier syntax `secret keys: &[u32; R]`; loop bounds and indices remain public.

## Conditions and loops

`if c { ... } else { ... } fi d` checks `c` at entry and `d` at exit. Omit `else` for an empty arm. Omit `fi d` when neither arm changes a word read by `c`. In a `with` setup, the compiler can save a changed condition in a branch token and clear it during uncomputation. Otherwise, state the exit assertion explicitly.

`for i in lo..hi` excludes `hi`; `lo..=hi` includes it. Public unsigned 32-bit runtime expressions are supported. Empty or descending runtime ranges do no work; equal inclusive bounds run once. Constant bounds retain `lo < hi` or `lo <= hi`. The body cannot write `i` or storage read by either bound, including through calls. `(lo..hi).rev()` and `(lo..=hi).rev()` reverse iteration; `recant` reverses the chosen order. A `from a { body } loop { repeat } until c` loop instead checks an entry condition and an exit condition; `loop { repeat }` is optional. Use counted loops when a static budget needs a known bound.

```recant
edition "2027"
x: u32
acc: u32
fn main() {
  for i in 0..4 { acc += x }
}
// run: [3, 0, 0] -> [3, 12, 0] with budget 3
```

## Run lines and I/O horizons

A run line is `// run: START -> RESULT [with fuel N] [with budget N] [with horizon]`. Stores list declared scalar words, then compiler scratch slots. Struct fields follow declaration order; `u64`/`i64` use low then high words. Locals, loop indices, array operations and branch tokens can add slots; do not omit them. Arrays use the separate `m [words]` memory suffix, in their lowered layout. `recant check` diagnostics and `recant run` help confirm the store size.

Fuel defaults to 4 and bounds call depth. The loop budget defaults to 0 and bounds loop backedges in `main`; called loops use the callee's fuel. RESULT is a store or `stop REASON`. Input uses `in [words]`, output uses `out [words]`. Mark an expected irreversible boundary with `with horizon`.

Either side can be a named store instead: `// run: { p.x = 3, p.y = -5, wide = 0x100000001, arr[1] = 7 } -> { p.x = 8, p.y = -5, wide = 0x100000002, arr[1] = 7 }`. Each `PATH = VALUE` names one declared scalar, as `--set` does (`x`, `p.x`, `t.1`, `arr[1]`, `grid[1][2]`, `pts[0].y`). Values are checked against the declared type. Every word you do not name, including scratch slots and array memory, is 0; `{}` is the all-zero store. Give each path once. Named and flat sides can mix, and `in`, `out`, `stop REASON`, `with fuel N`, `with budget N` and `with horizon` work as on flat lines. When a named vector fails, `recant test` prints both stores decoded, for example `{ x: 8, p: { x: 8, y: -5 } }`.

```recant
edition "2027"
word: u32
fn main() {
  in_exch word
  word += 1
  out_commit word
}
// run: [0] in [7] -> [8] out [8] with horizon
```

`in_exch` consumes a 32-bit word into a zero target (`SNull` if nonzero, `SIn` if input is empty). `in_end x` sets `x ^= 1` when no input word is left, else `x ^= 0`, and takes no word; PISA-T refuses it. `out_commit` appends a public word and retains its value. All three stop at `SHorizon` when reversed. `burn x` erases a public word at an energy cost and also stops when reversed. In edition 2027, `burn r` of a global or `&mut` parameter record, record array or array burns each leaf word in declaration order, and its static erased bits are the leaf words times 32. A record that holds an enum, a local record or local array, and a `&` place are refused. None can be undone in a `with` setup.

## Contracts and energy budgets

Put `requires` and `ensures` between a function header and its opening brace. They are pure conditions, erased before execution. `old(x)` and `old(a[i])` refer to entry values in postconditions; a contract on a parameterized function names only parameters and constants. Use `recant check --prove` or `recant test --prove`: checking syntax alone does not prove a contract. The prover checks satisfiable preconditions and executes the body, including callees, rather than assuming callee contracts. Loop `invariant` and `decreases` clauses permit unbounded proofs for supported loops; otherwise proofs use run-line fuel and budgets.

Place `#[budget(erased_bits <= 0, data <= N * 4)]` before `fn` to bound static event counts at each specialization. Classes are `data`, `erased_bits`, `fanouts`, `parks`, `memory`, `control` and `io` (`in_exch`, `in_end` and `out_commit`). Limits are compile-time expressions. `recant cost kernel.rc --json` reports counts; an unbounded cost is `R-NRG-002`, an exceeded limit `R-NRG-003`.

`#[deny(thermodynamic_loss)]` rejects measured Tier B runs against the selected CMOS/energy parameter set (`R-NRG-004`); Tier A and `depends` pass. `recant check` uses the run lines or the all-zero store. This is a model-dependent run check, not a universal physical efficiency proof.

## Common mistakes

| Mistake | Rule or failure | Correction |
|---|---|---|
| `x += x * y` | R-WF-004: update reads its target | Compute into a distinct word. |
| Mutating `&T` or `&self` | Shared borrow is read-only | Use `&mut T` or `&mut self` and an exclusive caller argument. |
| `cant p.add(&p.x)` with `&mut self` | Receiver aliases an argument | Pass disjoint storage, or compute from the field inside the method. |
| `cant f(&mut x, &x)` | L2 borrow conflict | Keep mutable and shared footprints disjoint. |
| `impl` on an imported type or alias | Only a local struct or enum can own methods | Define methods in the type's module. |
| A second `cant` meant to undo a call | Repeats forward work | Use `recant` with the same arguments. |
| Omitted `fi` after changing the condition outside a supported `with` setup | R-WF-026 | Supply the correct exit assertion. |
| Changing an enum tag in its match arm | Inverse cannot select the same arm | Keep the tag unchanged. |
| Changing a value read by a match guard, in that arm or a later arm | Inverse cannot select the same arm (`R-WF-026`) | Keep guard inputs unchanged in the `match`. |
| `let` outside a `with` setup | R-SYN-001 | Use `local ... { ... } delocal ...`, or a `with` setup. |
| Changing setup storage in a `with` body | R-WF-028 | Read it and change a distinct output. |
| `out += a[i]` in a legacy edition | R-WF-024 | Use edition 2027 for expression reads, or read and uncompute with `tmp ^= a[i]`. |
| Inferring `N` only from `[T; N * 2]` | Missing const argument | Supply `::<N>` explicitly. |
| `const K = runtime_word + 1` | R-WF-017 | Use literals, constants or bound const parameters. |
| Branching on a secret or copying it to public output | R-SEC-001/R-SEC-004 | Use masks; explicitly declassify only intended output. |
| `ensures x = 1` | R-WF-022: contract has an effect | Write `ensures x == 1`. |
| Leaving a word parked at return | Charge-state error | Wake it in the same mode. |
| Omitting the loop index from a run store | Store length mismatch | Include every declared and scratch word. |

Edition "2027" scalar match patterns accept integer and character literals, negative signed literals, scalar limits, named constants and associated constants. Use | for alternatives, lo..hi for an exclusive upper bound, and lo..=hi for an inclusive upper bound. Endpoints must fit the scrutinee type; typed constants must have that exact type. Empty ranges, overlapping alternatives and arms after _ are errors. A match needs _ unless its intervals cover the whole type domain. An exhaustive match without _ traps with SAssert on an invalid runtime word, in either direction.

Scalar subjects can be places or indexed array elements, including struct fields and multiple dimensions. Each array axis has a bounds check. Arms must preserve the subject and its array and indices (L2); secret subjects and secret indices are refused (L8). Each arm lowers to a symmetric reversible condition with no erasure. Scalar patterns require edition "2027"; enum patterns and if let retain their existing rules. See [scalar_match.rc](ed2027/scalar_match.rc).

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
locals, receiver fields, tuple fields, and indexed array elements. A place can
chain index and field steps in any order, such as `rows[0].0[1] += 2` or
`ps[0].arr[1][2] = 4`. In a chained place, a `[` on a new line starts a new
statement. Each operator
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

A typed array constant also accepts an earlier or imported byte-string or array
constant, as a whole value, as a row, as a repeated row or as a row read by
index: `const K: [u8; 3] = S`, `const B: [u32; 2] = lib::ROW`,
`const MAT: [[u32; 2]; N] = [ROW; N]`, `const MIX: [[u8; 2]; 2] = [S, [1, 2]]`
and `const R: [u32; 2] = M[0]`. The element type, each length and the number of
dimensions must be the same; the total stays at 1 through 1024 scalars. A
different shape, a different element type or an index out of bounds is an
R-WF-017 error.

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

An array, tuple or record literal can be the left operand of a binary operator
in a `const` value without parentheses: `const EQ: bool = [1, 2] == [1, 2]`,
`(1, 2) != (1, 3)` and `Point { x: 1, y: 2 } == Point { x: 1, y: 2 }`. This
also applies to array elements, tuple members, record fields, `const assert`
and `const fn` bodies, and the comparisons chain with `&&` and `||`. A record
operand that starts with a shorthand field needs a comma after that field:
`One { x, } == One { x: 4 }`. A record literal that stands alone keeps
`One { x }`. The index of a byte string, `b"hi"[0]`, must also start on the
line of the literal in edition 2027: a `[` on the next line starts a new
value. Edition 2026 is not changed.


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
## Constant enum values

Edition "2027" lets a declared enum be a constant type: top-level `const`,
`const fn` parameters and results, `let` and `let mut` locals, struct fields,
tuple elements, and arrays such as `[Option; 4]`. Secret payload fields are
refused in constant contexts.

Write `Color::Red`, `Option::Some(42)`, `Op::Add { a: 3, b: 4 }`, or
`Op::Add { a, b }`. Use `lib::Option::Some(1)` for an imported enum and
`Self::Some(v)` inside an `impl`. Do not write `Option::None(1)`, a bare
`Option::Some`, an enum struct literal `Option { tag: 1 }`, or `..base` on a
variant. A value has no fields: `opt.tag` and `opt.p0` are errors in constant
code. Use `match` to read a payload.

Compare with `==` and `!=` only, and only two values of one enum. Never
compare an enum value with an integer. A bare unit variant such as
`Color::Red` is still the tag word in a `u32` context
(`const T: u32 = Color::Red`, `state.tag == Color::Red`) and is an enum value
where the type is `Color`.

In edition `"2027"` constant code, also use `==` and `!=` on two structs of
one type, two tuples, two arrays of one length and element type (inline
literals included, on either side in `const assert` and `const fn`; in a
top-level `const` initializer, put the named constant first or parenthesize a
leading aggregate literal), and two byte strings. Do not order or do
arithmetic on these values, and do not compare them with a scalar.

In a `const fn`, `match` statements and `match` values accept
`Option::None`, `Color::Red | Color::Blue`, `Option::Some(v)`,
`Pair::Both(a, _)`, `Op::Add { a, b }`, `Op::Add { a, .. }`, `Op::Add { .. }`,
and `_`. Cover every variant or end with `_`. Do not match a variant twice,
put an arm after `_`, bind names in an OR-pattern, or reuse a local name for
a payload binding. Bindings are immutable copies with the payload type.

Add a guard to an arm with `Option::Some(v) if v > 10 => v`, `0..=255 if x % 2
== 0 => 1`, or `_ if flag => 0`. The guard is a `const if` condition and can
read the payload names of its arm. A false guard continues with the next arm.
A guarded arm covers nothing: repeat its pattern in a later arm, and make the
unguarded arms exhaustive. The reversible `match` statement has the same guard
syntax (Enums and reversible match).

Use `if let Option::Some(v) = opt { v + 1 } else { 0 }` to test one pattern,
as a statement or as a value. Use `while let Step::Next(n) = step(cur) { cur =
n }` to loop until the value does not match. Both accept enum and scalar
`match` patterns, such as `Packet::Data { len, .. }`, `1..=3`, and `1 | 2`.
Chain with `else if let` or `else if`. Payload names exist in the matched
block only. A value `if let` requires `else` with the same type in both
branches. Do not use a bare `_` pattern. `break`, `continue`, and `return`
work in a `while let` body.

Define `impl Option { const fn some(v: u32) -> Self { Self::Some(v) } }` for
constructors and `const fn unwrap_or(self, d: u32) -> u32` for methods. Call
them as `Option::some(5).unwrap_or(0)` or `opt.unwrap_or(0)`. A `mut self`
receiver changes a copy.

Initialize a runtime enum local with a constant:
`local opt: Option = Option::Some(42) { ... } delocal opt = Option::Some(42)`.
`make_opt(7)`, a named constant, and a runtime place of exactly the same enum
type (`with { let e: Mode = mode } do { ... }`) are also valid. A local cannot
have the name of an open local of any kind (`R-WF-007`). The `delocal` value must
equal the value the local holds at exit, or the run stops with `SAssert`.
The C and Rust bindings need each locally declared enum to be borrowed by a
function parameter. All constant enum work is removed before R-MIR and host
bindings. See [const_fn_enums.rc](ed2027/const_fn_enums.rc).

## Constant records and tuples

In edition 2027, use typed constant struct and tuple literals for fixed data.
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
Use two or more tuple elements; `(expr)` is a parenthesized expression.
Nested fields may use earlier constants, constant functions, and scalar array
initializers. Record and tuple arrays support literals, repeats, and bounded
comprehensions, with at most 1024 total scalar leaves before expansion.
Read fields and positions with `P.x`, `T.0`, and `PTS[i].x`; `len(PTS)` is constant.
Whole-value `+=`, `-=`, and `^=` require matching record or tuple types. Records
with boolean leaves permit only `^=`. Enum fields use variant values; see
Constant enum values.
Imports and associated constants preserve these rules. Constant values do not
appear in bindgen State fields. Use `ed2027/const_records.rc` as the execution,
formatter, documentation, and language-server reference.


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

## Expression matches

Edition "2027" accepts `match <expression> { ... }` for scalar expressions. Use a trailing `_` unless patterns cover the exact type domain. Patterns must not overlap, and typed constants must match the subject type. Arms must preserve every variable, array and index read by the expression, including writes through `&mut` calls. Secret control is rejected. Array bounds and partial operations stop with `SAssert`; temporary values are uncomputed with no burns. Plain enum places and indexed enum elements keep their payload patterns; general expressions cannot use payload patterns. See [expr_match_showcase.rc](ed2027/expr_match_showcase.rc).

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

`recant run --named` prints the run line, then one `name = value` line per
declared global in source order, for example `p = { x: 3, y: -4 }`,
`t = (1, -4)`, `grid = [[1, 2], [3, 4]]`, or `(no globals)`. With `--json`,
the report adds `named`, an object with JSON numbers, booleans, arrays, and
objects (tuples are arrays); it is null when the run stops. With `--trace`,
the named lines follow the trace.

## Scriptable time-travel debugging

Use `recant debug FILE.rc --commands "step 2; bt; back 2; print; status" --json`
for NDJSON: an initial `event: start` record and one record per command.
Each command record contains `command`, `ok`, `output` or `error`, and live
`vars`, `memory`, numeric `parks`, active `backtrace`, cursor `step`, retained
`total_steps`, full `executed_steps`, `phase`, and `truncated`. A runtime stop
is inspectable (`stop` gives its code) and can be rewound. Session exit is 0;
invalid CLI flags return 2. Command errors preserve state and set `ok: false`.

The CLI accepts the same store, input, backward, fuel, budget, and optimization
options as traced MIR execution. `--max-events N` defaults to 100000 and must
be positive. Execution finishes before navigation starts; a truncated trace
contains only the prefix and never claims that its last cursor completed the
program. Source mapping is unavailable with `--opt`.

`step/s`, `back/b`, `next/n`, and `rnext/rn` accept a positive count, default 1.
`next` and `rnext` step over nested calls. `finish` leaves the active frame;
`rfinish` rewinds past its entry. `continue/c` and `rcontinue/rc` move at least
one step and stop on a breakpoint or watch. `goto STEP` and `restart` ignore
breakpoints and restore recorded state, including memory and park flags.
`until LHS OP RHS` and `runtil LHS OP RHS` move at least one step forward or
backward until the condition holds (`hit` is `until COND` or `runtil COND`), a
breakpoint or watch stops them, or the trace ends.
Rewind does not repeat input or output. Empty stdin lines repeat the last
navigation command, `until` and `runtil` included, except finish/rfinish.
Scripts split on semicolons/newlines.

`break LINE|PROC [if LHS OP RHS]`, `breaks`, and `delete ID` manage numbered
breakpoints. A condition compares a scalar path (`p.x`, `pts[0].y`), lowered
word, or `m[ADDR]` with `==`, `!=`, `<`, `<=`, `>`, `>=` against a literal that
fits its type, `true`/`false`, or another scalar; it is checked after each
event in either direction. The literal can be on
either side (`3 < x`), but not on both. A bool path alone is a condition
(`flag`, `cfg.ok`). `!`, `&&`, `||`, and `( )` combine conditions in that
precedence, in `break if`, `watch if`, `until`, and `runtil`:
`until !(x == 1 && !flag) || mv == Mode::B`. `&&` and `||` stop at the first
operand that decides the result. Line
breaks match executed events after their changes in either direction. Procedure
breaks match forward entry; reverse traversal stops at either boundary of that
frame. `watch VAR|STRUCT|m[ADDR]|PATH [if LHS OP RHS]`, `watches`, and
`unwatch TARGET` manage watches;
a conditional watch stops only when its target changes and the condition holds
on the resulting state, and watching a target again replaces its condition;
struct prefixes match flattened fields, paths match every word under them
(memory elements and 64-bit halves), and watches also detect park changes.
`state [PATH]` and `print PATH` decode declared globals and paths by type;
`--named` adds the decoded globals to each status and JSON record (`named`).
`print/p [VAR]`, `mem [ADDR [LEN]]`, `bt/backtrace`, `list/l [RADIUS]`, `where`,
and `status/info` inspect state and source. `help/?` lists commands; `quit/q`
ends the session. Verbs ignore case. See the language README for cursor and
call-site rules.

`print/x|u|d|b TARGET` (`p/x|u|d|b`) shows one integer path, lowered word, or
`m[ADDR]` as hex, unsigned, signed, or binary. Binary uses a `0b` prefix and
the declared width: 8, 16, 32, or 64 digits. A parked variable gets the same
` park=peak` or ` park=NullZero` suffix that `print` gives; `m[ADDR]` has none.

`display TARGET` and `display/x|u|d|b TARGET` add a numbered auto-display.
Without a format, `TARGET` resolves as `print TARGET` does, and `m[ADDR]` shows
one memory word. The target is evaluated one time first; an error adds nothing.
Each status, and thus each navigation command, then ends with a `displays:`
block that has one `  ID: VALUE` entry for each enabled display. `displays`
lists them, `undisplay ID` removes one, and `disable display|d ID` and
`enable display|d ID` turn one off or on (a disabled display stays listed as
`[disabled]`). IDs count from 1 and are not used again. When a display exists,
each JSON record has `displays`: a list of `id`, `target`, `format` (`null`,
`"x"`, `"u"`, `"d"`, or `"b"`), `enabled`, and `value` (`null` when disabled).
The key is absent when there are no displays. These commands do not move the
cursor and do not repeat on an empty line.

Sub-keywords ignore case too: `IF` in `break` and `watch`, and `BREAK`, `B`,
`WATCH`, `W`, `DISPLAY`, and `D` in `disable` and `enable`.

Associated `const fn` functions belong to a struct defined in the same module.
Use `const fn new(x: u32) -> Self { Self { x: x } }` inside its `impl`.
Use first parameter `self` for a value receiver or `mut self` for a mutable
local copy. The caller's value stays unchanged. Do not use reference receivers
or `self` in free constant functions. A function without `self` must use
`Type::function(...)`, not dot syntax. Receiver methods also accept
`Type::method(value, ...)`. Const parameters, generic owner types, imports,
`Self` literals and destructuring, and chained calls follow the normal constant
type checks. Keep module declarations before `impl` blocks and runtime functions.
Use `const assert` to check results. The formatter and LSP retain these functions
as source items; MIR and all host bindings erase them.
