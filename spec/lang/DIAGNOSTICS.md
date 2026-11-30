<!-- GENERATED from crates/recant-syntax/src/diag.rs by crates/recant-syntax (recant-codes); do not edit -->
# Recant diagnostic codes

The codes of the Recant v0 front end (`crates/recant-syntax`), from its one table (`CODES` in `src/diag.rs`). The `charge` family is reported by the park-flag check on R-MIR (`crates/recant-mir`, module `park`), which runs on every program the other checks accept. An identifier is `R-<family>-<number>` and is stable: a new code takes the next number of its family, and a number is never reused. Every diagnostic is an error, except two notes of the `energy` family (#390): `recant cost` reports R-NRG-001 for each statement and R-NRG-002 for a procedure with no worst case; R-NRG-002 for an entry point with a budget, and R-NRG-003, are errors, reported by `recant build` and `recant cost`. The reference (README.md, Diagnostics) describes the renderings and the recovery.

| Code | Name | Family | Meaning | Core rule |
|---|---|---|---|---|
| `R-LEX-001` | `bad-character` | lexical | a character that starts no token |  |
| `R-LEX-002` | `bad-literal` | lexical | a number of 2^32 or more, or a number that runs into a name character | `Word(32n)` |
| `R-SYN-001` | `syntax` | syntax | the tokens do not match the grammar (a missing `fi`, a missing exit assertion, ...) |  |
| `R-SYN-002` | `too-deep` | syntax | the program nests more than 1000 grammar productions deep (a pair of parentheses takes 9, an `if` or a `from` 3, a `!` 1; so about 105 nested parentheses or 325 nested `if`s fit), or an expression chains more than 1000 operators; so no pass can overflow the stack; reading stops |  |
| `R-WF-001` | `duplicate` | well-formedness | a variable, array, const, struct type, struct field, or parameter declared twice, two procedures with one name, or a name collision between declarations |  |
| `R-WF-002` | `no-main` | well-formedness | no procedure named `main` |  |
| `R-WF-003` | `undeclared` | well-formedness | a variable that is not declared | R-BND (`vars_in`, `lt(x, n)`) |
| `R-WF-004` | `self-update` | well-formedness | `x op= e` with `x` in `e` | R-CHK (`occurs`) |
| `R-WF-005` | `self-swap` | well-formedness | `x <=> x` | R-SWAP, R-CHK |
| `R-WF-006` | `unknown-procedure` | well-formedness | `call p` or `uncall p` with no procedure `p` in the table (also `main`) | R-WF (`lt(p, np)`) |
| `R-WF-007` | `shadow` | well-formedness | `local x`, `for x`, or a procedure parameter `x` that has the name of a declared variable, array, const, struct, a parameter of the procedure, or a local of an enclosing `local` or `for`: each local and parameter must be new in its scope |  |
| `R-WF-008` | `unmatched-delocal` | well-formedness | `local x = e do b delocal y = d` with `y` not `x`: the `delocal` must uncompute the word its `local` made |  |
| `R-WF-009` | `index-write` | well-formedness | a statement in the body of `for i` writes `i` (an update, a swap, a memory access, a park, a wake or a burn of it): the loop owns its index | R-LOOP |
| `R-WF-010` | `for-bounds` | well-formedness | `for i = lo to hi` with `lo` above `hi`: the bounds are constants and the loop runs `hi - lo + 1` times, at least once | R-LOOP |
| `R-WF-011` | `wrong-arity` | well-formedness | `call p` or `uncall p` whose argument count does not match `p`'s parameters, or `main` declared with parameters | R-CALL |
| `R-WF-012` | `aliased-argument` | well-formedness | a `call` or `uncall` passes the same variable, array, struct, or overlapping struct/field twice, or passes a declared global variable, array, or struct/field referenced in the callee (L2 strict disjoint aliasing) | L2, R-CHK |
| `R-WF-013` | `param-recursion` | well-formedness | a parameterized procedure calls or uncalls itself, directly or through other procedures: parameterized procedures are specialized per call site and cannot be recursive | R-CALL |
| `R-WF-014` | `array-size` | well-formedness | `array a[N]` with `N = 0`, declared arrays whose combined length passes `2^32 - 1`, or an array argument whose length does not match the parameter's | R-MEM |
| `R-WF-015` | `raw-memory-mix` | well-formedness | raw `m[e]` in a program that declares an `array`: declared arrays own the data memory exclusively | R-MEM |
| `R-WF-016` | `array-kind` | well-formedness | an array used where a scalar variable is expected, or a non-array indexed or passed where an array is expected | R-BND |
| `R-WF-017` | `invalid-const` | well-formedness | a non-const name where a compile-time `const` word is required (`const`, `array` size, `for` bound, shift amount), or a `const` written or passed where a mutable variable is expected | R-BND |
| `R-WF-018` | `unknown-struct` | well-formedness | `struct T x` naming a struct type `T` that is not defined | R-BND |
| `R-WF-019` | `unknown-field` | well-formedness | `s.f` where struct `s`'s type has no field `f` | R-BND |
| `R-WF-020` | `struct-kind` | well-formedness | a struct used where a scalar variable is expected, a non-struct accessed with `.f`, or a struct argument whose kind or struct type does not match the parameter | R-BND |
| `R-WF-021` | `contract-scope` | well-formedness | a `requires` or `ensures` clause names a word that is neither a parameter of its procedure nor a declared variable, struct field or `const` (a local of the body, or no declaration at all), or a procedure with parameters has a contract that names a declared variable, struct or array (a call may pass it as an argument; L2 checks arguments against the body only): a contract speaks only of the procedure's interface | R-BND |
| `R-WF-022` | `contract-effect` | well-formedness | a contract clause written as a statement: an update `x op= e`, a swap `x <=> y`, or `x = e`; a clause is a pure condition that is proved and never run (write `x == e` for an equality) |  |
| `R-WF-023` | `misplaced-old` | well-formedness | `old(x)` or `old(a[e])` outside an `ensures` clause (in a `requires` clause or a statement), or `old` of a `const`: only a postcondition has an entry state to read, and a `const` has no state |  |
| `R-WF-024` | `memory-read` | well-formedness | `m[e]` or an array element `a[e]` read as a value in a statement's expression: only a contract clause reads a data-memory word as a value; a statement moves one with `x <=> m[e]`, `x ^= m[e]`, `x <=> a[e]` or `x ^= a[e]` | R-EXCH, R-MXOR |
| `R-CHG-001` | `parked-access` | charge | a statement reads or writes a variable that is parked there: an update, a swap, `<=> m[e]` or `^= m[e]` (the variable or its address), `burn`, an `if` condition or exit assertion, or a loop entry assertion or exit condition; the run would stop with `SParked` | R-PARK (design point 5), R-EXCH, R-MXOR, R-BURN |
| `R-CHG-002` | `wake-live` | charge | `wake x` or `wakez x` where `x` is live; the run would stop with `SParked` | R-PARK |
| `R-CHG-003` | `wake-mode` | charge | `wake x` where `x` is parked NullZero, or `wakez x` where it is parked at the peak; the run would stop with `SParked` | R-PARK |
| `R-CHG-004` | `park-parked` | charge | `park x` or `parkz x` where `x` is already parked; the run would stop with `SParked` | R-PARK |
| `R-CHG-005` | `join-flags` | charge | the two arms of an `if` leave a variable with different park flags, so the flags after `fi` depend on the arm | R-IF, R-PARK |
| `R-CHG-006` | `loop-flags` | charge | a loop's body and return part change a variable's park flag, so its top has other flags on a return than on entry | R-LOOP, R-PARK |
| `R-CHG-007` | `call-flags` | charge | `call p` or `uncall p` where a variable's park flag is not the one `p` (or its inverse) needs at its start; or a recursive procedure whose flag summary does not settle | R-CALL, R-UNCALL, R-PARK |
| `R-CHG-008` | `end-parked` | charge | `main` ends with a parked variable: a run starts and ends with every variable live (a run line's store has no flags), so a backward run would meet it live | R-PARK |
| `R-NRG-001` | `statement-events` | energy | a note, not an error: one statement's worst-case events (`recant_mir::cost`'s classes), a call's with its callee's; `recant cost` reports one per statement, the blame an optimizing agent works against |  |
| `R-NRG-002` | `unbounded` | energy | a procedure has no worst case: a loop with no proven bound, a cycle of calls, a worst case past 2^64 - 1 events, or a call of such a procedure; a note, but an error for an entry point with a budget (config/energy.budgets), which cannot be shown within it |  |
| `R-NRG-003` | `over-budget` | energy | an entry point's worst case is over its budget in config/energy.budgets: the statement or call that takes the count over, with the count, the budget and the worst case; the program does not build |  |
| `R-LIM-001` | `too-many` | limit | more than 100 diagnostics: the first 99 are reported, then this one, and reading stops |  |
