# Downloader recommendation updates

Downloader Updates checks official stable yt-dlp releases daily at **00:23 UTC
(08:23 Beijing)** and through `workflow_dispatch`. Windows x64 uses the official
`yt-dlp_win.zip` directory distribution. Apple Silicon keeps the official `yt-dlp`
zipapp and managed Python. Gallery-dl is removed from the product and this updater.
Runtime selection, installed tools, user data, extractor policy, Python, Deno and
other component pins retain their existing behavior.
Runtime ownership, migration and cleanup are described in
[Windows managed yt-dlp directory runtime](windows-yt-dlp-runtime.md).

## Verification and delivery

`scripts/downloader_updates.py` reads the official yt-dlp GitHub release API.
Numeric stable versions are required; drafts, prereleases, malformed metadata
and downgrades fail. An unchanged version and archive layout produce `no_change`,
no summary and no artifact, without downloading binaries. A same-version legacy
EXE recommendation still requires a verified layout change. Both platform bridge
gates must pass even when the recommended version is unchanged.

The checker reads the Windows and macOS aria2 bridges' exact reviewed allowlists in
`src/download/adapters/yt_dlp/aria2.py`. An unreviewed engine fails with
`E_COMPATIBILITY`, preventing silent loss of acceleration in new recommendations.
Adding a version requires upstream private-interface review and actual managed
aria2 transfer verification. Unknown engines still fall back to native at runtime.
Windows and Apple Silicon macOS independently approve 2026.11.23 and 2026.12.12.
The Mac 2026.12.12 approval uses the managed Python/official zipapp, pinned arm64
aria2, product progress bridge and cancellation driver with owned HTTP fixtures.
An approval present on only one platform still fails with E_COMPATIBILITY,
retaining both recommendations without a candidate artifact.

Updates require all these checks:

- Verify `SHA2-256SUMS.sig` against the existing pinned RSA modulus/fingerprint
  with RSA PKCS#1 v1.5/SHA-512. Downloaded keys never become trust anchors.
- Verify full signed hashes and sizes for the Windows ZIP and Mac zipapp. The
  component digest and size identify the **ZIP**; `files[0].sha256` identifies
  the **launcher**, a different digest.
- Derive every regular Windows member. The launcher comes first, then all
  `_internal/...` files in exact ASCII order, each with its own digest and exact
  forward-slash archive path. Only the launcher has a version probe. Missing
  dependencies, unsafe paths, aliases, links, collisions, unexpected root files
  and missing bundled licenses fail closed.
- Read bundled EJS and Python/Deno minimums; retain the fixed Mac pins/layout.
- Extract the full Windows tree and probe its entry once. On Apple Silicon,
  verify the fixed Python archive/interpreter, then run the official zipapp.
- Regenerate the candidate on Ubuntu. Exact before/after bytes must match both
  native job digests; focused unit checks precede publication. Bot PRs need not
  trigger CI, so these checks precede the writer. PR native jobs also validate
  the exact pins with `--validate-current` when discovery would find no change.

Version probes prove startup and reported versions, not full download coverage,
account access, all sites, older macOS compatibility or user acceptance. Actual
directory migration, transport, ownership and cancellation require additional
runtime/lifecycle and managed media checks. These jobs do not build/install Ameow.

Public HTTP 403, 408, 425, 429, 500, 502, 503 and 504 receive at most three
attempts from the same original allowlisted URL, with at most five seconds per
retry wait. Logs contain only initial host, status and attempt. HTTPS, redirects,
sizes and hashes remain checked. Signature-file HTTP failure is `E_DOWNLOAD`;
invalid signatures are `E_SIGNATURE` and never retried. Persistent failure is a
nonzero red run without a candidate.

## Candidate and writer boundary

The generator can change only:

- `assets/runtime-manifest.json`
- `src/download/macos-runtime-manifest.json`
- `distribution/notices/runtime-acquisition.md`
- `src/download/macos-runtime-notice-inputs.md`
- `assets/runtime-notices.md`
- `distribution/macos-license-inputs.json`

It preserves other components and historical provenance. The digest binds all
allowlisted before/after bytes, including unchanged files. Native checkout uses
LF without automatic conversion; retained metadata preserves its byte convention.

Only a verified update retains `downloader-candidate-<yt_version>`, containing
`candidate.patch`, `candidate.json`, `result.json` and `validation.md`. This
single-version artifact replaces the historical two-downloader name. Consumers
must read the `versions` map instead of parsing artifact names.

Only the writer on `main` in `Wutpeach/Ameow` requests `contents:write` and
`pull-requests:write`; normal jobs use `contents:read`. The built-in Actions token
creates or refreshes one PR on `automation/downloader-updates`, without force
pushes, approval or auto-merge. If main advances or write permission is absent,
retain the verified candidate with an explicit reason. Do not claim a PR until
creation or lookup succeeds. Identical publication preserves bytes/timestamps; a
differing existing payload fails without overwriting it.

## Machine result and notifications

Schema **1** includes `status`, `versions`, `notification_key`, `validation`,
`pr_url` and `reason`. Status is `no_change`, `candidate`, `pr_opened` or `failed`.
`versions` now contains only `yt-dlp`. Candidate and opened-PR results share an
update key for the target version. Failure keys bind parsed versions plus a
stable `E_*` code, excluding paths, subprocess text and transient HTTP details.
Reasons contain the code and exception category.

The artifact's `result.json` precedes the writer. The named writer step exposes
final `status`, `notification_key`, `versions`, `pr_url` and `result_json` as job
outputs, and writes final JSON/PR URL to its summary.

Only the default branch's **Downloader
Updates** workflow is an upgrade event source. PR `--validate-current` candidate
logs are validation, not pending upgrades. `no_change` stays silent; deduplicate
updates and failures by `notification_key`. No external notification automation
is created by this workflow.

## Local entry points

Workflow Python is 3.13 with `cryptography==46.0.7` and `PyYAML==6.0.3`.

```sh
python -B scripts/test_downloader_updates.py
python -B scripts/test_pr_checks.py
python -B scripts/downloader_updates.py check --validate-current --platform windows
python -B scripts/downloader_updates.py check --validate-current --platform macos
```

Use each native check on its matching platform. Daily discovery omits
`--validate-current`. `finalize` requires matching independent native digests
before artifact publication. `open-pr` is reserved for the workflow writer.

## Per-iteration runtime review

Review managed downloader components for every application iteration. The daily
workflow above continues to update only reviewed yt-dlp recommendations; it does
not automatically change Python, Deno, FFmpeg or aria2 pins or workflow permissions.

1. Read both platform manifests and the existing publisher channels. Compare
   official stable release notes, supported systems, license/source material and
   the exact binary packages actually available from those channels. Record a
   reason for each upgrade or retention. Avoid prereleases, rolling URLs, silent
   provider changes and unnecessary Python-series migrations.
2. Verify archive length and published digest under the existing component trust
   rules, then verify each selected executable. Keep the archive and member
   digests distinct. yt-dlp additionally requires the existing pinned-key signed
   checksums, complete Windows inventory and independent platform bridge approvals.
3. For a changed Mac Python package, verify the entire extracted tree and update
   PYTHON_TREE_SHA together with the archive/interpreter pins. Preserve path,
   link, size, identity and persistence checks. Compare actual CPython, pip and
   vendored license bodies; update provenance and macos-license-inputs.json hashes.
4. Run the actual pinned yt-dlp, bundled EJS and managed Deno together with an
   owned offline JavaScript input. A version probe alone is insufficient. Check
   retained explicitly supported yt-dlp versions too. On Mac use the actual
   managed Python and arm64 tools; inspect deployment targets and library closure.
5. With the selected FFmpeg/ffprobe, generate owned video and test-tone tracks,
   probe them, merge them and fully decode the result. Compare decoded streams
   to the inputs. Keep settings, media, caches and processes task-owned; no real
   account/site content is required for these dependency checks.
6. Run affected updater and routing tests. Confirm candidate generation preserves
   other component pins, user selection and native fallback rules. Record exact
   inputs, native receipts, untested systems and notice/source gaps. Deliver a
   composable increment; application versions, integration and publication remain
   separate authorized steps.

For the 0.6.0 preparation on 2026-12-28, the selected Deno is
[2.9.10](https://github.com/denoland/deno/releases/tag/v2.9.10) on both platforms.
Mac Python remains 3.13.18 using the same publisher's
[20261201 install_only build](https://github.com/astral-sh/python-build-standalone/releases/tag/20261201),
which refreshes native dependencies including OpenSSL 3.5.10 before later
shared-extension layout changes. Bundled EJS remains paired with its yt-dlp release.
FFmpeg/ffprobe stay at 9.0.2: the current Gyan and Martin Riedl stable channels
provide 9.0.2 and 9.1, but no fixed 9.0.3 packages were found. No necessary benefit
was established for a 9.1 migration in this iteration. aria2 remains owned by its
separate transport validation task. These choices do not change user-selected
versions or constitute a release.
