<!-- GENERATED from crates/recant-syntax/src/diag.rs by crates/recant-syntax (recant-codes); do not edit -->
# Recant diagnostic codes

The codes of the Recant v0 front end (`crates/recant-syntax`), from its one table (`CODES` in `src/diag.rs`). An identifier is `R-<family>-<number>` and is stable: a new code takes the next number of its family, and a number is never reused. Every diagnostic is an error. The reference (README.md, Diagnostics) describes the renderings and the recovery.

| Code | Name | Family | Meaning | Core rule |
|---|---|---|---|---|
| `R-LEX-001` | `bad-character` | lexical | a character that starts no token |  |
| `R-LEX-002` | `bad-literal` | lexical | a number of 2^32 or more, or a number that runs into a name character | `Word(32n)` |
| `R-SYN-001` | `syntax` | syntax | the tokens do not match the grammar (a missing `fi`, a missing exit assertion, ...) |  |
| `R-SYN-002` | `too-deep` | syntax | the program nests more than 1000 grammar productions deep (a pair of parentheses takes 9, an `if` or a `from` 3, a `!` 1; so about 105 nested parentheses or 325 nested `if`s fit), or an expression chains more than 1000 operators; so no pass can overflow the stack; reading stops |  |
| `R-WF-001` | `duplicate` | well-formedness | a variable declared twice, or two procedures with one name |  |
| `R-WF-002` | `no-main` | well-formedness | no procedure named `main` |  |
| `R-WF-003` | `undeclared` | well-formedness | a variable that is not declared | R-BND (`vars_in`, `lt(x, n)`) |
| `R-WF-004` | `self-update` | well-formedness | `x op= e` with `x` in `e` | R-CHK (`occurs`) |
| `R-WF-005` | `self-swap` | well-formedness | `x <=> x` | R-SWAP, R-CHK |
| `R-WF-006` | `unknown-procedure` | well-formedness | `call p` or `uncall p` with no procedure `p` in the table (also `main`) | R-WF (`lt(p, np)`) |
| `R-LIM-001` | `too-many` | limit | more than 100 diagnostics: the first 99 are reported, then this one, and reading stops |  |
