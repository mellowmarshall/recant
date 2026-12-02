# Recant source formatter

`recant-fmt [--check] [--stdout] [PATH...]` formats `.rc` files. Pass files,
recursive directories, or `-` for standard input. With no paths, the command
scans the current directory. Directory scans skip `.git`, `target`, and symbolic
links. The formatter processes files in path order, then standard input.

By default, the formatter rewrites changed files and writes standard input to
standard output. `--stdout` writes all results to standard output. `--check`
takes precedence over `--stdout` and lists changed paths on standard error.
Exit status is 0 for success, 1 for differences in check mode, and 2 for usage,
input, output, or syntax errors.

The `recant_fmt::format_str` library function and the command use the Recant
lexer and grammar. They accept programs and declaration-only modules. Formatting
uses source text alone, so it also works for a program with imports on standard
input. The formatter preserves tokens, comments, and the column-one status of
`// run:` directives. It uses two spaces per block level, keeps inline structs
compact, and keeps at most one blank line between paragraphs. Output ends with
one line feed.
