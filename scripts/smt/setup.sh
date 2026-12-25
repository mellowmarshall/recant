#!/usr/bin/env bash
# Fetch the pinned Z3 release binary for crates/recant-smt (#137).
#
# The release is pinned in scripts/smt/z3.pin (version, glibc build,
# SHA-256 of the zip and of the unpacked binary), the one source the crate
# also reads. Everything goes to RECANT_TOOLS (default in config/tools-dir),
# outside the repository: the binary to z3-<version>/bin/z3, its version
# line and the SHA-256s to smt-versions.txt. A binary already there is
# checked, and unpacked again when it is not the pinned one. No root, no
# package manager.
#
# Usage: scripts/smt/setup.sh
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# a relative RECANT_TOOLS is relative to the caller's directory
T=$(realpath -m "${RECANT_TOOLS:-$(cat "$here/../../config/tools-dir")}")
version='' glibc='' sum='' binsum=''
while read -r key value; do
  case $key in
    version) version=$value ;;
    glibc) glibc=$value ;;
    sha256) sum=$value ;;
    binary_sha256) binsum=$value ;;
  esac
done < "$here/z3.pin"
[ -n "$version" ] && [ -n "$glibc" ] && [ -n "$sum" ] && [ -n "$binsum" ] || { echo "z3.pin is incomplete" >&2; exit 1; }

name=z3-$version-x64-glibc-$glibc
url=https://github.com/Z3Prover/z3/releases/download/z3-$version/$name.zip
zip=$T/dl/$name.zip
mkdir -p "$T/dl"
if command -v flock >/dev/null 2>&1; then
  exec 9>"$T/dl/.z3.lock"
  flock 9
fi

dest=$T/z3-$version
if ! { [ -f "$dest/bin/z3" ] && [ -x "$dest/bin/z3" ] && echo "$binsum  $dest/bin/z3" | sha256sum -c --quiet - >/dev/null 2>&1; }; then
  if ! { [ -f "$zip" ] && echo "$sum  $zip" | sha256sum -c --quiet - >/dev/null 2>&1; }; then
    part=$(mktemp "$T/dl/$name.zip.part.XXXXXX")
    trap 'rm -f "$part"' EXIT
    curl -fsSL --retry 3 --max-time 600 -o "$part" "$url" 9>&-
    echo "$sum  $part" | sha256sum -c --quiet -
    mv "$part" "$zip"
    trap - EXIT
  fi
  tmp=$(mktemp -d "$T/dl/z3.XXXXXX")
  trap 'rm -rf "$tmp"' EXIT
  if command -v unzip >/dev/null 2>&1; then
    unzip -q "$zip" -d "$tmp" 9>&-
  else
    python3 -m zipfile -e "$zip" "$tmp" 9>&-
    chmod +x "$tmp/$name/bin/z3"
  fi
  echo "$binsum  $tmp/$name/bin/z3" | sha256sum -c --quiet -
  rm -rf "$dest"
  mv "$tmp/$name" "$dest"
fi

{
  "$dest/bin/z3" --version
  echo "z3 release zip $name.zip sha256 $sum"
  echo "z3 binary $dest/bin/z3 sha256 $binsum"
} | tee "$T/smt-versions.txt"
