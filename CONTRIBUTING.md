# Development

Use the repository root for Rust work. `rust-toolchain.toml` pins Rust 1.100.1. Windows x64 uses MSVC and requires Visual Studio C++ Build Tools and the Windows SDK. Apple Silicon Mac development requires Xcode development tools. The declared Mac minimum is macOS 13; native testing covers macOS 26.3 / arm64, not every older supported system. Intel Mac, Universal, and Linux are outside the current distribution scope.

- `src/`, `tests/`, `examples/`: application, contracts and development probes.
- `assets/`: embedded brand assets, fonts, trust material and runtime manifest.
- `distribution/`: license material and release packaging guidance.
- `scripts/`: retained native validation/capture tools and packaging entry.
- `site/`: independent Astro/Starlight site and lockfile.
- [Engineering guides](docs/README.md): preview tools and platform packaging.
- [Ameow execution and delivery Skill](.agents/skills/ameow-release-prep/SKILL.md): project execution, public documentation, experience acceptance and release preparation.
- [Development CLI](docs/developer-cli.md): isolated finite runs, offline scenarios, evidence and tool replacements.

## Daily checks and validation before a tag

For every application iteration, review managed downloader dependencies using
[the runtime refresh procedure](docs/downloader-updates.md#per-iteration-runtime-review).
Record both upgrades and justified retentions, and validate the actual paired
platform assets before changing recommendations. The daily yt-dlp workflow keeps
its narrower scope.

Windows builds use the Windows SDK's `fxc.exe` to compile GPUI shaders at build time, including the ordinary development profile. GPUI finds the installed SDK automatically or accepts `GPUI_FXC_PATH` for a specific SDK compiler.

Run `python -B scripts/pr_checks.py --base main` with Python 3.11+ to check your changes, including untracked files. The PR workflow uses the same command against the merge commit's first parent. License checks fetch locked Windows dependencies without compiling them.

Use `python -B scripts/pr_checks.py --base main --ci-scope` to preview Windows and native job selection from any platform. The Ubuntu scope job explains skips. Docs alone skip compilation, and site-only PRs use Deploy Docs for the build. External contributions use the same read-only PR checks. New pushes cancel superseded checks on the same PR.

On Windows the selector groups exact library, desktop and integration tests in a single Cargo invocation. Alongside queue, installation, Notes and capture checks, adapter changes cover Weibo dispatch, pin changes cover same-timestamp damage, and mascot code, tests and SVGs select pixel comparisons. Shared build inputs select all these groups. Missing, ignored or failing required cases fail the check. Keep exact names in sync when renaming tests.

Work incrementally and push independently reviewable batches when authorized. PRs restore compatible main dependency caches without saving their own. The manual main check seeds the development cache. Packaging uses a separate cache for delivery fixtures and static CRT builds. Keep the standard hosted runners and free storage limits. Daily component checks and path-based Pages deployment remain independent.

Add focused tests for affected behavior and measure performance fixes. Group local builds around stable changes. Use the root `main` checkout and shared `target` for user acceptance. Prepare a package only for installation or release.

Use isolated settings, output folders and caches for live checks. Ordinary startup can download components. For offline tests, seed a matching cache and restrict fallback only in the test process. Use `AMEOW_PROCESS_EVIDENCE_ROOT` for per-run process evidence and `AMEOW_RUNTIME_TEST_ROOT` for tests requiring a genuine tool cache. Record skipped cases separately. Synthetic input cannot establish physical input, display timing or user acceptance.

For a stable pre-tag candidate, coordinate an idle local build slot, then run `python -B scripts/release_checks.py` from the root with the usual shared Cargo target, Node/npm, Python 3.11+, PyYAML and cryptography (versions in pr-checks.yml). It runs low-priority checks serially with four Cargo jobs, including `cargo test --locked --no-fail-fast`, dev-tools, a locked extension install/build/test and release script tests. The install refreshes browser-extension/node_modules. Review the final failures and skips, including checks requiring packages or native fixtures. Fix and retest affected cases first, then consolidate confirmation. Verify affected Windows and Mac workflows separately.

Once the user says they are ready to create a tag, stabilize and push the intended changes to `main`, record its full SHA, then manually run **Rust Windows** (`.github/workflows/rust.yml`) on `main` once before creating the tag:

```sh
gh workflow run rust.yml --ref main
```

The Windows tests run alongside aria2. Packaging waits for both, checks their source SHAs, downloads the exact artifact from that run and verifies the pinned member size and digest. At the next normal release, compare representative PR durations, cache hits and bytes saved, time to first failure if any, job start times and artifact provenance against the previous runs. Retry only after failure or a candidate change.

Record the resulting run URL and verify that it belongs to this repository, uses `workflow_dispatch` on `main`, has the exact candidate `head_sha`, and finishes with `completed` / `success`. This workflow retains the complete Windows Rust, extension, unsigned release-input and controlled delivery checks. Run the other applicable release checks at this preparation point too; the Windows workflow does not establish Mac or native/user acceptance. Publication still requires explicit authorization.

If a check requires a fix, rerun affected checks during the repair and consolidate any full rerun after the candidate is stable. Before tagging, the complete CI receipt must match the final candidate SHA. Keep every result tied to its actual source and scope: an unrun check or an older commit's success is not PASS for the new commit. **Deploy Docs** keeps its existing automatic site build/deployment triggers.

## Local builds on a daily-use computer

Keep everyday applications responsive. For agent/task-initiated builds, checks, tests and packaging, run one heavy operation at a time per machine, use four Cargo jobs and lower only the build process priority. Coordinate with other tasks before starting; wait for an existing build to finish. These local commands do not change CI settings.

The user Cargo configuration (`%USERPROFILE%/.cargo/config.toml` on Windows, `~/.cargo/config.toml` on Mac) can set this default for ordinary `cargo run` too:

```toml
[build]
jobs = 4
```

Preserve all other configuration and back up the original bytes and permissions before editing. This applies to subsequent Cargo invocations, including other projects using that user configuration; already running builds keep their settings. Command-line `--jobs`, `CARGO_BUILD_JOBS` and nearer Cargo configuration can override the default. Four jobs limits Cargo concurrency, not four CPU cores or a fixed CPU percentage. The linker and individual tools may still use multiple threads. If linking still disrupts daily use, first identify the active linker and then consider a local linker-specific thread limit; do not change compiler flags, profiles, caches, affinity or power settings preemptively.

On Windows, use an independent PowerShell process that sets its own priority before starting Cargo. The parent terminal and later application launches keep their normal priority. Run from the repository root:

```powershell
powershell -NoProfile -Command '
    $ErrorActionPreference = [System.Management.Automation.ActionPreference]::Stop
    [Diagnostics.Process]::GetCurrentProcess().PriorityClass = [Diagnostics.ProcessPriorityClass]::BelowNormal
    cargo check --locked --bin ameow --jobs 4
    exit $LASTEXITCODE
'
```

For a targeted check or test, replace the Cargo lines with the narrow command needed and keep the exit-code check. To build and then run the app at normal priority:

```powershell
powershell -NoProfile -Command '
    $ErrorActionPreference = [System.Management.Automation.ActionPreference]::Stop
    [Diagnostics.Process]::GetCurrentProcess().PriorityClass = [Diagnostics.ProcessPriorityClass]::BelowNormal
    cargo build --locked --bin ameow --jobs 4
    exit $LASTEXITCODE
'
if ($LASTEXITCODE -ne 0) { throw "Build failed" }
./target/debug/ameow.exe
```

On Mac, use `nice` for each build operation, then launch the application from the normal parent shell after a successful build:

```sh
nice -n 10 cargo check --locked --bin ameow --jobs 4

nice -n 10 cargo build --locked --bin ameow --jobs 4 &&
./target/debug/ameow
```

Do not put `cargo run` or an application launch inside the lower-priority shell or `nice` command: the application would inherit the build priority. For local npm builds or other packaging tools, put the build command in the same Windows child shell, or prefix it with `nice -n 10` on Mac. Start any persistent preview or user application separately at normal priority. Background helpers must stay hidden and be waited for or cleaned up.

A Cargo executable is a development entry; the new Windows 0.5.2 distribution layout starts through the root `Ameow.exe` launcher, while Finder startup, system login items, and full-app updates on Mac use `Ameow.app`. Build `ameow`, `ameow-updater`, `ameow-cli`, and `ameow-browser-host` using the same reduced-priority commands before using [package_macos.sh](scripts/package_macos.sh); see the [developer manual](https://wutpeach.github.io/Ameow/en/docs/developer/) for platform and data-path details.

Run the narrowest relevant test first. Genuine runtime/media tests are explicitly ignored by default and require their documented inputs; ignored is not PASS. Native UI changes require running the affected workflow. Existing accepted evidence can be reused when its source and behavior remain applicable.

The optional aria2 transport uses pinned platform inputs. See [aria2 runtime](docs/aria2-runtime.md) for the Apple Silicon source build and the optional third archive argument to scripts/package_macos.sh. The packager checks both archive and member identities before bundling it. Omitting it keeps the development App's native transfer path available.

Optional Windows screenshot tools need Python, Tk and Pillow; see [UI_REGRESSION.md](scripts/UI_REGRESSION.md). They can move the real pointer and should run only on their owned process. Preserve accepted executables with a separate target/output directory. They are development tools, not product acceptance or cross-platform proof.

The Windows build entry prepares unsigned release inputs; signing and publication are separate:

```powershell
powershell -NoProfile -Command '
    $ErrorActionPreference = [System.Management.Automation.ActionPreference]::Stop
    [Diagnostics.Process]::GetCurrentProcess().PriorityClass = [Diagnostics.ProcessPriorityClass]::BelowNormal
    $env:CARGO_BUILD_JOBS = 4
    & ./scripts/package_portable.ps1 -TargetDirectory D:/task/ameow-target -OutputDirectory D:/task/ameow-build-evidence
    exit $LASTEXITCODE
'
```

Use separate build and output paths outside the source checkout when preparing release inputs; ordinary local builds reuse the existing target. Full packaging and signing steps are in [distribution/packaging.md](distribution/packaging.md) and [Windows delivery](distribution/windows-delivery.md). Mac packaging uses `nice -n 10 ./scripts/package_macos.sh <executable> <new-app-path>` on an Apple Silicon Mac, after building its inputs as above. Verify each release candidate's identity and affected workflows. Windows Rust CI runs manually before tagging; Pages builds/deploys automatically as described above. Neither publishes application releases.

Keep application build identity separate from later documentation-only commits. After publication is authorized, publish the approved application tag/release and its matching assets before merging download-link changes; a site change on `main` deploys Pages. A draft pull request builds the site without deploying it. Check public asset availability after release; proposed URLs and successful builds do not establish availability.

The browser extension has a maintained Popup workbench at http://127.0.0.1:4322/.
In the native Gallery, choose **扩展 Popup → 打开预览** to start or reuse the
current checkout's service and open the workbench. Gallery only stops a service
it started. Node.js and the extension dependencies must be installed.
You can also start it from the repository root:

    npm --prefix browser-extension run preview

It loads current Popup sources at actual dimensions with selectable synthetic
states, themes and languages. See the [Popup preview guide](browser-extension/preview/README.md)
for use and checks.

Building the documentation site requires Node >=22.23.4. Use `npm ci --prefix site`, `npm --prefix site run dev` or `npm --prefix site run build`; no root Node package is needed.

Keep development discussions and delivery results in the relevant Issue/PR. Use a separate task directory or the ignored root `evidence/` directory for temporary validation output; `docs/` holds maintained engineering guides. Historical reports describe their original candidates and environments. Preserve unrelated working changes, user data and existing release assets.
