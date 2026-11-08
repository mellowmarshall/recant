#!/usr/bin/env bash
# Fetch the layout tools for crates/recant-layout (#38).
#
# Everything goes to RECANT_TOOLS (default in config/tools-dir), outside
# the repository. Every download is pinned (release or package version)
# and checked against its SHA-256. No root needed.
#
#   KLayout 0.30.13     klayout.org Ubuntu 26.04 package, unpacked with
#                       dpkg -x, with the Ubuntu 26.04 packages of the
#                       libraries this host lacks (Qt 5 modules, libgit2,
#                       Ruby 3.3); bin/klayout-batch runs it headless with
#                       them and the host libraries (ICU, Python 3.14) of
#                       scripts/host-deps/setup.sh.
#   ASAP7 DRM           asap7_drm_201207a.pdf (the rule file's source)
#
# The DRC deck is ORFS's flow/platforms/asap7/drc/asap7.lydrc, from the
# ORFS checkout of scripts/baseline/setup.sh (run that first).
#
# Usage: scripts/layout/setup.sh
set -euo pipefail

here=$(dirname "${BASH_SOURCE[0]}")
T=${RECANT_TOOLS:-$(cat "$here/../../config/tools-dir")}
"$here/../host-deps/setup.sh"
mkdir -p "$T"/dl/layout "$T"/prefix/klayout "$T"/prefix/klayout-deps "$T"/bin "$T"/doc

KL_DEB=klayout_0.30.13-1_amd64.deb
KL_URL=https://www.klayout.org/downloads/Ubuntu-26/$KL_DEB
DRM_URL=https://raw.githubusercontent.com/The-OpenROAD-Project/asap7_pdk_r1p7/58d72c9d291e186a77468586ab0c43d8a21eda6a/docs/asap7_drm_201207a.pdf
# Launchpad librarian URLs stay valid after the archive pool drops a version
UBUNTU=https://launchpad.net/ubuntu/+archive/primary/+files

# fetch URL DEST SHA256: download unless DEST already has the right hash
fetch() {
  local url=$1 dest=$2 sum=$3
  if [ -f "$dest" ] && echo "$sum  $dest" | sha256sum -c --quiet - 2>/dev/null; then
    return
  fi
  # klayout.org refuses clients without a browser user agent
  curl -fsSL -A "Mozilla/5.0" --retry 3 --max-time 1800 -o "$dest.part" "$url"
  echo "$sum  $dest.part" | sha256sum -c --quiet -
  mv "$dest.part" "$dest"
}

fetch "$KL_URL" "$T/dl/layout/$KL_DEB" 1dd261eed13a9540fde02e256385fb2f6741ed32ad185ec4b1f1b582d0b5e380
dpkg -x "$T/dl/layout/$KL_DEB" "$T/prefix/klayout"
while read -r sum deb; do
  fetch "$UBUNTU/$deb" "$T/dl/layout/$deb" "$sum"
  dpkg -x "$T/dl/layout/$deb" "$T/prefix/klayout-deps"
done <<'SUMS'
de4fdaf97cc1b3902a8d8ee7bb5ef7b7c9e26bf25752c73fc20db38cb1d5912c libgit2-1.9_1.9.1+ds-1ubuntu1.3_amd64.deb
55ec38463c006c93bc9a7de10efe473df1a7a7a8bdbc547f5f39779f13aeeb4e libqt5designer5_5.15.18-1_amd64.deb
9d4c5edca4b77e9c8ac432d50ed1d162bb2595efdc2eaba0579030bd4e95b936 libqt5multimedia5_5.15.18-1_amd64.deb
c21e954e785747f84963ca0e4d2a828c4112d24b812102fd44041e2b7e9ea830 libqt5multimediawidgets5_5.15.18-1_amd64.deb
a11541f49620a48c376215569097e08994c644559aa623d5c7643ff2bd02825b libqt5network5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
c6f802a5042b842c35422643042aa3b00fc601611461f2b1987b111ee8f83bf6 libqt5printsupport5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
3606bab5fb5250741b63e202fe95571076eb367726bca55e43263b1c31005fdd libqt5sql5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
d0fb86f45e93791c17babbac16e19aaa8306122fad9de4bfa18ea3d8e7690a9a libqt5svg5_5.15.18-1_amd64.deb
aeb5551f7ddb3b37c97a384ec485304384eed402d755a987f76a16d9d8a70462 libqt5xml5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
1f0ae65375820ae9d6be3c81f1dd290e4224d3ae7724db8fb10729ed6dca6413 libqt5xmlpatterns5_5.15.18-1_amd64.deb
d70e2584891d52296f80f7713ece0750011726f0722f4fb83722c4e5b6a76621 libruby3.3_3.3.8-2ubuntu3.1_amd64.deb
SUMS
fetch "$DRM_URL" "$T/doc/asap7_drm_201207a.pdf" 0091ea9ecc54f1331428821e1a7356ec4a7a13d49c2924a60305c11587c478e9

# Qt core, gui and widgets come from Baseline A's OpenROAD dependencies
OR_DEPS=$T/prefix/or-deps/usr/lib/x86_64-linux-gnu
if [ ! -d "$OR_DEPS" ]; then
  echo "run scripts/baseline/setup.sh first (Qt 5 core libraries, ORFS DRC deck)" >&2
  exit 1
fi
LIBS=$T/prefix/klayout/usr/lib/klayout:$T/prefix/klayout-deps/usr/lib/x86_64-linux-gnu:$OR_DEPS
RUBY=$T/prefix/klayout-deps/usr/lib/ruby/3.3.0:$T/prefix/klayout-deps/usr/lib/x86_64-linux-gnu/ruby/3.3.0
cat > "$T/bin/klayout-batch" <<EOF
#!/usr/bin/env bash
# KLayout 0.30.13 headless, with its unpacked libraries and the host
# libraries of scripts/host-deps/setup.sh (scripts/layout/setup.sh)
export LD_LIBRARY_PATH="$LIBS"
export RUBYLIB="$RUBY"
export QT_QPA_PLATFORM=offscreen
exec "$T/bin/host-env" "$T/prefix/klayout/usr/bin/klayout" "\$@"
EOF
chmod +x "$T/bin/klayout-batch"
if missing=$(LD_LIBRARY_PATH=$LIBS "$T/bin/host-env" ldd "$T/prefix/klayout/usr/bin/klayout" | grep "not found"); then
  echo "klayout needs these host libraries:" >&2
  echo "$missing" >&2
  exit 1
fi
[ -f "$T/src/orfs/flow/platforms/asap7/drc/asap7.lydrc" ]

"$T/bin/klayout-batch" -b -v | tee "$T/layout-versions.txt"
echo "Layout tools ready in $T"
