-- Recant editor setup for Neovim 0.11+ (LSP + Tree-sitter + queries).
--
-- Usage:
--   require("recant").setup({
--     cmd = { "recant-lsp" },
--     grammar_dir = "/path/to/recant/editors/tree-sitter-recant", -- optional local checkout
--   })

local M = {}

local function register_filetype()
  vim.filetype.add({
    extension = {
      rc = "recant",
    },
  })

  local group = vim.api.nvim_create_augroup("RecantFileType", { clear = true })
  vim.api.nvim_create_autocmd("FileType", {
    group = group,
    pattern = "recant",
    callback = function(args)
      vim.bo[args.buf].commentstring = "// %s"
      vim.bo[args.buf].shiftwidth = 2
      vim.bo[args.buf].tabstop = 2
      vim.bo[args.buf].expandtab = true
    end,
  })
end

local function register_treesitter(opts)
  local ok_parsers, parsers = pcall(require, "nvim-treesitter.parsers")
  if ok_parsers then
    local parser_config = parsers.get_parser_configs and parsers.get_parser_configs() or parsers
    local url = opts.grammar_dir or "https://github.com/mellowmarshall/recant"
    local install_info = {
      url = url,
      files = { "src/parser.c" },
      generate_requires_npm = false,
      requires_generate_from_grammar = true,
    }
    if not opts.grammar_dir then
      install_info.location = "editors/tree-sitter-recant"
    end
    parser_config.recant = {
      install_info = install_info,
      filetype = "recant",
    }
  end

  if opts.grammar_dir then
    local query_dir = opts.grammar_dir .. "/queries"
    if vim.fn.isdirectory(query_dir) == 1 then
      local rtp_root = vim.fn.stdpath("data") .. "/recant-queries"
      local target = rtp_root .. "/queries/recant"
      vim.fn.mkdir(rtp_root .. "/queries", "p")
      vim.fn.system({ "ln", "-sfn", query_dir, target })
      vim.opt.runtimepath:append(rtp_root)
    end
  end

  vim.treesitter.language.register("recant", "recant")
end

local function register_lsp(opts)
  local cmd = opts.cmd or { "recant-lsp" }
  local root_markers = opts.root_markers or { "Cargo.toml", ".git" }

  if vim.lsp and vim.lsp.config and vim.lsp.enable then
    vim.lsp.config("recant", {
      cmd = cmd,
      filetypes = { "recant" },
      root_markers = root_markers,
    })
    vim.lsp.enable("recant")
    return
  end

  local ok_lspconfig, lspconfig = pcall(require, "lspconfig")
  local ok_configs, configs = pcall(require, "lspconfig.configs")
  if ok_lspconfig and ok_configs then
    if not configs.recant then
      configs.recant = {
        default_config = {
          cmd = cmd,
          filetypes = { "recant" },
          root_dir = lspconfig.util.root_pattern(unpack(root_markers)),
          single_file_support = true,
        },
      }
    end
    lspconfig.recant.setup(opts.lsp or {})
  end
end

function M.setup(opts)
  opts = opts or {}
  register_filetype()
  register_treesitter(opts)
  register_lsp(opts)
end

return M
