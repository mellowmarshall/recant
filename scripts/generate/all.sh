#!/usr/bin/env bash
# The repo's generation umbrella (PLAYBOOK §4).
#
#   scripts/generate/all.sh          regenerate every generated file
#   scripts/generate/all.sh --check  write nothing; fail if any is stale
#
# emits: [spec/isa/DEFS.bend, spec/isa/DEFS_PROOF.bend]
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo run --quiet --locked -p recant-lawgen -- spec/isa/isa.bend spec/isa/DEFS.bend spec/isa/DEFS_PROOF.bend "$@"
