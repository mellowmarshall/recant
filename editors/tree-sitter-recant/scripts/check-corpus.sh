#!/usr/bin/env bash
# Generate tree-sitter-recant in a temporary directory, run corpus tests,
# and verify zero parse errors across every .rc file in spec/lang/examples/.
set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
grammar_dir=$(cd -- "$script_dir/.." && pwd)
repo_root=$(cd -- "$grammar_dir/../.." && pwd)
examples_dir="$repo_root/spec/lang/examples"

if ! command -v tree-sitter >/dev/null 2>&1; then
  echo "error: tree-sitter CLI not found on PATH" >&2
  exit 1
fi

build_dir=$(mktemp -d "${TMPDIR:-/tmp}/tree-sitter-recant.XXXXXX")
trap 'rm -rf "$build_dir"' EXIT

cp "$grammar_dir/grammar.js" "$grammar_dir/tree-sitter.json" "$build_dir/"
cp -R "$grammar_dir/grammar" "$grammar_dir/queries" "$grammar_dir/test" "$build_dir/"

parser_lib="$build_dir/recant.so"
(
  cd "$build_dir"
  tree-sitter generate --abi 15
  tree-sitter build -o "$parser_lib"
  tree-sitter test -l "$parser_lib" --lang-name recant
)

mapfile -t rc_files < <(find "$examples_dir" "$repo_root/spec/lang/ed2027" -type f -name '*.rc' | sort)
if [ "${#rc_files[@]}" -eq 0 ]; then
  echo "error: no .rc files found under $examples_dir" >&2
  exit 1
fi

failures=0
for rc_file in "${rc_files[@]}"; do
  rel_path="${rc_file#"$repo_root/"}"
  if ! output=$(tree-sitter parse -l "$parser_lib" --lang-name recant --no-ranges "$rc_file" 2>&1); then
    echo "FAIL parse exit non-zero: $rel_path" >&2
    printf '%s\n' "$output" >&2
    failures=$((failures + 1))
  elif printf '%s\n' "$output" | grep -Eq '\((ERROR|MISSING)\b'; then
    echo "FAIL error/missing node: $rel_path" >&2
    printf '%s\n' "$output" >&2
    failures=$((failures + 1))
  fi
done

if [ "$failures" -ne 0 ]; then
  echo "check-corpus: $failures of ${#rc_files[@]} example files failed" >&2
  exit 1
fi

echo "check-corpus: ${#rc_files[@]} example files parsed with 0 errors"
