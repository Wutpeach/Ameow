#!/bin/bash
# Build the unmodified official release with Apple system libraries only.
set -euo pipefail
script_path=$(cd "$(dirname "$0")" && pwd -P)/$(basename "$0")
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo "Run on an Apple Silicon Mac with Xcode command line tools." >&2
  exit 1
fi
output=${1:?usage: build_aria2_macos.sh /absolute/new-output-directory}
[[ "$output" = /* && ! -e "$output" ]] || { echo "Output must be a new absolute directory" >&2; exit 1; }
mkdir -p "$output"
output=$(cd "$output" && pwd -P)
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
export MACOSX_DEPLOYMENT_TARGET=13.0
export SOURCE_DATE_EPOCH=1700000000
archive=aria2-1.37.0.tar.xz
curl --fail --location --proto =https --tlsv1.2 \
  "https://github.com/aria2/aria2/releases/download/release-1.37.0/$archive" -o "$output/$archive"
echo "60a420ad7085eb616cb6e2bdf0a7206d68ff3d37fb5a956dc44242eb2f79b66b  $output/$archive" | shasum -a 256 -c -
tar -xJf "$output/$archive" -C "$output"
cd "$output/aria2-1.37.0"
export CC=/usr/bin/clang CXX=/usr/bin/clang++
export SDKROOT=$(xcrun --sdk macosx --show-sdk-path)
export CFLAGS="-O2 -arch arm64 -mmacosx-version-min=13.0"
export CXXFLAGS="$CFLAGS"
export LDFLAGS="-arch arm64 -mmacosx-version-min=13.0"
# Disable discovery of host-installed third-party packages, including pkg-config.
export PKG_CONFIG=/usr/bin/false
{ xcode-select -p; xcrun --sdk macosx --show-sdk-path; xcrun --sdk macosx --show-sdk-version; clang --version; } > "$output/toolchain.txt"
./configure --prefix="$output/stage" --with-appletls --without-wintls \
  --without-gnutls --without-openssl --without-libgcrypt --without-libnettle \
  --without-libgmp --without-libcares --without-libssh2 --without-libxml2 \
  --without-libexpat --without-sqlite3 --without-libuv --without-tcmalloc \
  --without-jemalloc --with-libz --disable-bittorrent --disable-metalink \
  --disable-websocket --disable-libaria2 --disable-nls > "$output/configure.log" 2>&1
nice -n 10 make -j4 -C src aria2c > "$output/build.log" 2>&1
mkdir "$output/package"
cp src/aria2c "$output/package/aria2c"
cp COPYING AUTHORS README.rst "$output/package/"
cp "$script_path" "$output/package/build_aria2_macos.sh"
file "$output/package/aria2c" > "$output/mach-o.txt"
lipo "$output/package/aria2c" -verify_arch arm64
otool -L "$output/package/aria2c" > "$output/libraries.txt"
if tail -n +2 "$output/libraries.txt" | awk '{print $1}' | grep -Ev '^(/usr/lib/|/System/Library/)'; then
  echo "Non-system dynamic dependency" >&2; exit 1
fi
xcrun vtool -show-build "$output/package/aria2c" > "$output/deployment.txt"
grep -Eq "minos[[:space:]]+13\.0" "$output/deployment.txt"
"$output/package/aria2c" --version > "$output/version.txt"
grep -q AppleTLS "$output/version.txt"
cd "$output/package"
COPYFILE_DISABLE=1 tar -czf "$output/aria2-1.37.0-ameow-macos-arm64.tar.gz" aria2c COPYING AUTHORS README.rst build_aria2_macos.sh
shasum -a 256 aria2c "$output/aria2-1.37.0-ameow-macos-arm64.tar.gz" > "$output/SHA256SUMS"
echo "Unsigned development component and provenance are in $output"
