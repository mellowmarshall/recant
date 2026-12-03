# Recant for Neovim

Neovim 0.11+ configuration wiring `.rc` filetype detection, `recant-lsp` via `vim.lsp.config` (with `nvim-lspconfig` fallback), and `tree-sitter-recant` syntax highlighting, folding, and locals queries.

## Prerequisites

1. Build `recant-lsp` and place it on `PATH`:

   ```sh
   cargo build --release -p recant-lsp
   ```

2. Install the `tree-sitter` CLI if installing the parser from `grammar.js` via `nvim-treesitter`.

## Setup

Copy or symlink `editors/neovim/recant.lua` into your Neovim `lua/` directory (for example, `~/.config/nvim/lua/recant.lua`), then call `setup` from `init.lua`:

```lua
require("recant").setup({
  cmd = { "recant-lsp" },
  -- Optional: point to a local checkout to load grammar and queries directly.
  grammar_dir = "/path/to/recant/editors/tree-sitter-recant",
})
```

Then install the Tree-sitter parser inside Neovim:

```vim
:TSInstall recant
```

## Queries

If you manage Tree-sitter queries manually without passing `grammar_dir`, copy or symlink `editors/tree-sitter-recant/queries/{highlights,folds,locals}.scm` into `~/.config/nvim/queries/recant/`.
