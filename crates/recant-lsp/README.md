# Recant language server

Build with `cargo build -p recant-lsp`. Configure your editor to start the
`recant-lsp` executable over stdio for Recant (`.rc`) files. The server
uses UTF-16 positions and full document synchronization.

Open buffers supply diagnostics, hover, definitions, an outline, quick-fix
hints, completion, formatting, references, rename, and semantic tokens.
Hover shows inferred worst-case energy event counts
when the compiler can compute them, with source-mapped notes on statements.
Selecting a diagnostic hint displays the compiler's guidance. The server
uses the latest open buffers for relative imports and reads closed imports
from disk.

Document formatting uses `recant-fmt` and returns one full-document edit. Invalid
syntax and unchanged output return no edits. Formatting options are checked;
the formatter uses the canonical Recant style.

References search the imported module graph and all open documents. The optional
`context.includeDeclaration` defaults to true. Rename uses the same locations,
checks the identifier and declaration scope for name collisions, and returns a
workspace edit. `prepareRename` returns the selected identifier range or null.
Both references and rename exclude `self` and `Self`; a type rename keeps those
spellings intact. Closed files that import the target are not searched unless
an open document's module graph contains them.

Full semantic tokens classify keywords, types, symbols, literals, operators and
comments. Modifiers identify declarations, constants (`readonly`) and secret
values. Tokens use UTF-16 lengths and split at each line end, including in block
comments. The server does not advertise semantic token deltas or range requests.

Document highlights find occurrences of the selected symbol in the active file.
Declarations and mutation targets are writes; expression uses and array indices
are reads. Symbols in different scopes remain separate. A receiver selection
highlights its `self` uses; type selections exclude `Self`.

Inlay hints show inferred scalar types on untyped `local`, `let`, and loop index
bindings. Call arguments show parameter names, including imported functions and
methods. A method receiver and an argument whose leaf name matches its parameter
need no hint. Hints use UTF-16 positions within the requested inclusive range.

Quick fixes can add missing match arms, add an absent edition 2027 header, change
a shared parameter to `&mut`, or correct a mismatched `delocal` name. These actions
return workspace edits only when the edited source passes the syntax and language
checks. Existing diagnostic guidance commands remain available.

In edition 2027 constant code, quick fixes also add missing `const` `match` arms
or a wildcard arm and fill the absent fields of a struct literal. The
`refactor.rewrite` actions convert between `if let` and a two-arm `match` and add
an explicit type to an untyped `let` in a `const fn`.
