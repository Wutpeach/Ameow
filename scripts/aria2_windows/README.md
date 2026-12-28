# Windows x64 aria2 1.37.0 slim2

This is a separate, optional GPL-2.0-or-later executable inside the matching Ameow application. No separate component release, version selection, background service or runtime download is required. The app supplies a single ZIP to its managed cache on demand. The launcher, portable and installer formats and the application's update trust roots stay unchanged.

## Rebuild the unmodified releases

Use Windows x64, Python 3.12 with zlib, curl.exe, PowerShell 7 and WSL Ubuntu 24.04 amd64 named Ubuntu. The host needs bash, make, coreutils, python3, tar, xz, dpkg-deb and the normal Ubuntu host libraries. Work on a local drive in a fresh absolute path without spaces. In a checkout use scripts/aria2_windows. In the application source supplement use windows. From that directory run:

    $work = 'D:/fresh-aria2-build'
    python -B recipe.py stage $work
    Push-Location $work
    wsl.exe -d Ubuntu --exec /bin/bash setup.sh
    pwsh -NoProfile -File ./build.ps1
    Pop-Location
    python -B recipe.py package $work

Check each exit code before continuing. The optional stage argument --cache points to a directory of previously downloaded files by their original names. Stage prefers that cache, then the supplement's upstream/ directory, then the fixed HTTPS locations. It verifies all inputs before extraction. The nine locked Ubuntu binary packages are unpacked to a private sysroot, never installed. The build uses four jobs, the shared Windows build mutex and lower priority. No patches are applied to aria2 or c-ares. The c-ares build uses the shipped Makefile.m32. Deprecated APIs used by 1.37.0 remain supported in this pin. See build.sh, logs/configure.log, proof/link.map and proof/pe.txt in the build directory. The compiler date is normalized. Host packages, WSL and Python/zlib are not a hermetic build environment. Never repin unreviewed rebuilds automatically.

The corresponding-source supplement shares upstream/aria2-1.37.0.tar.xz between Mac and Windows. Both builds read aria2-slim.conf. The Mac script in the supplement uses the local tarball after checking the same digest. Future Mac component archives include the rules beside the script. Windows also uses upstream/c-ares-1.34.9.tar.gz and the exact Ubuntu archives in windows/dependencies/packages. These include .dsc, orig and Debian source archives, including Ubuntu base GCC and binutils, not just the MinGW wrappers. They contain the distribution patches, build rules, installation scripts and upstream license texts. For each .dsc use dpkg-source -x in a fresh directory with its companion archives. Build base packages before wrappers following debian/rules and Build-Depends at the versions in sources.lock.json. The GCC original archive contains gcc-13.2.0.tar.xz. This recipe rebuilds the executable with the pinned compiler binaries, not a bootstrap of the entire host OS or compiler. Validate dependencies offline from windows/dependencies with Python 3.11+, an existing gpgv and the Ubuntu archive signing fingerprint F6ECB3762474EDA9D21B7022871920D1991BC93C:

    python -B scripts/collect_sources.py --verify
    python -B scripts/materialize_sources.py --extract
    python -B scripts/materialize_sources.py --verify

The link map includes libaria2, libcares, libz, libgcc, libgcc_eh, libstdc++, libpthread, libmingw32 and libmingwex plus Windows import libraries. WinTLS uses Windows trust. Text cookie jars, async DNS, HTTP(S), GZip and message digests are retained. SQLite browser import, BT, Metalink, SFTP, XML-RPC and WebSocket are omitted. No RPC server is enabled. See NOTICE.txt and GPL-3.0.txt in the supplement and the application notices.

## Integrate and check

From the application root set the process environment variable AMEOW_WINDOWS_ARIA2_ZIP to the absolute path of out/aria2c.zip before Cargo build or test. Confirm both the ZIP and executable against assets/runtime-manifest.json. The build checks the archive before embedding. A source checkout without the input may still use native HTTP. An explicitly incorrect input fails the build. A distribution build must supply the verified input. Check the actual versioned application member before shipping. Use the same app and its original manifest for rollback. Never replace files in an existing cache. A prior build with the same version string has a different member hash and can be reused only by its matching build.

Set AMEOW_ARIA2_PACKAGES to a directory containing the pinned official build1 ZIP from assets/test/aria2-windows-build1.json in the application checkout for the ignored transition test. Run cargo test --locked --lib same_release_upgrade_offline_rollback_and_repair -- --ignored. For the controlled dev-tools queue see scripts/test_aria2_slim_queue.py. No real account or web site is required.

Prepare the shared source supplement with recipe.py sources WORK --output NEW.zip from this checkout. WORK/sources contains the pinned dependency source set, including its lock, three original provenance snapshots (not active build rules), indexes, verifier and package archives. WORK/inputs contains the locked upstream source tarballs. Run python -I -B check_sources.py NEW.zip against the final supplement and python -I -B check_app.py VERSION_DIRECTORY against the versioned app directory. Supply this supplement alongside the same Ameow version, and review the actual source and application hashes together before distribution. Do not create an independent component release.
