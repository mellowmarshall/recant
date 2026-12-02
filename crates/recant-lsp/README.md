# Recant language server

Build with `cargo build -p recant-lsp`. Configure your editor to start the
`recant-lsp` executable over stdio for Recant (`.rc`) files. The server
uses UTF-16 positions and full document synchronization.

Open buffers supply diagnostics, hover, definitions, an outline, quick-fix
hints, and completion. Hover shows inferred worst-case energy event counts
when the compiler can compute them, with source-mapped notes on statements.
Selecting a diagnostic hint displays the compiler's guidance. The server
uses the latest open buffers for relative imports and reads closed imports
from disk.
