#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

usage() {
    printf '%s\n' 'Usage: scripts/release/package.sh --version VER --out DIR [--bin-dir DIR]'
}

version='' out='' bin_dir=''
while (( $# )); do
    case $1 in
        -h|--help) usage; exit 0 ;;
        --version|--out|--bin-dir)
            if (( $# < 2 )) || [[ -z $2 || $2 == --* ]]; then
                usage >&2
                exit 2
            fi
            case $1 in
                --version) version=$2 ;;
                --out) out=$2 ;;
                --bin-dir) bin_dir=$2 ;;
            esac
            shift 2
            ;;
        *) usage >&2; exit 2 ;;
    esac
done
if [[ ! $version =~ ^[A-Za-z0-9][A-Za-z0-9._+-]*$ || -z $out ]]; then
    usage >&2
    exit 2
fi

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
arch=$(uname -m)
os=$(uname -s)
name=recant-$version-$arch-${os,,}
mkdir -p -- "$out"
out=$(cd -- "$out" && pwd)
archive=$out/$name.tar.gz

if [[ -z $bin_dir ]]; then
    cd -- "$root"
    host=$(rustc -vV | sed -n 's/^host: //p')
    test -n "$host"
    cargo build --locked --release --target "$host" \
        -p recant-cli -p recant-fmt -p recant-lsp -p recant-emu \
        --bin recant --bin recant-fmt --bin recant-lsp --bin recant-emu >&2
    target=$(cargo metadata --locked --no-deps --format-version 1 | \
        python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
    bin_dir=$target/$host/release
fi

tmp=$(mktemp -d -- "$out/.recant-package.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
stage=$tmp/$name
mkdir -p -- "$stage/bin" "$stage/share/recant/stdlib"
for bin in recant recant-fmt recant-lsp recant-emu; do
    if [[ ! -f $bin_dir/$bin || ! -x $bin_dir/$bin ]]; then
        printf 'Missing executable: %s\n' "$bin_dir/$bin" >&2
        exit 1
    fi
    install -m 755 -- "$bin_dir/$bin" "$stage/bin/$bin"
done

stdlib=spec/lang/examples/scoped
git -C "$root" archive HEAD "$stdlib/" | tar -xf - \
    -C "$stage/share/recant/stdlib" --strip-components=4 --wildcards --wildcards-match-slash "$stdlib/*.rc"
readme=$root/README.md
if [[ ! -f $readme ]]; then
    readme=$root/crates/recant-cli/README.md
fi
install -m 644 -- "$readme" "$stage/README.md"
if [[ -f $root/LICENSE ]]; then
    install -m 644 -- "$root/LICENSE" "$stage/LICENSE"
fi

(
    cd -- "$stage"
    find . -type f ! -path ./SHA256SUMS -print0 | sort -z | xargs -0 sha256sum -- > SHA256SUMS
)
tar --format=gnu --sort=name --mtime='@0' --owner=0 --group=0 --numeric-owner \
    --mode='a=rX,u+w' -cf - -C "$tmp" "$name" | gzip -n > "$tmp/bundle.tar.gz"
mv -fT -- "$tmp/bundle.tar.gz" "$archive"
sha256sum -- "$archive"
