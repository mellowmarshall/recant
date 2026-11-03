#!/usr/bin/env bash
# Fetch the pinned Z3 release binary for crates/recant-smt (#137).
#
# The release is pinned in scripts/smt/z3.pin (version, glibc build,
# SHA-256 of the zip), the one source the crate also reads. Everything goes
# to RECANT_TOOLS (default /data/Dev/recant-tools), outside the repository:
# the binary to z3-<version>/bin/z3, its version line and the zip's
# SHA-256 to smt-versions.txt. No root, no package manager.
#
# Usage: scripts/smt/setup.sh
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

T=${RECANT_TOOLS:-/data/Dev/recant-tools}
version='' glibc='' sum=''
while read -r key value; do
  case $key in
    version) version=$value ;;
    glibc) glibc=$value ;;
    sha256) sum=$value ;;
  esac
done < z3.pin
[ -n "$version" ] && [ -n "$glibc" ] && [ -n "$sum" ] || { echo "z3.pin is incomplete" >&2; exit 1; }

name=z3-$version-x64-glibc-$glibc
url=https://github.com/Z3Prover/z3/releases/download/z3-$version/$name.zip
zip=$T/dl/$name.zip
mkdir -p "$T/dl"
if ! { [ -f "$zip" ] && echo "$sum  $zip" | sha256sum -c --quiet - 2>/dev/null; }; then
  curl -fsSL --retry 3 --max-time 600 -o "$zip.part" "$url"
  echo "$sum  $zip.part" | sha256sum -c --quiet -
  mv "$zip.part" "$zip"
fi

dest=$T/z3-$version
if [ ! -x "$dest/bin/z3" ]; then
  tmp=$(mktemp -d "$T/dl/z3.XXXXXX")
  trap 'rm -rf "$tmp"' EXIT
  unzip -q "$zip" -d "$tmp"
  rm -rf "$dest"
  mv "$tmp/$name" "$dest"
fi

{
  "$dest/bin/z3" --version
  echo "z3 release zip $name.zip sha256 $sum"
} | tee "$T/smt-versions.txt"
