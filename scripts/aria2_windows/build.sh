#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
R=$PWD; T=$R/tools/sysroot/usr; HOST=x86_64-w64-mingw32
export PATH="$T/bin:/usr/bin:/bin" HOME="$R/tools/home" TMPDIR="$R/build/tmp" LC_ALL=C SOURCE_DATE_EPOCH=1700000000
export CC=$HOST-gcc CXX=$HOST-g++ AR=$HOST-ar RANLIB=$HOST-ranlib STRIP=$HOST-strip PKG_CONFIG=/usr/bin/false
export CFLAGS="-Os -pipe -ffunction-sections -fdata-sections -ffile-prefix-map=$R=."
export CXXFLAGS="$CFLAGS" LDFLAGS="-static -static-libgcc -static-libstdc++ -Wl,--gc-sections,--no-insert-timestamp" CPPFLAGS="-I$T/$HOST/include"
A=$R/build/c-ares-1.34.9
make -C "$A" -j4 -f Makefile.m32 CROSSPREFIX=$HOST- CARES_CFLAG_EXTRAS="$CFLAGS" src/lib/libcares.a > logs/cares.log 2>&1
export LIBCARES_CFLAGS="-I$A/include -DCARES_STATICLIB" LIBCARES_LIBS="-L$A/src/lib -lcares -liphlpapi -lws2_32 -ladvapi32"
rules=$R/aria2-slim.conf
{ read -r version sha url; read -r -a slim; } < "$rules"
archive="aria2-$version.tar.xz"
cd "build/aria2-$version"
if [ ! -e config.status ];then
 ./configure --build=x86_64-pc-linux-gnu --host=$HOST --prefix="$R/build/stage" --disable-dependency-tracking --disable-shared --enable-static --with-wintls --without-appletls --with-libcares "${slim[@]}" ARIA2_STATIC=yes > "$R/logs/configure.log" 2>&1
fi
make -j4 -C src V=1 LDFLAGS="$LDFLAGS -Wl,-Map,$R/proof/link.map" aria2c.exe > "$R/logs/make.log" 2>&1
$STRIP --strip-all src/aria2c.exe -o "$R/out/aria2c.exe"
$HOST-objdump -p "$R/out/aria2c.exe" > "$R/proof/pe.txt"
sha256sum "$R/out/aria2c.exe"
