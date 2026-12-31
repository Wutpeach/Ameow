# Windows release inputs

The single build entry is scripts/package_portable.ps1. It builds Ameow.exe, AmeowLauncher.exe, ameow-cli.exe, ameow-browser-host.exe and the offline ameow-release.exe, then prepares verified unsigned build inputs and an unsigned plan. Windows 0.5.2 introduced the current layout: signing creates one complete portable ZIP which is also the application-update payload; it no longer creates a single-EXE update ZIP. It never signs or uploads.

Supply the Windows ZIP produced by the [locked aria2 recipe](../scripts/aria2_windows/README.md) with `-Aria2Zip` or the process variable `AMEOW_WINDOWS_ARIA2_ZIP`. The explicit argument takes precedence. Python 3.11+ checks the built application and its notices before unsigned preparation. The input receipt records the archive size and digest without the machine path. The manual Windows workflow cross-compiles on Ubuntu and packages that same run's verified executable with Python 3.12 on Windows.

~~~powershell
./scripts/package_portable.ps1 -Aria2Zip D:/aria2-build/out/aria2c.zip -TargetDirectory D:/AmeowRelease/target -OutputDirectory D:/AmeowRelease/candidate/build
~~~

Use Rust 1.100.1 / Windows x64 MSVC and prepare the locked dependencies for the offline build. The build uses static CRT, separate target/output directories and a fresh output directory. Existing evidence and output are never overwritten.

No approval status, review file, reviewer identity or version Tag is needed to build. The former Gate A/B paths and BuildOnly/ReleasePreparation/PackageMode combination are removed. Local dirty builds may prepare unsigned development inputs; their dirty identity is recorded and they cannot be signed as production releases. For a release, invoke the same script from an independent clean checkout of a definite Commit; leave unrelated development changes alone. A version Tag is checked only when supplied by a Tag-triggered CI run, or at final publication.

The build records Commit/tree, actual source/resource hashes, Cargo.lock, toolchain and binary identities. Inputs and packaging implementation must remain unchanged during compilation and staging. distribution/license-inputs.json pins source hashes and informational obligations, with no approval fields. LICENSE and THIRD_PARTY_NOTICES are mandatory; the generator accepts only the listed sources and fixed output paths. The staged files must match the generated inventory. The staged inventory includes the source commit/tree, dirty state and the original inventory hash without a self-referential hash. Root and version-slot mirrors remain present in the portable ZIP because published 0.5.2 update consumers require them.

The installer verifies every ZIP member but installs only the signed version-slot licenses tree and version-slot LICENSE. Its delivery receipt lists installedMembers separately from omittedRootLicenseMirrors; the extracted packaging payload is not the installed footprint. Upgrade cleanup removes an existing root license mirror only when its bytes match verified ownership records, preserving the complete old version and its required notices. Measure ZIP bytes, installer bytes, extracted logical bytes and installed allocated bytes separately; source text savings alone do not establish a download or exclusive disk-space percentage.

Use the existing offline sign and verify-signed commands, then scripts/package_windows.ps1 for Inno and portable delivery. Empty production roots, test roots, mismatched compiled version/roots, unclean or synthetic production source identity, invalid signatures, altered ZIP/EXE/notices and invalid members remain rejected. The public RFC fixture root is usable only in explicit debug/test builds and yields visibly marked fixture artifacts. It cannot authorize normal Windows delivery.

Production private keys stay outside Git and candidate directories, under the publisher's custody; CI cannot generate or use them. No Authenticode certificate is required by these tools. Actual third-party license/source/attribution and publisher eligibility obligations remain the publisher's responsibility; the inventory records source and material integrity, not license approval.

## Additional Offline delivery

See [Offline inputs, recovery and the separate delivery path](offline.md). The original portable ZIP and application-update assets remain unchanged.

## Signing and delivery

Use a separate clean checkout for the selected application commit. Fetch the locked Windows dependencies before the offline build:

```powershell
cargo +1.100.1 fetch --locked --target x86_64-pc-windows-msvc
```

The build produces `release-build.json`, `ameow-release.exe` and `prepared/`. Check the recorded commit/tree, `dirty=false`, version, platform and compiled production public keys. A tag is not required at build time. Do not mix outputs from different builds.

Use the release tool from that same build to verify the prepared inputs, sign, then verify against an independently trusted public-root copy:

```powershell
& $releaseTool verify $preparedDirectory
if ($LASTEXITCODE -ne 0) { throw 'Prepared input rejected' }
& $releaseTool sign $preparedDirectory $privateKeyPath $signedDirectory $sequence $issued
if ($LASTEXITCODE -ne 0) { throw 'Signing rejected' }
& $releaseTool verify-signed $signedDirectory $trustedPublicRoots
if ($LASTEXITCODE -ne 0) { throw 'Signed input rejected' }
```

Set these variables to the candidate's paths before running the commands. Stop after any nonzero exit; do not continue packaging failed inputs. `$sequence` is a positive integer greater than every previously issued value; never sign different manifests with the same sequence, including local candidates. `$issued` is the current Unix time in seconds; a value more than 300 seconds ahead of the receiving clock is rejected. Manifests have no expiry field. Keep the signing sequence and candidate hashes outside the source checkout.

Reuse the publisher's existing production key. `keygen <private.pk8> <public.hex>` is only for establishing a new signing identity and refuses existing outputs; it writes an unencrypted PKCS#8 key. `import-public <trust-template.json> <public.hex> <new-public-roots.json>` prepares public roots. Only public trust material belongs in the repository. A changed trust root requires matching application, Launcher and release-tool builds; a public key taken from an untrusted candidate is not an independent trust anchor. Keep private keys and backups out of Git, CI, logs, discussions and delivery directories.

Pass the verified signed directory to [Windows delivery](windows-delivery.md). On Apple Silicon Mac, build `ameow`, `ameow-updater`, `ameow-cli` and `ameow-browser-host` and use [package_macos.sh](../scripts/package_macos.sh); Windows delivery commands do not produce a Mac app.

## Release checks

Ameow [0.5.0 is publicly released](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.0). For each subsequent candidate:

- Verify installation, portable startup through the root Ameow.exe launcher, real Ready confirmation, the displayed version and offline notices. Exercise affected update/recovery paths while preserving existing user data and the original candidate.
- Confirm altered inputs are rejected using an isolated copy. Build success and signature checks alone do not prove the native workflow.
- Before publishing, check the destination repository, exact tag-to-build commit and asset hashes. Never move an existing release tag or overwrite published assets. Publish only the named platform assets, not entire build/signing directories.
- After publishing, fetch the real HTTPS update manifest and archive, verify signatures and hashes against the delivered candidate, and check the app's update result. Preserve the source commit, public roots, sequence and delivery hashes. Proposed URLs or a successful upload command do not prove public availability.

Application signing and publication remain explicit publisher operations; CI does neither. Documentation-only commits may follow the application build commit without changing the published binary's identity.

## Dependency review scope

The locked mac 0.1.1 source declares dual licensing without a LICENSE file; the payload includes the official standard text for its declared Apache-2.0 option. The seahash 4.1.0 MIT text comes from upstream's immediate corrective follow-up. Original source declarations, the distinction between locked and supplementary sources, and absent upstream copyright notices remain recorded in [THIRD_PARTY_NOTICES](../THIRD_PARTY_NOTICES.md) and the [source resolution](notices/license-source-resolution.md). Other attribution limits remain in the [dependency inventory](notices/rust-dependency-inventory.json), [MSVC context](notices/msvc-build-context.md) and [runtime acquisition](notices/runtime-acquisition.md); a release does not resolve those disclosures.

The 2026-11-10 dependency review recorded zip 2.4.2 stream/extract/password advisories, rustls 0.23.45 Brotli/session Debug/cache/ECH advisories, and grid 0.18.0 `expand_rows` overflow. That review did not establish their complete trigger paths in the examined application; it was not a claim that the dependencies were vulnerability-free or that alerts were resolved. For a new release, assess the current lockfile, enabled features and actual API use against applicable upstream advisories. Do not treat that historical assessment as approval of a changed dependency graph.

## License material

Open `THIRD_PARTY_NOTICES.html` in `versions/<version>/licenses/` on Windows or
`Contents/Resources/licenses/` on macOS. The static page has no scripts or remote
assets. Components link to local text anchors. Identical terms are stored once,
with each attribution and exception retained. Source links for tools acquired
separately use the runtime manifests. Ameow MIT and the browser extension's
LICENSES.txt remain separate. The pinned Mac aria2 archive retains its upstream
COPYING and AUTHORS members unchanged.

`scripts/package_notices.py` checks the inputs and builds one page per platform
before signing. The pinned Extractor 0.1.1 notice is an input only. Its 72 shared
references and both extra texts resolve in the same HTML page. Recheck the
mapping before updating the Rust table or the Extractor input. Windows retains the mandatory Markdown pointer and hashed JSON
index. The 0.5.2–0.5.4 update readers require matching root and version-slot
members in the portable ZIP. The installer skips the root license mirrors.

`rust-notices.txt` and `rust-macos.txt` are engineering inputs. When dependencies
change, compare `cargo tree --locked --target aarch64-apple-darwin -e normal,build`
on Apple Silicon with the Windows inventory. Update `windowsOnly` and the Mac
supplement from the native graph. Cross-target queries can miss build tools.
Recheck crate licenses, COPYRIGHT/NOTICE, upstream supplements, all shared text
IDs and both input manifests. Test the page with `python scripts/test_compact_licenses.py`.

`distribution/notices/license-compaction-inputs.json` pins the original source
bytes. Reproduce or check the generated material with Python 3.11 or later:

```powershell
python scripts/compact_licenses.py --write
python scripts/compact_licenses.py --check-graph
python -m unittest discover -s scripts -p test_compact_licenses.py
```

The generator verifies each original dependency license body against its SHA256,
keeps component mappings and every non-whitespace word in order, and converts the
standard library's official HTML into plain text while retaining notices, source
links and complete licenses. It rejects changed inputs, missing bodies and unknown
HTML tags. `--check-graph` additionally compares Windows x64 normal/build graph
membership, source identities and literal license declarations with offline Cargo
tree/metadata; it does not compile. The generator also checks inventoried package
identities/checksums and license archive checksums against Cargo.lock.

After intentional lock/source updates, recheck that selected graph and its source
checksums before refreshing the lock pin. A change to all-platform or development
dependencies alone does not establish a missing Windows distribution dependency.
Verify changed license-source archive/member bytes or pinned upstream material,
retain supplementary-source disclosures, and record declarations as supplied
(including legacy `MIT/Apache-2.0` spelling). Then refresh the inventory and source
manifest, regenerate, update `distribution/license-inputs.json` hashes, and rerun
the graph check and compact-license tests together. Updating only the lock digest
does not establish that this audit is current.

The full dependency/source JSON inventory, raw standard-library HTML and provenance,
MSVC host context and separately acquired runtime review remain in the matching
source commit. They are engineering audit records; the payload still includes all
named offline license/copyright material. Separately acquired Windows runtime
executables are not silently added to the application package.

Do not remove root material mirrors in isolation: the real 0.5.2 consumer requires
those alongside the immutable version-slot files. Material slimming changes the
contents of both sets and retains their signed membership. Report ZIP compressed
data and total ZIP bytes, installer bytes, extracted logical bytes and installed
allocated bytes separately after final package checks; none can be inferred from
another. Existing published assets are immutable.
