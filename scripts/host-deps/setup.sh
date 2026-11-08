#!/usr/bin/env bash
# Fetch the host libraries the EDA tools need beyond glibc >= 2.38 (#318).
#
# ngspice, KLayout and OpenROAD (scripts/spice, scripts/layout,
# scripts/baseline) are unpacked packages that use some of the host's shared
# libraries. These are the ones an Ubuntu 24.04 host lacks, from pinned
# Ubuntu packages (checked against their SHA-256), unpacked with dpkg -x to
# RECANT_TOOLS/prefix/host-deps (default in config/tools-dir). No root
# needed. Every host uses them, the 26.04 one too, so each tool runs on the
# same libraries everywhere:
#
#   Ubuntu 26.04        ICU 78, Python 3.14 (library and standard library),
#                       PCRE2 16-bit, libssh2, libOpenGL, libXft; each needs
#                       glibc <= 2.38
#   Ubuntu 24.04        Tcl 8.6.14 (26.04's needs glibc 2.42), the release
#                       the OpenROAD package is built for
#
# bin/host-env runs a command with them: it appends their directory to
# LD_LIBRARY_PATH and sets TCL_LIBRARY (Tcl's scripts) and
# KLAYOUT_PYTHONHOME (KLayout's embedded Python ignores PYTHONHOME). The
# tool setup scripts run this one and start their tools through it. On a
# 24.04 host three of the 48 Python extension modules do not load (_ssl and
# _hashlib need OpenSSL >= 3.3, termios glibc 2.42); recant's KLayout decks
# are Ruby and use none of them.
#
# Usage: scripts/host-deps/setup.sh
set -euo pipefail

T=${RECANT_TOOLS:-$(cat "$(dirname "${BASH_SOURCE[0]}")/../../config/tools-dir")}
H=$T/prefix/host-deps
mkdir -p "$T"/dl/host-deps "$H" "$T"/bin

# Launchpad librarian URLs stay valid after the archive pool drops a version
UBUNTU=https://launchpad.net/ubuntu/+archive/primary/+files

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

while read -r sum deb; do
  fetch "$UBUNTU/$deb" "$T/dl/host-deps/$deb" "$sum"
  dpkg -x "$T/dl/host-deps/$deb" "$H"
done <<'SUMS'
c8b97930f9e365d6d00978144b468ac8397ef07d2fb2c453869f05fc3a98c4ca libicu78_78.2-2ubuntu1_amd64.deb
76c12c7936d7a2e898f972b8b40ec74f3b58f1a534e67e256e1aa9d28c6c43d8 libpython3.14_3.14.4-1ubuntu0.2_amd64.deb
fac6f0728cf9490a7a698e6b343e4140283e92355b060193c04f5770a666df8a libpython3.14-minimal_3.14.4-1ubuntu0.2_amd64.deb
3c267ef0f902f763c3615cbf28dd6fe91d2e4f603075d7f03db99f8d4eb66f46 libpython3.14-stdlib_3.14.4-1ubuntu0.2_amd64.deb
4721be3dde02bdf0078d26f89902d3b8c70c53827ea6d9c0bb79ef6ca96b5d89 libpcre2-16-0_10.46-1ubuntu0.1_amd64.deb
bb3e334dc885d124d38cd4350f1cb4606c03ce58e9f53dc51a84c2c8d11c84e1 libssh2-1t64_1.11.1-1ubuntu0.26.04.4_amd64.deb
ccdcf477a19c1f51c20aa7569e953dbb5bc9456b57e2d3e325f8fda2650106ca libopengl0_1.7.0-3_amd64.deb
a6ad7fd2294e8e04d553919b5beed0269ebc6f73d41261ed1059c7fde83227f0 libxft2_2.3.6-1build2_amd64.deb
7534eb825f6317514d747ce53b4d6c23bf24df1dc1785f9599610ece5515e685 libtcl8.6_8.6.14+dfsg-1build1_amd64.deb
SUMS

cat > "$T/bin/host-env" <<EOF
#!/usr/bin/env bash
# Run a command with the host libraries of scripts/host-deps/setup.sh
export LD_LIBRARY_PATH="\${LD_LIBRARY_PATH:+\$LD_LIBRARY_PATH:}$H/usr/lib/x86_64-linux-gnu"
export TCL_LIBRARY="$H/usr/share/tcltk/tcl8.6"
export KLAYOUT_PYTHONHOME="$H/usr"
exec "\$@"
EOF
chmod +x "$T/bin/host-env"
# host-env must exec its command, so a kill of the pid a caller started (a
# wall-limit kill of ngspice) reaches the tool itself: the command's pid is
# the one the caller started.
pidfile=$(mktemp)
"$T/bin/host-env" bash -c 'echo $$' > "$pidfile" &
started=$!
wait "$started"
seen=$(cat "$pidfile")
rm -f "$pidfile"
if [ "$seen" != "$started" ]; then
  echo "bin/host-env does not exec its command (pid $started, command pid $seen)" >&2
  exit 1
fi
