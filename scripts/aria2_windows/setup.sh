#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export LC_ALL=C HOME="$PWD/tools/home" TMPDIR="$PWD/build/tmp"
mkdir -p "$HOME" "$TMPDIR" tools/sysroot logs build proof out
rules=$PWD/aria2-slim.conf
{ read -r version sha url; read -r -a slim; } < "$rules"
archive="aria2-$version.tar.xz"
echo "$sha  inputs/$archive" | sha256sum -c -
python3 -I - <<'PY'
import hashlib,json,pathlib
items=json.loads(pathlib.Path('inputs.lock.json').read_bytes())['items'].values()
assert {p.name for p in pathlib.Path('inputs').glob('*.deb')}=={i['url'].split('/')[-1] for i in items if i['url'].endswith('.deb')}
for item in items:
 f=pathlib.Path('inputs')/item['url'].split('/')[-1];assert hashlib.sha256(f.read_bytes()).hexdigest()==item['sha256'],f
PY
for x in inputs/*.deb;do dpkg-deb --fsys-tarfile "$x"|tar -xf - --no-same-owner --no-same-permissions -C tools/sysroot;done
tar -xf inputs/c-ares-1.34.9.tar.gz -C build
tar -xf "inputs/$archive" -C build
T=$PWD/tools/sysroot/usr
export PATH="$T/bin:/usr/bin:/bin"
for q in gcc g++;do ln -sf x86_64-w64-mingw32-$q-posix "$T/bin/x86_64-w64-mingw32-$q";done
x86_64-w64-mingw32-g++ --version
ls -l "$T"/x86_64-w64-mingw32/lib/libz* "$T"/x86_64-w64-mingw32/include/windows.h
"build/aria2-$version/configure" --help > logs/options.txt
