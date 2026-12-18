#!/usr/bin/env bash
# Fetch and build the ASAP7 SPICE toolchain for crates/recant-spice (#14).
#
# Everything goes to RECANT_TOOLS (default in config/tools-dir), outside
# the repository. Every download is pinned (release, package version or git
# commit) and checked against its SHA-256. No root needed.
#
#   ngspice 45.2        Ubuntu packages, unpacked with dpkg -x;
#                       bin/ngspice runs it with the host libraries of
#                       scripts/host-deps/setup.sh
#   OpenVAF-Reloaded    v24.0.2mob Linux binary (compiles Verilog-A to OSDI)
#   BSIM-CMG 111.2.1    Verilog-A from dwarning/VA-Models, compiled to OSDI
#   ASAP7 r1p7 cards    TT, FF, SS HSPICE model cards (BSIM-CMG 107)
#   ASAP7 7.5T library  INVBUF Liberty files (all flavors and corners) and
#                       the extracted netlists of the four flavors
#
# OpenVAF runs only when bsimcmg.osdi is missing or its pinned sources
# changed (it needs the host's libLLVM 18; without it the script says what
# to do).
#
# Usage: scripts/spice/setup.sh
set -euo pipefail

here=$(dirname "${BASH_SOURCE[0]}")
T=${RECANT_TOOLS:-$(cat "$here/../../config/tools-dir")}
"$here/../host-deps/setup.sh"
mkdir -p "$T"/dl "$T"/bin "$T"/prefix/openvaf "$T"/src/va "$T"/src/asap7-models "$T"/asap7-lib

VA=https://raw.githubusercontent.com/dwarning/VA-Models/6099b4e12e6f66ff530f59b8d01fb909094be85a/code/bsimcmg/vacode
PDK=https://raw.githubusercontent.com/The-OpenROAD-Project/asap7_pdk_r1p7/58d72c9d291e186a77468586ab0c43d8a21eda6a/models/hspice
CELLS=https://raw.githubusercontent.com/The-OpenROAD-Project/asap7sc7p5t_28/e5bd25da72cd297b8c0ec6f77600e0cbaa1124d0
ORFS=https://raw.githubusercontent.com/The-OpenROAD-Project/OpenROAD-flow-scripts/202c7fccbce32e86db899c54b0a0f0484f869cc3
# Launchpad librarian URLs stay valid after the archive pool drops a version
UBUNTU=https://launchpad.net/ubuntu/+archive/primary/+files
OPENVAF=https://github.com/OpenVAF/OpenVAF-Reloaded/releases/download/v24.0.2mob/openvaf-r-v24.0.2mob-linux-x86_64.tar.gz

# fetch URL DEST SHA256: download unless DEST already has the right hash
fetch() {
  local url=$1 dest=$2 sum=$3
  if [ -f "$dest" ] && echo "$sum  $dest" | sha256sum -c --quiet - 2>/dev/null; then
    return
  fi
  curl -fsSL --retry 3 --max-time 600 -o "$dest.part" "$url"
  echo "$sum  $dest.part" | sha256sum -c --quiet -
  mv "$dest.part" "$dest"
}

fetch "$UBUNTU/ngspice_45.2+ds-1_amd64.deb" "$T/dl/ngspice_45.2+ds-1_amd64.deb" 08aa3c21ca2390ae68521ccb3545de76663ebfbc643b7bfd87c9320969730fb2
fetch "$UBUNTU/libngspice0_45.2+ds-1_amd64.deb" "$T/dl/libngspice0_45.2+ds-1_amd64.deb" 0421e779da3d67b23f0b90abae663710f8aa7304cf8af4040fa40b96f04100cb
dpkg -x "$T/dl/ngspice_45.2+ds-1_amd64.deb" "$T/prefix"
dpkg -x "$T/dl/libngspice0_45.2+ds-1_amd64.deb" "$T/prefix"
cat > "$T/bin/ngspice" <<EOF
#!/usr/bin/env bash
# ngspice 45.2 with the host libraries of scripts/host-deps/setup.sh (scripts/spice/setup.sh)
exec "$T/bin/host-env" "$T/prefix/usr/bin/ngspice" "\$@"
EOF
chmod +x "$T/bin/ngspice"
# the unpacked binary uses the host's other shared libraries (X11, readline, fftw)
if missing=$("$T/bin/host-env" ldd "$T/prefix/usr/bin/ngspice" | grep "not found"); then
  echo "ngspice needs these host libraries:" >&2
  echo "$missing" >&2
  exit 1
fi

fetch "$OPENVAF" "$T/dl/openvaf.tar.gz" b12b7b1726d103e18c2588c3a1f91f8475cf03df8a3bde14d919797d221e3110

while read -r sum file; do
  fetch "$VA/$file" "$T/src/va/$file" "$sum"
done <<'SUMS'
b92ddc0734dbdaa5d4f153e0fbf227c62accbda16bf7a882c3a39766c5b7402b bsimcmg.va
ace78d47010b7e8adb390dd72a14d89fb5b87dc03d076ecedd8c8873f793dfce bsimcmg_body.include
65f6d187f84b541639d1c0c8dd112553633bfa8f0d06a44352d48d5461e8f978 bsimcmg_checking.include
b2972d0a41b5120365a5bf465c5725abaa84b6b93f50b6c18ea2ee684fd33433 bsimcmg_initialization.include
c23f3ce6bb9e9052c07f174cd0a543e09216f093ee8ab3e68d081fd7449e02ba bsimcmg_macros.include
6cba02abc7bc3be43d620f67c532e0ab9b61ee1bf710f6ec2b97657566ba9664 bsimcmg_noise.include
33eed6409965c9584f7362bc4e64c9f54a10fff513bc78f43c10741310350697 bsimcmg_parameters.include
a686d7b0213b3f978d9077358bcaa801a6a1e50e38d80aaa5529853758947385 bsimcmg_variables.include
SUMS
# bsimcmg.osdi.src records the SHA-256 of the sources the .osdi was built
# from; OpenVAF reruns when the .osdi is missing or the pinned sources
# changed (a copied .osdi with no record is taken as built from them).
osdi=$T/src/va/bsimcmg.osdi
srcsum=$(cd "$T/src/va" && sha256sum bsimcmg.va bsimcmg_*.include | sha256sum | cut -d' ' -f1)
if [ -f "$osdi" ] && [ ! -f "$osdi.src" ]; then
  echo "$srcsum" > "$osdi.src"
fi
if [ ! -f "$osdi" ] || [ "$(cat "$osdi.src")" != "$srcsum" ]; then
  tar -xzf "$T/dl/openvaf.tar.gz" -C "$T/prefix/openvaf"
  openvaf=$T/prefix/openvaf/openvaf-r-v24.0.2mob-linux-x86_64/bin/openvaf-r
  if missing=$(ldd "$openvaf" | grep "not found"); then
    echo "OpenVAF needs these host libraries to build bsimcmg.osdi:" >&2
    echo "$missing" >&2
    echo "Install libLLVM 18 (Ubuntu 24.04: apt install libllvm18), or copy" >&2
    echo "$osdi from a host that has it, then rerun this script." >&2
    exit 1
  fi
  "$openvaf" "$T/src/va/bsimcmg.va" -o "$osdi"
  echo "$srcsum" > "$osdi.src"
fi

while read -r sum file; do
  fetch "$PDK/$file" "$T/src/asap7-models/$file" "$sum"
done <<'SUMS'
684708eec0f7d5960be1df6a045de811c8dd2d6b0e1ed7d0f805a3f697f262fc 7nm_TT_160803.pm
cdb1f67e81cbfb49cd9f570c276dcdbab860cd1f06deb1878d0e1137911c5b56 7nm_FF_160803.pm
ae06193a1a31e72d759a852dabda5b4c02b631068a34a02731e7285fa7e7b302 7nm_SS_160803.pm
SUMS

while read -r sum flavor; do
  fetch "$CELLS/CDL/xAct3D_extracted/asap7sc7p5t_28_$flavor.sp" "$T/asap7-lib/pex_$flavor.sp" "$sum"
done <<'SUMS'
205c29565d97ca0837169d68c6a073efd3b51e460da96bfde4c6c871c3aafe23 SL
af9729582158e5dc2907159628a1586efbca575ee15d08942cbee0541f44e057 L
81042fd651c9175d5ef3748f46c903b8143c569dfb0a29d0b591a1bfcd0a02c8 R
acc7cbbf1b28c6be0c8efb27295706ce2b83bc77856e8a7735026b331e41d566 SRAM
SUMS

while read -r sum lib; do
  file="asap7sc7p5t_INVBUF_${lib}_nldm_220122.lib.gz"
  fetch "$ORFS/flow/platforms/asap7/lib/NLDM/$file" "$T/asap7-lib/$file" "$sum"
  gunzip -c "$T/asap7-lib/$file" > "$T/asap7-lib/${file%.gz}"
done <<'SUMS'
9bff78e90b7cdc66e97e0a58bac19d8ee97a63da4ed6d3d2887941e4edceb776 SLVT_TT
91af942beed0a3ee641700f8d83c3dddea72df1d8b5b405ab4926d7e39f2f871 LVT_TT
8d6db2c2f83c3c162be54a5e102b2d379fcaaaef2db5f0b1d4152c395d01fea1 RVT_TT
d77fff081813843ab61d3d2437cd1c0fd674b9bff4e16e6356fdbc8ee2242669 SRAM_TT
db75b8a2d4ddd077b6d086dcaf21913af081de8bceece3ec293529bea9e8bcfe SLVT_FF
54e0f96f89eacf8e269e181379e65a1e703d22d41e7a92f59eaa8262c4b888bd LVT_FF
e0c65688e6067ee485b0693651298636ae9ef5a0512154bcd4b7c4914d1a0ac6 RVT_FF
8fa89b731cede6ee7b7dd9f449c9e8da2ef6f9644ac95d1d2bb7b8bf3263d8c1 SLVT_SS
b0891b3737592d7db1ae8cc380b4a29e501862033f73ae206c33572e3df7978f LVT_SS
339371d339fc0e3f4f50fa493ce82b984743af46d26823263dcca7a391e64408 RVT_SS
0ba96dc9ab97ed3b0f35034223530c04007aff8beb28b53c0352cfcbf24834f7 SRAM_SS
SUMS

"$T/bin/ngspice" --version | head -n 2
echo "ASAP7 SPICE tools ready in $T"
