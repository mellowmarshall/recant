# Recant for Zed

Zed extension manifest and language definitions for the Recant reversible programming language (`.rc`), integrating `tree-sitter-recant` and `recant-lsp`.

## Setup

1. Build `recant-lsp` and place it on `PATH`:

   ```sh
   cargo build --release -p recant-lsp
   ```

2. In Zed, open the Extensions view and choose **Install Dev Extension**, then select `editors/zed`.

3. Configure Zed to launch `recant-lsp` in `~/.config/zed/settings.json` (if not already on `PATH` or to pass an explicit binary path):

   ```json
   {
     "languages": {
       "Recant": {
         "language_servers": ["recant-lsp"]
       }
     },
     "lsp": {
       "recant-lsp": {
         "binary": {
           "path": "recant-lsp"
         }
       }
     }
   }
   ```
