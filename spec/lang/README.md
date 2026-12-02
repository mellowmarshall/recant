# Recant language reference, v0 slice 1

This directory is the reference for the Recant surface syntax (issue #110, part of #8). Slice 1 covers exactly the constructs that the core semantics (`spec/core/core.bend`, v0d) defines. Each construct maps to one core form, so the meaning of a program is the meaning core.bend gives to its core term, and every law of `spec/core/LAWS.bend` applies to it. The [derived forms](#derived-forms) (`local`, `for`, `~`, the signed comparisons `<$`, `<=$`, `>$`, `>=$` and the arithmetic shift `>>$`, parameterized procedures, named fixed-length `array`s, compile-time `const` words, and named scalar-field `struct`s) are written as core forms when the program is read, so the same holds for them.

| File | Role |
|---|---|
| `grammar.ebnf` | The grammar. It is the one authored source of the syntax: the recognizer runs tables generated from it. |
| `README.md` | This reference: meaning, core mapping, well-formedness and PISA-T lowering of each construct. |
| `examples/*.rc` | Example programs: at least one for each construct, and the example programs of core.bend. |

The recognizer is `crates/recant-syntax` (see [Recognizer](#recognizer)).

## Program structure

```
x0 x1                  // the variables of the store, in order

procedure p            // a procedure: a name and a body
  x0 += x1;
  if x0 == 12 then x1 += 1 else x1 ^= 2 fi x0 == 12

procedure main         // the program
  call p;
  x0 <=> x1
```

A program is zero or more `import "path.rc"` directives, then a list of top-level declarations (`const` words, `struct` type definitions, `struct` variables, fixed-length `array`s, and scalar variables), then one or more procedures (`program` in the grammar).

- **Imports.** `import "rel/path.rc"` loads a relative `.rc` file from the importing file's directory (transitively, with cycle detection and diamond deduplication by canonical path; `crates/recant-syntax/src/imports.rs`). An imported file exports its `const` words, `struct` type definitions, and non-`main` `procedure`s (along with any `#[deny(thermodynamic_loss)]` attributes on reachable procedures); its own `procedure main` and top-level store variables, struct variables, and arrays stay private so standalone stdlib files can be imported without altering the caller's store. Imported files may also be pure declaration libraries with no procedures. Reachable imported procedures are read in lexical isolation from the importer's store variables, and their contract clauses are checked (`R-WF-021`–`R-WF-024`); `recant check --prove` proves only the root file's contracts (executing called imported bodies directly without assuming their contracts; check a library file directly to prove its own contracts). Unreachable imported procedures are pruned before body reading so callers do not pay dead local slots, while duplicate procedure names across imported modules and the root file are still rejected (`R-WF-001`). Front-end diagnostics (`R-LEX`, `R-SYN`, `R-WF`) inside imported files report the imported file path and `line:column` anchored to the root `import` directive; downstream R-MIR park-flag diagnostics (`R-CHG`) anchor to the root `import` directive. Parsing source containing `import` requires a file path (`recant_syntax::parse_file`); invalid, unreadable, non-relative, cyclic, or over-limit imports report `R-WF-025` (`import`).

- **Variables, structs, constants and arrays.** The bare names before the first `procedure` are the scalar variables of the store, in order; each `struct Type var` expands in place to its fields `var__f1`, `var__f2`, ... in field declaration order, so the i-th store word is core variable `i` (`EVar{i}`, and the `x` of `SUpd{op, x, e}`). Every variable is a 32-bit word. Compile-time word constants `const NAME = VALUE` and `struct Type { f1, f2, ... }` type definitions take no store words. Fixed-length word arrays `array name[N]` (`N >= 1`) may appear alongside scalar and struct declarations; they are a [derived form](#derived-forms) laid out contiguously in core data memory `m[base .. base + N]` in declaration order. A declaration has no initial value: the start store is the input of the run, as in core.bend, where `exec` takes the state.
- **Procedures.** `procedure name body`, or with scalar, struct, and array parameters `procedure name(p1, struct Type s, array a[N], ...)` (a [derived form](#derived-forms)). Between the header and the body come the procedure's [contract](#contracts) clauses, `requires e` and `ensures e`, if any. Before `procedure` may come its [attributes](#attributes). The body is one or more statements separated by `;`. It ends where the next `procedure` starts, or at the end of the file.
- **`main`.** The procedure named `main` is the program: its body is the `Stmt` that runs. Every other procedure is an entry of the core procedure table `Procs`, in declaration order: the i-th procedure that is not `main` is core procedure `i` (`SCall{i}`). `main` is not in the table, so `call main` is an error.
- **Sequences.** A body `s1; s2; ...; sn` is the core term `SSeq{s1, SSeq{s2, ... sn}}` (nested to the right; one statement is the statement itself). Law L1 does not depend on how a sequence is grouped.

## Lexical rules

The lexical productions of `grammar.ebnf` read characters; the syntactic productions read tokens.

- **Layout.** Spaces, tabs, line feeds and carriage returns separate tokens. A comment starts with `//` and runs to the end of the line. There are no block comments.
- **Longest token.** At each point the lexer takes the longest token that matches: a terminal of the grammar, an identifier, a number or a string literal. So `rotl=` is one token, `x0<=>x1` is `x0`, `<=>`, `x1`, and `iffy` is an identifier.
- **Identifiers.** A letter or `_`, then letters, digits and `_` (ASCII only; case matters). A keyword is not an identifier.
- **Keywords.** `import`, `const`, `struct`, `array`, `procedure`, `skip`, `if`, `then`, `else`, `fi`, `call`, `uncall`, `from`, `do`, `loop`, `until`, `m`, `park`, `parkz`, `wake`, `wakez`, `burn`, `local`, `delocal`, `for`, `to`, `rof`, `requires`, `ensures`, `old`. The word parts of `rotl=` and `rotr=` are not keywords: `rotl` alone is an identifier. But by the longest-token rule `rotl==` is `rotl=` then `=`, so `x ^= rotl==1` (with a variable `rotl`) is an error at `rotl=`; write `rotl == 1`. For the same reason `local rotl= 1` is an error at `rotl=`; write `local rotl = 1`, with the space.
- **Symbols.** `+=`, `-=`, `^=`, `rotl=`, `rotr=`, `<=>`, `==`, `=`, `<`, `<$`, `<=$`, `>$`, `>=$`, `<<`, `>>`, `>>$`, `+`, `-`, `*`, `&`, `|`, `^`, `!`, `~`, `(`, `)`, `[`, `]`, `{`, `}`, `.`, `,`, `;`, `#`.
- **Signed symbols.** The `$` of a signed operator is part of its token, and no symbol ends in a letter: `a<s` is `a < s` (with a variable `s`), never a signed `<`, and `a >= b` has no token `>=` (an error at `>`); write `a >=$ b`.
- (The keyword and symbol lists are checked against the terminals of `grammar.ebnf` by `tests/readme.rs`.)
- **Lines.** A line ends at a line feed, a carriage return and line feed, or a lone carriage return (for the positions in diagnostics).
- **Numbers.** Decimal (`12`) or hexadecimal (`0xff`, `0XFF`; digits in either case). A number is a 32-bit word (core `Word(32n)`, written `lit(v)`), so its value must be below 2^32. A number that runs into a letter, a digit or `_` (`12ab`, `0x`, `0xfg`) is a bad literal. There are no negative literals: write `x -= 1`, not `x += -1`.
- **String literals.** Double-quoted single-line text `"..."` (no line feed, carriage return, or embedded `"`), used for `import "path.rc"`. An unclosed `"` starts no token (`R-LEX-001`).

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
| `burn x` | The priced erasure `x := 0`, a horizon (R-BURN): its inverse stops with `SHorizon` (R-HORIZON), so a program reverses up to its last burn. | `SBurn{x}` | `x` declared | `BURN x` |
| `if c then t else f fi d` | The entry condition `c` picks a branch; after it the exit assertion `d` must be true after `t` and false after `f`, else the run stops with `SAssert` (R-IF, R-IF-EXIT). | `SIf{c, t, f, d}` | every variable of `c` and `d` declared; `t`, `f` well-formed | paired branches: a `BNZ` on `c` (computed into a zero temporary) and, at the join, a `CBNZ` come-from on `d`, so the backward run takes the same branch. The exact sequence belongs to the backend (#30) |
| `call p` | Run procedure `p` (R-CALL). | `SCall{i}`, `i` the index of `p` | `p` is a procedure other than `main` (`lt(i, np)`) | the `SWAPBR r31` calling convention (ISA README, R-CALL) |
| `uncall p` | Run the inverse of `p` (R-UNCALL): `inv` of its body. | `SUncall{i}` | as `call` | statically inverted code of `p` (ISA README: uncall in v0) |
| `from a do b loop r until c` | The entry assertion `a` must be true on entry and false on each return to the top, else `SAssert`; `b` runs; if `c` is then true the loop ends, else `r` runs and the loop returns to the top (R-LOOP, R-LOOP-ENTRY). | `SLoop{a, b, r, c}` | every variable of `a` and `c` declared; `b`, `r` well-formed | one layout: the top is a come-from `CBNZ` on `!a` (computed into a zero temporary): control falls through on entry, when `a` is true, and arrives by a jump on a return, when `a` is false; after `b`, a `BNZ` on `!c` jumps to `r`, which ends with the jump back to the top. The backward run enters at `c` and leaves at `a`. The exact sequence belongs to the backend (#30) |

Field correspondence: in `if c then t else f fi d` and `from a do b loop r until c` the letters are the field names of `SIf{c, t, f, d}` and `SLoop{a, b, r, c}` in core.bend, in the same order.

**Inverses.** The inverse of a program is core.bend's `inv` of its term (R-INV): `+=` and `-=` swap, `rotl=` and `rotr=` swap, `^=` is its own inverse, `<=>` undoes itself (`inv(swap(x, y))` is the same three exclusive-ors grouped the other way), a body runs in reverse order, `if c then t else f fi d` becomes `if d then inv(t) else inv(f) fi c`, `call` and `uncall` swap, and `from a do b loop r until c` becomes `from c do inv(b) loop inv(r) until a`. Slice 1 has no syntax that writes an inverse; `uncall` runs one. `examples/chacha_quarter_round_inverse.rc` is the inverse of the quarter round written out by hand.

**Fuel.** Fuel and the iteration budget are parameters of core.bend's `exec`, not of the language. Hardware has no fuel. Recursion is allowed (`examples/fibonacci.rc`).

## Derived forms

A derived form has no core form of its own: the reader writes it as core statements, so the tree holds core forms only, and the check, the printer (which prints the core statements), the lowerings to core.bend and R-MIR, and the inverse see nothing new (`crates/recant-syntax/src/scoped.rs`). `~e` and the signed forms are in [Expressions](#expressions).

**Slots.** A local is a 32-bit word of the store of its own, a *slot*. The slots come after the declared variables, one for each `local`, each `for`, and each indexed array update `a[e] op= rhs` (named `_arr`, `_arr_1`, ...) of the program, in source order; a run line's store has them too, and they are zero at the start and the end of a run. A slot is named by its local's name, or, when a declared variable, declared array, parameter, or an earlier slot has that name, by the name with the first free suffix `_1`, `_2`, ... Inside its scope a local's name means its slot; outside its scope the name is not declared (`R-WF-003`), even where a slot has it. Other procedures cannot name a slot, so a call in the scope does not change it.

**Zero checks and bounds checks.** `zero(x)` is `if 1 then skip else skip fi x == 0`, and `bounds(e, N)` is `if 1 then skip else skip fi e < N`. Each stops with `SAssert` when its predicate is false (R-IF-EXIT), and so does its inverse, `if cond then skip else skip fi 1` (R-IF: the else arm must make `1` false). Wrapping an operation in `bounds(e, N); ...; bounds(e, N)` ensures an out-of-bounds index stops with `SAssert` before touching data memory in both directions.

| Syntax | Meaning | Core statements | Well-formed when |
|---|---|---|---|
| `if c then t [else f] fi [d]` | Ergonomic conditional (#1053): omitting `else f` defaults to `else skip`; omitting the exit assertion `d` reuses `c` (`fi c`) with zero extra ancillae when neither branch modifies any variable read by `c` (`crates/recant-syntax/src/if_exit.rs`). | `SIf{c, t, f_or_skip, d_or_c}` | Same as `if c then t else f fi d`; when `d` is omitted, no variable or struct field read by `c` may be written directly or transitively (through `call`/`uncall`) by `t` or `f` (`R-WF-026`) |
| `local x = e do b delocal x = d` | A scoped ancilla: `x` starts at `e`, `b` runs, and `x` must end at `d`, then is zero again (Janus `local` / `delocal`). | `zero(x); x ^= e; b; x ^= d; zero(x)` | `x` new in its scope: no declared variable, declared array, procedure parameter, or enclosing local has its name (`R-WF-007`); the `delocal` names `x` (`R-WF-008`); `e` cannot read `x` (`R-WF-003`) and `d` cannot either (`R-WF-004`) |
| `for i = lo to hi do b rof` | A counted loop: `b` runs for `i = lo, lo + 1, ..., hi`, `hi - lo + 1` times. `lo` and `hi` are numbers or `const` words. | `local i = lo do from i == lo do b loop i += 1 until i == hi delocal i = hi` | `lo <= hi` (`R-WF-010`); `lo` and `hi` valid constants (`R-WF-017`); `i` new in its scope (`R-WF-007`); no statement of `b` writes `i`: no update, swap, memory/array target access, park, wake, burn, or call passing `i` to a written parameter (`R-WF-009`) |
| `const NAME = VALUE` | A compile-time 32-bit word constant usable in expressions, `for` bounds, `array` sizes, shift amounts, and later `const` definitions (`crates/recant-syntax/src/structs.rs`). Takes no store word. | Inlined directly as its core `ELit{lit(v)}` literal or constant bound/length | `NAME` unique and distinct from variables, arrays, structs, and procedures (`R-WF-001`); `VALUE` is a 32-bit literal or earlier `const` (`R-WF-017`); never written, indexed, field-accessed, or passed as a procedure argument (`R-WF-017`, `R-WF-016`, `R-WF-020`); not shadowed by parameters or locals (`R-WF-007`) |
| `struct Type { f1, struct Sub s, array a[N], ... }` with `struct Type v`, `v.s.f`, and `v.a[e]` | A named record whose fields may be 32-bit scalar words, nested `struct` records, or fixed-length 32-bit word `array`s (`crates/recant-syntax/src/structs.rs`, #1058). Top-level `struct Type v` recursively expands in declaration order to core scalar store words (`v__f`, `v__s__f`, ...) and contiguous core data-memory slices (`v__a`, `v__s__a`, ...); dotted field paths work in updates, swaps, array statements, `park`/`wake`/`burn`, expressions, contracts (`v.a[e]`, `old(v.a[e])`), and `call`/`uncall` arguments (passing whole structs, nested sub-structs, array fields, or scalar fields). | Leaf scalar fields lower to core store variables (`v__f`, `v__s__f`, ...); leaf array fields lower to contiguous bounds-checked core data-memory slices (`m[base .. base + N]`, suffixed on collision); `struct Type p` parameters specialize per call site by substituting all leaf scalar words, leaf array slices, and nested sub-structs | Non-empty unique field names (`R-WF-001`); `Type` and nested field struct types defined prior to use (no recursive struct types, `R-WF-018`) and distinct from consts, variables, arrays, structs, and procedures (`R-WF-001`); array field lengths `>= 1` with combined array memory `< 2^32` (`R-WF-014`) and no raw `m[e]` (`R-WF-015`); every path segment names a field of its struct (`R-WF-019`); structs and arrays cannot be used where scalars are expected, and non-structs cannot use `.f` (`R-WF-020`, `R-WF-016`); L2 strict disjoint aliasing expands every struct/sub-struct to its leaf scalar and array footprint, rejecting overlapping arguments or aliasing with callee-referenced globals (`R-WF-012`) |
| `array a[N]` with `x <=> a[e]`, `x ^= a[e]`, `a[e] op= rhs` | Fixed-length 32-bit word array (`N` a number or `const` word) laid out contiguously at `m[base .. base + N]` in declaration order (`crates/recant-syntax/src/arrays.rs`), with reversible bounds assertions. | `x <=> a[e]`: `bounds(e, N); x <=> m[base + e]; bounds(e, N)`; `x ^= a[e]`: `bounds(e, N); x ^= m[base + e]; bounds(e, N)`; `a[e] op= rhs`: `bounds(e, N); zero(t); t <=> m[base + e]; t op= rhs; t <=> m[base + e]; zero(t); bounds(e, N)` on a fresh temp slot `t` (for `base = 0`, `m[base + e]` is `m[e]`) | `N >= 1` and combined declared array lengths fit in `2^32 - 1` (`R-WF-014`); array names distinct from declared variables, consts, structs, and other arrays (`R-WF-001`); no raw `m[e]` in a program declaring any `array` (`R-WF-015`); `a` is an in-scope array and `x`, `e`, `rhs` are scalars (`R-WF-016`, `R-WF-003`); `x` does not occur in `e` (`R-WF-004`) |
| `procedure p(p1, struct T s, array a[N], ...) b` with `call p(a1, ...)` / `uncall p(a1, ...)` | A parameterized reversible procedure over scalar, struct, and/or fixed-length array parameters, specialized per unique `(p, a1..ak)` tuple into a core 0-arg procedure (`crates/recant-syntax/src/params.rs`). | Specialized 0-arg `procedure p__a1_..._ak` with scalar parameters renamed to their argument slots/variables/fields, struct parameters expanded field-wise to the argument struct's concrete words, and array parameters lowered to their concrete `(base, N)` slices; `call` / `uncall` lowers to `SCall` / `SUncall` of that specialization | Parameters distinct (`R-WF-001`), array parameter lengths `>= 1` (`R-WF-014`), struct parameter types defined (`R-WF-018`), and not shadowing declared globals, arrays, consts, or structs (`R-WF-007`); `main` takes no parameters and calls match parameter arity (`R-WF-011`), scalar/struct/array kind (`R-WF-016`, `R-WF-020`), and array length (`R-WF-014`); arguments are in-scope mutable locations (`R-WF-003`, `R-WF-017`) with pairwise disjoint footprints and disjoint from declared variables, arrays, and struct fields referenced directly or transitively by the callee (L2 strict disjoint aliasing, `R-WF-012`); no recursion involving parameterized procedures (`R-WF-013`) |

There is no `;` before `delocal` or `rof`, as there is none before `fi` or `until`: a body ends at its closing keyword (Diagnostics, Recovery).

**Inverses.** The inverse is core.bend's `inv` of the core statements. `inv(local x = e do b delocal x = d)` is `local x = d do inv(b) delocal x = e`, and the inverse of `for i = lo to hi do b rof` runs `inv(b)` for `i = hi, hi - 1, ..., lo` (`from i == hi do inv(b) loop i -= 1 until i == lo`). `uncall` of a procedure with locals runs them so (`examples/scoped/arx_hash.rc`, `examples/scoped/nested_locals.rc`).

**Loops and fuel.** A `for` is a core loop: it returns to its top `hi - lo` times, so a run needs that iteration budget in `main` and that fuel in a called procedure (Fuel).

**Known limit.** A slot belongs to its site, not to a call: a recursive call that reaches a `local` or a `for` whose slot is not zero (its outer activation is in the scope) stops with `SAssert`.

## Contracts

A procedure may state a contract (#33 slices 1 to 3, issues #916, #946 and #957): any number of `requires e` and `ensures e` clauses between its header and its body. The clauses are proved, never run.

```
procedure step(x, y)
  requires y == 0           // a condition on the entry state
  ensures y == old(x) + 1   // a condition on the exit state; old(x) is x at entry
  ensures x == old(x)
  y += x + 1
```

- **Meaning.** For every entry state whose slots (those of the procedure and of the procedures it calls) are zero and whose words satisfy every `requires` clause, the run of the procedure (as `main`) ends, stopping for no reason (no failed assertion, no `SFuel`, no park or memory stop), and its exit state satisfies every `ensures` clause. A clause is an expression (core.bend `eval`) and holds when its word is not zero, as an `if` condition does. The signed forms (`<$`, `<=$`, `>$`, `>=$`, `>>$`) read in a clause as in a statement, as their core operators, so the prover sees core operators only (`pid_struct.rc` states its integrator bound as `!(s.integ >$ INTEG_MAX)`). A procedure with a loop is proved for a stated fuel and iteration budget, as its run lines state theirs.
- **Words.** A clause reads the procedure's interface only: its scalar parameters, the fields `s.f` of its struct parameters, the declared variables and struct fields, and `const` words. The contract of a procedure with parameters reads only its parameter words and `const` words: L2 checks a call's arguments against the words the body reads, not the contract, so a call could pass a declared word that only the contract reads, and the proof of the template would not see the alias. In an `ensures` clause, `old(x)` is the word of `x` at entry, and `x` alone its word at exit. In either clause, `m[e]` is data-memory word `e` of the clause's state; a `requires` clause presumes the memory has that word, and an `ensures` clause must show it. `a[e]` is element `e` of the array `a` (a declared array, or an array parameter) on the clause's state, the data-memory word `base + e` of `a`, defined only for `e` below the length of `a`: a `requires` clause presumes `e` in range, and an `ensures` clause must show it, so a postcondition cannot read past its array into the next one, nor leave out a run whose bounds check stops. `old(a[e])` is that element at entry, with `e` read at entry too (`old(a[k])` after `k += 1` is the element at the old `k`). `old(x)`, `m[e]` and `a[e]` are expressions of contracts only; a statement moves an element with `x <=> a[e]` or `x ^= a[e]`.
- **Erasure.** The reader checks the clauses and then erases them: the tree has no trace of them, so a program's core terms, R-MIR, PISA-T, energy counts (`energy.lock`) and run lines are those of the same program written without them, and the printer writes it without them. `recant_syntax::contracts::parse` gives a program with its contracts.
- **Proof.** recant-smt's `spec` certificate (`crates/recant-smt/src/spec_cert.rs`) runs core.bend's `exec` on the procedure's core terms in `QF_BV` (`QF_ABV` with a data memory of a stated number of words) and asks Z3 two questions: the premises (the `requires` clauses, the zero slots, the `requires` clauses' memory reads in range) must be `sat`, or the claim would hold vacuously; the premises with the claim negated must be `unsat`. An `ensures` clause's memory reads in range are part of the claim, so a postcondition cannot leave out a run that fails. A procedure without parameters is proved in its program; a parameterized procedure is proved once, on its template (`crates/recant-syntax/src/contracts_template.rs`: a fresh store word for each scalar parameter and each field of a struct parameter, a stand-in struct for each struct parameter, and a fresh region of data memory for each array parameter, past every declared array and every earlier region, so no two arrays of the template share a word), and L2 disjoint aliasing makes each call site a renaming of it. A call with arguments in the template is specialized as the compiler specializes it (a `call` and an `uncall` with the same arguments name one specialized procedure), and the proof runs the callee's body: a callee's contract is never assumed, so its `requires` clauses need no proof at the call and its `ensures` clauses give the caller nothing. L2 refuses a call that passes a word or array the callee reads directly or through any procedure it calls, and a call that passes one word or array twice, so no helper can alias a parameter and no two array parameters share a word. The premises presume zero exactly the slots of the procedures the subject runs (a caller's slots, open around the call, are free). Array statements, the template's own and its callees', are lowered as the compiler lowers them, bounds checks included, and proved against a free data memory of a stated number of words, which must hold every array of the subject; a program with an array has no raw `m[e]` (`R-WF-015`), so no statement reaches past the regions.

| Clause | Well-formed when |
|---|---|
| `requires e`, `ensures e` | `e` is a condition, not a statement: no update `x op= e`, swap `x <=> y` or `x = e` (`R-WF-022`); every name in `e` is a parameter, a declared variable, struct or `const`, not a local of the body nor undeclared, and in the contract of a procedure with parameters a parameter or a `const` (`R-WF-021`); a struct is read field by field and an array not at all (`R-WF-020`, `R-WF-019`, `R-WF-016`); `a[e]` names an array (`R-WF-016`), in the contract of a procedure with parameters an array parameter (`R-WF-021`); `old(x)` and `old(a[e])` only in an `ensures` clause and not of a `const` (`R-WF-023`); no `m[e]` in a program that declares an `array` (`R-WF-015`) |
| a statement | no `old(x)` (`R-WF-023`) and no `m[e]` or `a[e]` read as a value (`R-WF-024`) in its expressions |

The examples `examples/scoped/popcount.rc`, `fir.rc`, `chacha_qr_proc.rc` (the RFC 8439 quarter round, stated in full) and `pid_struct.rc` (Q15 output range and integrator clamp) carry contracts that `crates/recant-smt/tests/certs/spec.rs` proves. The Stdlib v0 kernels carry contracts on procedures that call helpers, which `crates/recant-smt/tests/certs/spec_calls.rs` proves: `bitonic8.rc` (from `h == 0`: the lanes end in signed ascending order and `h` holds 24 bits; lane sum or XOR preservation is not stated, since live Z3 does not decide either through the 24 exchanges within 300 s), `q16_sat.rc` (`q16_add` and `q16_sub`: the exact signed overflow flag, saturation toward the sign of `a`, the wrapped result otherwise; `q16_mul`: a 0 or 1 flag, saturation toward the sign of `a ^ b`, and the low half of `a * b + ROUND` otherwise; inputs kept) and `iir_biquad_q14.rc` (with i16 coefficients and inputs, `y` gains an i16 and the filter and inputs are kept). Contract words are 32 bits, so the exact 64-bit Q16.16 and Q14 values are not stated; `crates/recant-cli/tests/cli/stdlib.rs` checks them bit for bit. The array kernels carry contracts on array elements, which `crates/recant-smt/tests/certs/spec_arrays.rs` proves: `fir_array.rc` (from `tap < 4`: `y` gains the dot product of `x` and `h`, `out` gains `x[tap]`, and `tap`, `x` and `h` are kept) and `array_mix_proc.rc` (`mix`, a template over the array parameters `dst` and `src`: `key` and `src` are kept, and each `dst[i]` ends as its entry word plus `(src[i] ^ key) + i`, rotated left by 3). The Stdlib v0 kernels of #976 carry contracts that `recant check --prove` proves with live Z3, and whose clauses `tests/syntax/contracts.rs` checks on every stated run against a Rust reference: `crc32_byte.rc` (`crc32_byte`: the bitwise update is the table-driven Sarwate one, with the table written by its linear basis; `count` gains 1 and `byte` is kept), `siphash_round.rc` (`sip_round`: each entry word is a function of the exit words alone, the inverse round written out, so the round is a bijection), `fft_bfly_q15.rc` (`main`, in its supported domain: every output is a Q15 word, `b` or `w` zero gives `(a + 1) >>$ 1` on both outputs, and the inputs are kept) and `ekf_1d_q16.rc` (`kf_estimate`: a zero innovation keeps the prediction, and the estimate lies between the prediction and the measurement; `kf_variance`: the variance moves toward its fixed point 3612 and never past it, and stays in the domain; both keep their inputs).

## Attributes

A procedure may be put under `#[deny(thermodynamic_loss)]` (#52, #1015), written before its `procedure`:

```
#[deny(thermodynamic_loss)]
procedure main
  a += b
```

- **Meaning.** The procedure must not lose energy against CMOS: `recant analyze` and `recant check` refuse a measured run in which it is Tier B at PISA-T, its highest multiplier M over every eta, E_cell and D of the parameter set below 1 (`crates/recant-cli/src/analyze.rs`, the tier rule). Tier A and `depends` pass: a procedure that pays for some eta of the set is not refused. The refusal is `R-NRG-004` thermodynamic-loss; it names the procedure, its M range, its breakeven eta* band, the parameter set, and the source lines of its erasures and of its most costly steps (`crates/recant-cli/src/analyze_deny.rs`). `recant check` judges each of the program's `// run:` lines (or the all-zero store when it has none) under the default set or `--params`; `recant analyze` judges its one run, and `--deny-thermodynamic-loss` puts every procedure under the attribute, a lifted function's too.
- **Names.** `deny` and `thermodynamic_loss` are not keywords. Any other attribute is `R-SYN-001`, with the one the reader knows.
- **Erasure.** As a contract clause is, the attribute is read and then erased: the core terms, R-MIR, PISA-T, energy counts and run lines are those of the program written without it, and the printer writes it without it. `recant_syntax::contracts::parse` names the procedures under it (`Contracted::denied`). `examples/scoped/signed.rc` puts its `main` under it.

## Expressions

Expressions are core `Exp` and are read-only (R-EXP). There are exactly the core operators, and the derived forms `~`, `<$`, `<=$`, `>$`, `>=$` and `>>$`, which the reader writes as core operators (`crates/recant-syntax/src/signed.rs`), so the check, the printer, the lowerings, PISA-T and the contract prover see core operators only. `old(x)`, `m[e]` and `a[e]` are expressions of [contracts](#contracts) only. A word is true when it is not zero; `!`, `==`, `<` and the signed comparisons give 1 or 0.

**Precedence**, loosest first: `==` `<` `<$` `<=$` `>$` `>=$` · `|` · `^` · `&` · `<<` `>>` `>>$` · `+` `-` · `*` · `!` `~`

(This line is checked against the expression levels of `grammar.ebnf` by `tests/readme.rs`.)

| Syntax | Core form | Meaning |
|---|---|---|
| `12`, `0xff` | `ELit{lit(v)}` | a 32-bit literal |
| `x` | `EVar{i}` | the variable with index `i` |
| `( e )` | `e` | grouping |
| `!e` | `ENot{e}` | logical not: 1 if `e` is 0, else 0 |
| `~e` | `EXor{e, ELit{lit(4294967295)}}` | bitwise complement, a derived form: `e ^ 0xFFFFFFFF` |
| `e1 * e2` | `EMul{e1, e2}` | the low 32 bits of the product (R-MUL) |
| `e1 + e2`, `e1 - e2` | `EAdd`, `ESub` | modular sum and difference |
| `e << k`, `e >> k` | `EShl{e, k}`, `EShr{e, k}` | shift by the constant `k`, a number or `const` word (R-SHIFT); `>>` is logical; `k` ≥ 32 gives 0 |
| `e >>$ k` | `ESub{EShr{EXor{e, ELit{lit(2147483648)}}, j}, ELit{lit(2147483648 >> j)}}`, `j = min(k, 31)` | arithmetic (sign-filling) right shift by the constant `k`, a derived form: `((e ^ 0x80000000) >> j) - (0x80000000 >> j)`, which is floor(e / 2^j) for the signed word `e`; `k` ≥ 31 gives the sign fill, 0 or 0xFFFFFFFF |
| `e1 & e2` | `EAnd` | bitwise and |
| `e1 ^ e2` | `EXor` | bitwise exclusive or |
| `e1 \| e2` | `EOr` | bitwise or |
| `e1 == e2`, `e1 < e2` | `EEq`, `ELt` | equality and **unsigned** less-than |
| `e1 <$ e2`, `e1 >$ e2` | `ELt{EXor{e1, s}, EXor{e2, s}}`, `ELt{EXor{e2, s}, EXor{e1, s}}`, `s = ELit{lit(2147483648)}` | **signed** (two's complement) less-than and greater-than, derived forms: the sign bit flipped maps the signed order onto the unsigned one; a literal operand is biased when read (`x >$ 5` is `2147483653 < x ^ 2147483648`) |
| `e1 <=$ e2`, `e1 >=$ e2` | `ENot{e2 <$ e1}`, `ENot{e1 <$ e2}` | **signed** less-or-equal and greater-or-equal, derived forms |

The binary operators other than `==` and `<` group to the left: `a - b - c` is `ESub{ESub{a, b}, c}` and `x >> 3 << 3` is `EShl{EShr{x, 3n}, 3n}`. A comparison does not chain: `a == b == c` is a syntax error; write `(a == b) == c`. The right operand of a shift (`>>$` too) is a number, not an expression. There is no unsigned `>`, `<=` or `>=`, no `!=`, unary minus or division: core has none of them, and slice 1 derives only the signed comparisons (write `y < x` for `x > y`, `!(y < x)` for `x <= y`, and `!(x == y)` for `x != y`).

## Diagnostics

Every diagnostic is an error with a stable code (`R-SYN-001`), a short name (`syntax`), a message and a span: the byte offsets `start..end` of the token found, of the name, or of a point (the end of the input is the point just after the last token; `no-main` is the point at the start of the file). The line and column are those of the span's start; columns count characters, from 1. The codes, their meanings and their core rules are listed in [DIAGNOSTICS.md](DIAGNOSTICS.md), which `scripts/generate/all.sh` writes from the one table of codes in the recognizer (`CODES` in `crates/recant-syntax/src/diag.rs`).

- **Renderings.** For people, `LINE:COLUMN: CODE NAME: MESSAGE` (the binary puts `FILE:` in front). As JSON, an object `{"code", "name", "severity", "message", "span": {"start", "end"}, "line", "column", "expected", "hint", "laws"}`, where `severity` is `"error"` and `expected` lists, for a syntax error, every terminal (quoted) or token class that could come where it was found, sorted; it is empty for the other codes. `hint` is the code's fix hint and `laws` the built-in laws that list the code ([laws.json](laws.json), from `crates/recant-syntax/src/laws.rs`). `recant-syntax --json` writes one line per file, `{"file": FILE, "diagnostics": [...]}`.
- **Syntax errors.** A syntax error names every terminal or token class that could come at the furthest point the parse of the broken construct reached, and the token found there.
- **Recovery.** The parse does not stop at a syntax error; it reports every independent error in one pass:
  - a statement that does not parse is skipped to the next statement boundary (`;`, `else`, `fi`, `loop`, `until`, `delocal`, `rof`) outside the `if ... fi`, `from ... until`, `local ... delocal` and `for ... rof` blocks it is in, including the blocks it opened before the error; when the error expected the closing `fi` or `until` of the block it is in, that terminal is taken as missing, so the rest of the procedure is still read;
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

Each example states its results in `// run: START -> RESULT` lines (a store is `[w0, w1, ...]`, the variables in order, optionally followed by `m [m0, m1, ...]`, its data memory; the examples that use the memory, park and burn are in `examples/memory/`, and those of the derived forms, whose stores end with their slots, in `examples/scoped/`) (with `with fuel N` or `with budget N` when the run needs more than core.bend's defaults, fuel 4 and budget 0, and `with horizon` when the run passes a `burn`). Those lines are the one place the results are written. `tests/bend.rs` runs each one in Bend 2 with core.bend's `exec` on the example's lowered terms, and checks the result and that the inverse run after it gives back the start (or, `with horizon`, stops with `SHorizon`). For the core.bend examples, the results are the ones core.bend states.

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
| `rec_in_loop.rc` | a recursive call inside a loop: the loop, the call and the saved link in one procedure; a nested loop entry that stops with `SAssert` |
| `scoped/popcount.rc` | `for`: a bit kernel, the population count by 32 rotations; a run that stops with `SFuel` and one whose slot is not zero (`SAssert`) |
| `scoped/fir.rc` | `local` inside `for`: a four-tap FIR filter over the data memory, the index as address and weight |
| `scoped/arx_hash.rc` | `for` in a called procedure and its inverse by `uncall` (Bennett's compute, copy, uncompute); `~` |
| `scoped/nested_locals.rc` | nested `local`s and their inverse by `uncall`; a slot that is not zero on entry (`SAssert`) |
| `scoped/chacha_qr_proc.rc` | parameterized `procedure qr(a, b, c, d)` called on two disjoint 4-tuples and uncalled (RFC 8439 section 2.1.1) |
| `scoped/param_swap_rot.rc` | nested parameterized procedures with `local`, `for`, `~`, `<=>`, passing an in-scope `local` as an argument, and `uncall` |
| `scoped/fir_array.rc` | named fixed-length arrays `array x[4]` and `array h[4]`: 4-tap FIR dot product over `for i = 0 to 3` with `^= a[i]` and an out-of-bounds `SAssert` run |
| `scoped/array_mix_proc.rc` | parameterized procedure over two disjoint `array` parameters using `a[i] +=`, `a[i] rotl=`, `t <=> a[i]`, `local`/`delocal`, `call`/`uncall`, and an out-of-bounds `SAssert` run |
| `scoped/crc32_byte.rc` | IEEE 802.3 CRC-32 (`#44` Stdlib v0) using `const` words in expressions/`for`/`array`, `struct Crc32 { reg, count }`, and a `struct`-parameterized in-place reversible byte-update procedure matching `recant-workloads` |
| `scoped/pid_struct.rc` | discrete fixed-point Q16.16/Q15 PID controller (`#44` Stdlib v0) in the signed 32-bit domain (`>$`, `>>$`) over two disjoint structs (`PidGains`, `PidState`), in closed loop with Baseline A's plant for 32 samples (`meas[i + 1] +=`), `const` shift/rounding/saturation/clamping/count words, reversible Q15 output saturation and integrator anti-windup clamping, struct field updates/swaps/`park`/`wake`, and `array` traces matching `recant-workloads` (Baseline A's whole closed loop among its runs) |
| `scoped/signed.rc` | the signed derived forms `<$`, `<=$`, `>$`, `>=$` and `>>$` on the two's-complement corners, and a 16-bit sign extension `a << 16 >>$ 16` |
| `scoped/siphash_round.rc` | HalfSipHash 32-bit ARX round and one-block compression (not a finalized digest; `#44` Stdlib v0) over `struct SipState { v0, v1, v2, v3 }` with `const` rotation/IV words, disjoint struct-field scalar helper calls, and Bennett compute/copy/`uncall` |
| `scoped/q16_import.rc` | multi-file `import "q16_sat.rc"` (#1023): reuses imported `struct Sat`, `q16_mul` (with transitive `mulhi_s`), and `q16_add` while keeping `q16_sat.rc`'s own test store and `main` private, with hygienic root variable names `a` and `b` and a Z3-provable contract on `main` |
| `scoped/clamp_if.rc` | ergonomic `if` (#1053): reversible signed upper-clamp and conditional shift using optional `else`, optional `fi` (with struct-field-precise call invariance), and both omitted together, with zero extra ancillae and Z3-provable contracts |
| `scoped/frame_struct.rc` | nested `struct` and `array` fields inside `struct`s (#1058): packet frame (`Header` with `array tag[2]` nested inside `Frame` with `array payload[4]`), sub-struct and array-field parameter passing, contiguous memory layout, and Z3-provable contracts |
| `linear_layer.rc` | a linear layer: only `^=`, constant `rotl=` and `<<` (the Serpent cipher's linear transformation), the exclusive-or swap, and a constant `^=` before a `rotl=` of the same word; the input of the linear-region pass (`crates/recant-opt`) |

Three files of `examples/memory` are written to stop with `SParked`, and the park-flag check (Diagnostics) refuses each before a run: `park_cross.rc` with `R-CHG-003` (`wake-mode`), `park_stops.rc` with `R-CHG-001` (`parked-access`) and `R-CHG-008` (`end-parked`), and `parked_bounds.rc` with `R-CHG-005` (`join-flags`). Their run lines are checked through the libraries, not `recant run`: in Bend by `tests/bend.rs`, on the R-MIR interpreter (crates/recant-mir), by recant-backend's `tests/memory` (the emulator against the interpreter, both ways) and by the `lower` certificates (crates/recant-smt).

`chacha_quarter_round.rc` writes the twelve steps as one sequence; core.bend groups them in four `qstep` calls, so its term is grouped differently but runs the same.

## Open design points

The owner did not decide these points. The choices below follow Janus and the spelling that `spec/core/README.md` already uses; the owner can change any of them.

1. **Surface spelling.** Janus forms (`if ... then ... else ... fi`, `from ... do ... loop ... until`, `call`/`uncall`, `<=>`, `procedure`), because `spec/core/README.md` already writes the core in them. #3 sketches a brace form (`if x > 0 { ... } fi y > 0`) and Rust-like `fn`; slice 1 does not use it.
2. **Declarations.** Janus-style bare names before the first procedure, with no keyword, no type and no initial value. The start store is the run's input.
3. **The program.** The procedure named `main`; it is not in the procedure table and cannot be called. The other procedures are numbered in declaration order.
4. **Separators.** `;` separates statements (as the core README writes `a; b`); a trailing `;` is a syntax error. Janus juxtaposes statements without a separator.
5. **No optional parts.** `else` and the `loop` part are required (write `skip`); Janus lets a program leave them out. There is no auto-asserted `if` without `fi` (#3 §3.4).
6. **Precedence.** Rust-like: `&` binds tighter than `^`, `^` tighter than `|`, and all three tighter than `==` and `<`, which do not chain. C puts `==` above `&`.
7. **Operator spellings.** `!` for core's logical not (Janus), `rotl=`/`rotr=` for the rotations (core README) rather than #3's `rotl(x, k)` intrinsic. `rotl` and `rotr` are not reserved words (so `rotl==` needs a space, see Lexical rules).
8. **Shift amounts.** A number literal below 2^32 (core allows any `Nat`; every amount from 32 on gives 0).
9. **Literals.** Decimal and hexadecimal only; no binary, no digit separators, no negative literals, no character literals.
10. **Names.** ASCII identifiers. Variables and procedures have separate name spaces, so a variable and a procedure may share a name.
11. **Swap lowering.** `x <=> y` lowers to core.bend's derived `swap(x, y)` (three exclusive-ors) and to the single PISA-T `SWAP`.
12. **Grammar notation.** ISO 14977 EBNF with a PEG reading (ordered alternatives, greedy repetition), special sequences for control characters and one (`? keyword ?`) for the reserved words. The recognizer runs the generated tables; the reading rules EBNF cannot state are listed under Recognizer.
13. **Derived forms.** `local x = e do b delocal x = d` (Janus `local`/`delocal`, with `do` as in `from`, and no `;` before `delocal`), `for i = lo to hi do b rof` (`rof` closes it as `fi` closes `if`; the bounds are numbers and inclusive; there is no step and no downward form, which `uncall` gives), and `~e`. Each local takes a slot of the store, so the store of a run line names it; a local `x` starts with `x ^= e`, so `local x = e` is Janus's `x := e` on a zero word.

**Deferred** (not in the language yet):

- Typed values: types beyond 32-bit words (`i8` ... `u64`, `bool`, fixed point) and dynamic slices (#8). Named `struct`s (with scalar, nested `struct`, and fixed-length `array` fields), `const` words, and fixed-length 32-bit word `array`s are in [Derived forms](#derived-forms), and the one data memory of 32-bit words, `m[e]`, is in the language (Statements: `x <=> m[e]`, `x ^= m[e]`).
- Borrow rules and the rest of the 4-state charge lifecycle (#11). Its first part, the park-flag check, is in Diagnostics.
- Symmetric `fn` entry points (`cant f(...)`, `recant f(...)`) (#8). Parameterized procedures (`procedure p(a, b)`) are in [Derived forms](#derived-forms).
- The I/O horizons `IN_EXCH` and `OUT_COMMIT` (#8). The priced erasure `burn` and the park statements (`park`, `parkz`, `wake`, `wakez`) are in the language (Statements).
- Law and proof syntax in source (#33).
