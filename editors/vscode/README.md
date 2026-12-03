# Recant for VS Code

Self-contained VS Code extension for the Recant reversible programming language (`.rc`) with zero npm runtime dependencies.

## Features

- TextMate syntax highlighting (`syntaxes/recant.tmLanguage.json`) synced with Recant keywords, scalar types, reversible operators, attributes, `///` doc comments, and `// run:` directives.
- Language configuration (`language-configuration.json`) for comments, brackets, auto-closing pairs, and indentation.
- Built-in stdio LSP client (`extension.js`) launching `recant-lsp` for diagnostics, hover (including inferred worst-case energy counts), go-to-definition, document outline, completion, and quick-fix hints.

## Setup

1. Build and install `recant-lsp` on your `PATH`:

   ```sh
   cargo build --release -p recant-lsp
   ```

2. Point VS Code to the extension directory (either symlink `editors/vscode` into `~/.vscode/extensions/recant` or launch with `code --extensionDevelopmentPath=/path/to/recant/editors/vscode`).

3. Optional: set `recant.lsp.path` in VS Code settings if `recant-lsp` is not on `PATH`:

   ```json
   {
     "recant.lsp.path": "/path/to/recant-lsp"
   }
   ```
