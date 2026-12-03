# tree-sitter-recant

Tree-sitter grammar and queries for the Recant reversible programming language, synced with [spec/lang/grammar.ebnf](../../spec/lang/grammar.ebnf).

## Layout

- `grammar.js` — Tree-sitter grammar definition covering the full Recant v0 surface language (editions, imports, constants, structs, arrays, `secret`/`declassify`, attributes, contracts, loop specifications, reversible statements, expressions, `///` doc comments, and `// run:` directives).
- `tree-sitter.json` — Tree-sitter grammar metadata and query wiring.
- `queries/highlights.scm` — Syntax highlighting queries.
- `queries/folds.scm` — Code folding queries.
- `queries/locals.scm` — Lexical scope, definition, and reference queries.
- `test/corpus/` — Tree-sitter corpus tests.
- `scripts/check-corpus.sh` — Drift check script that generates the parser in a temporary directory, runs `tree-sitter test`, and verifies zero parse errors on every `.rc` file under `spec/lang/examples/`.

## Usage

Generated parser artifacts (`src/`, `build/`, `node_modules/`) are gitignored and never committed.

To run the full corpus and example drift check without writing build artifacts into the repository:

```sh
bash editors/tree-sitter-recant/scripts/check-corpus.sh
```

To generate a local parser for an editor integration:

```sh
cd editors/tree-sitter-recant
tree-sitter generate
tree-sitter test
```
