#!/usr/bin/env bash
# Fetch the Baseline A and B tools for crates/recant-baseline (#101, #49).
#
# Everything goes to RECANT_TOOLS (default in config/tools-dir), outside
# the repository. Every download is pinned (release, package version or git
# commit) and checked against its SHA-256 (git checkouts: commit and tree
# hash). No root needed.
#
#   OSS CAD Suite 2026-11-01   yosys 0.70+286, Icarus Verilog 14.0 (devel)
#   OpenROAD 26Q2-1164-g08f67ee5ec  Ubuntu 24.04 package (Precision
#                       Innovations), with OpenSTA; unpacked with dpkg -x,
#                       with the Ubuntu packages of the libraries this host
#                       lacks (Qt 5, yaml-cpp, tclreadline 2.3.8, Python 3.12);
#                       bin/openroad runs it headless with them and the
#                       host libraries of scripts/host-deps/setup.sh
#   ORFS 202c7fcc       flow/platforms/asap7 (LEF, Liberty, RC, PDN, tracks);
#                       the commit scripts/spice/setup.sh also uses
#   asap7sc7p5t_28      e5bd25da: cell Verilog models (RVT, TT)
#   PicoRV32            ef203c2b (YosysHQ/picorv32)
#   CV32E40P            cv32e40p_v1.8.3, 360d2728 (openhwgroup/cv32e40p):
#                       Baseline B, read by the OSS CAD Suite's yosys-slang
#   Rust target         riscv32im-unknown-none-elf (rustup, for the firmware)
#
# Usage: scripts/baseline/setup.sh
set -euo pipefail

here=$(dirname "${BASH_SOURCE[0]}")
T=${RECANT_TOOLS:-$(cat "$here/../../config/tools-dir")}
"$here/../host-deps/setup.sh"
mkdir -p "$T"/dl/baseline "$T"/prefix "$T"/bin "$T"/src/asap7-verilog

CAD=oss-cad-suite-20261101
CAD_URL=https://github.com/YosysHQ/oss-cad-suite-build/releases/download/2026-11-01/oss-cad-suite-linux-x64-20261101.tgz
OR_VERSION=26Q2-1164-g08f67ee5ec
OR_DEB=openroad_${OR_VERSION}_amd64-ubuntu-24.04.deb
OR_URL=https://vaultlink.precisioninno.com/api/releases/$OR_VERSION/$OR_DEB/download
# Launchpad librarian URLs stay valid after the archive pool drops a version
UBUNTU=https://launchpad.net/ubuntu/+archive/primary/+files
ORFS_REPO=https://github.com/The-OpenROAD-Project/OpenROAD-flow-scripts.git
ORFS_COMMIT=202c7fccbce32e86db899c54b0a0f0484f869cc3
ORFS_ASAP7_TREE=a492377fec0dcae8ba7d8f2bd67cc9992758ae9d
CELLS=https://raw.githubusercontent.com/The-OpenROAD-Project/asap7sc7p5t_28/e5bd25da72cd297b8c0ec6f77600e0cbaa1124d0/Verilog
PICO_REPO=https://github.com/YosysHQ/picorv32.git
PICO_COMMIT=ef203c2b0a3fb793280f5114941416c425c5b461
PICO_SHA=0836050971b3c6cdd28ac3b1e5719a67fb645161912bef1e472e63995ceb0622
CV32_REPO=https://github.com/openhwgroup/cv32e40p.git
CV32_COMMIT=360d272898d81806be3377193870dbf83a3ea79f
CV32_TREE=f4e8d249527994dabcb687130b39298755dfee18

# fetch URL DEST SHA256: download unless DEST already has the right hash
fetch() {
  local url=$1 dest=$2 sum=$3
  if [ -f "$dest" ] && echo "$sum  $dest" | sha256sum -c --quiet - 2>/dev/null; then
    return
  fi
  curl -fsSL --retry 3 --max-time 1800 -o "$dest.part" "$url"
  echo "$sum  $dest.part" | sha256sum -c --quiet -
  mv "$dest.part" "$dest"
}

# yosys and Icarus Verilog
fetch "$CAD_URL" "$T/dl/baseline/$CAD.tgz" c61fb5b91c72ecb1f2a61b166d65fd387d5ad51b12476078e96ef8db1c6f37a3
if [ ! -x "$T/prefix/$CAD/oss-cad-suite/bin/yosys" ]; then
  mkdir -p "$T/prefix/$CAD"
  tar -xzf "$T/dl/baseline/$CAD.tgz" -C "$T/prefix/$CAD"
fi

# OpenROAD and the libraries it needs
fetch "$OR_URL" "$T/dl/baseline/$OR_DEB" f3f1eeaa18f327503f72cc45dcef5b1514ec2e89726ec53b4553bf4f951168a3
dpkg -x "$T/dl/baseline/$OR_DEB" "$T/prefix/openroad"
while read -r sum deb; do
  fetch "$UBUNTU/$deb" "$T/dl/baseline/$deb" "$sum"
  dpkg -x "$T/dl/baseline/$deb" "$T/prefix/or-deps"
done <<'SUMS'
13998e1df77fafda59cdb8f03c296f04ba1c970200d1fd0a4f91410e3efe2c0e libqt5core5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
43c88609a5de266c363e9cea054ece25d09b15544a704708ac1ef97bcc381b8c libqt5gui5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
62eeaf4a567243701ef3bd99726d7a3806cafab017e5e52106a84d2e0f4cfcce libqt5widgets5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
1eabb9c2eb1445f77b2a1523e7c8ed26f5b6344a3736ad666e4d92e3f3547618 libqt5dbus5t64_5.15.18+dfsg-1ubuntu1_amd64.deb
91aea4d785490ae5de994a064329c1e5a917f8008ea99316409687303de29268 libqt5charts5_5.15.18-1_amd64.deb
ad96a6753d3c8dbfdfba9e6fde56b2c61554daeb5ee7fe58599cfe797a2edb23 libmd4c0_0.5.2-2build1_amd64.deb
b178176ba18a499a35dc1cc3b5258e16da0791872fc96c16934cd747425ae892 libdouble-conversion3_3.4.0-1_amd64.deb
506549e70bbdf7a3f74747d95231c2bdd0d35b6ca44732dbcb1817e7a266b308 libyaml-cpp0.8_0.8.0+dfsg-9_amd64.deb
7f61dca1a7f55c445babfd2c718ff5359de8a61288125089c1c8a9e788c11f00 tcl-tclreadline_2.3.8-2build2_amd64.deb
0d29f4763eb95b8a4283a4aca3ef1d9658629c618be1778def41bdc31be12b46 libpython3.12t64_3.12.3-1ubuntu0.17_amd64.deb
SUMS
OR_LIBS=$T/prefix/or-deps/usr/lib/x86_64-linux-gnu:$T/prefix/openroad/opt/or-tools/lib
cat > "$T/bin/openroad" <<EOF
#!/usr/bin/env bash
# OpenROAD $OR_VERSION headless, with its unpacked libraries and the host
# libraries of scripts/host-deps/setup.sh (scripts/baseline/setup.sh)
export LD_LIBRARY_PATH="$OR_LIBS"
export QT_QPA_PLATFORM=offscreen
exec "$T/bin/host-env" "$T/prefix/openroad/usr/bin/openroad" "\$@"
EOF
chmod +x "$T/bin/openroad"
# the unpacked binary uses the host's other shared libraries (X11, readline)
if missing=$(LD_LIBRARY_PATH=$OR_LIBS "$T/bin/host-env" ldd "$T/prefix/openroad/usr/bin/openroad" | grep "not found"); then
  echo "openroad needs these host libraries:" >&2
  echo "$missing" >&2
  exit 1
fi

# ORFS ASAP7 platform: a sparse checkout of the pinned commit
if [ ! -d "$T/src/orfs/.git" ]; then
  git clone -q --filter=blob:none --no-checkout "$ORFS_REPO" "$T/src/orfs"
  git -C "$T/src/orfs" sparse-checkout set --no-cone /flow/platforms/asap7/
fi
git -C "$T/src/orfs" checkout -q "$ORFS_COMMIT"
[ "$(git -C "$T/src/orfs" rev-parse "HEAD:flow/platforms/asap7")" = "$ORFS_ASAP7_TREE" ]

# ASAP7 cell Verilog models
while read -r sum file; do
  fetch "$CELLS/$file" "$T/src/asap7-verilog/$file" "$sum"
done <<'SUMS'
fdaceb42503410b3d329b54443c4957bc4a6cafb2f84743c53a10c2055e87515 asap7sc7p5t_AO_RVT_TT_201020.v
8804a647af1e2161c13fffcaef9ec50786494534872ec50adaae593967a3b459 asap7sc7p5t_INVBUF_RVT_TT_201020.v
d98d028cdc47061912c4dffe12af420b65d3ce3f89f728c5a03d9819967b77b4 asap7sc7p5t_OA_RVT_TT_201020.v
6e63ff4b5587097a76bf395c6f2383035368d5c8d95dbf551ba324d3a9537fde asap7sc7p5t_SEQ_RVT_TT_220101.v
849946d9b648ef58f39a97027de5e7f24051f6ef4fded598dec861e3257ea4b6 asap7sc7p5t_SIMPLE_RVT_TT_201020.v
SUMS

# PicoRV32
if [ ! -d "$T/src/picorv32/.git" ]; then
  git clone -q "$PICO_REPO" "$T/src/picorv32"
fi
git -C "$T/src/picorv32" checkout -q "$PICO_COMMIT"
echo "$PICO_SHA  $T/src/picorv32/picorv32.v" | sha256sum -c --quiet -

# CV32E40P
if [ ! -d "$T/src/cv32e40p/.git" ]; then
  git clone -q "$CV32_REPO" "$T/src/cv32e40p"
fi
git -C "$T/src/cv32e40p" checkout -q "$CV32_COMMIT"
[ "$(git -C "$T/src/cv32e40p" rev-parse "HEAD^{tree}")" = "$CV32_TREE" ]

(cd "$here/../.." && rustup target add riscv32im-unknown-none-elf)

{
  "$T/prefix/$CAD/oss-cad-suite/bin/yosys" -V
  ("$T/prefix/$CAD/oss-cad-suite/bin/iverilog" -V 2>&1 || true) | sed -n 1p
  echo "OpenROAD $("$T/bin/openroad" -version)"
  echo "OpenSTA $(LD_LIBRARY_PATH=$OR_LIBS "$T/bin/host-env" "$T/prefix/openroad/usr/bin/sta" -version)"
  echo "ORFS $ORFS_COMMIT, PicoRV32 $PICO_COMMIT"
  echo "CV32E40P $CV32_COMMIT (tree $CV32_TREE)"
} | tee "$T/baseline-versions.txt"
echo "Baseline A and B tools ready in $T"
