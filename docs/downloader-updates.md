# Downloader recommendation updates

Downloader Updates checks official stable releases daily at 00:23 UTC and through workflow_dispatch. It updates the pinned recommendations for Windows x64 and macOS Apple Silicon. It leaves runtime selection, installed tools, user data, extractor policy, Python, Deno, and gallery dependency pins unchanged.

## Verification and delivery

The Python entry is scripts/downloader_updates.py. It reads yt-dlp's GitHub release API and gallery-dl's Codeberg release API. Versions must be numeric stable releases. Drafts, prereleases, malformed metadata, and downgrades fail the run.

Public upstream HTTP 403, 408, 425, 429, 500, 502, 503, and 504 responses receive at most three attempts from the same original allowlisted URL. Retry waits use a short backoff or Retry-After, capped at five seconds per wait. Redirect, HTTPS, size, and hash checks remain in force. Each failed HTTP attempt logs only the initial upstream hostname, HTTP status, and attempt count to stderr. Persistent HTTP failure still fails the run. Invalid signatures and hash mismatches are never retried. A failed signature-file download is E_DOWNLOAD; E_SIGNATURE identifies the cryptographic verification step.

An unchanged recommendation produces status no_change, no step summary, and no candidate artifact. The daily check reads release metadata without downloading native assets in this case.

A newer release requires all of these checks:

- Verify the signed upstream SHA-256 lists against the existing RSA moduli and fingerprints used by src/download/release_signature.rs. No downloaded public key becomes a trust anchor.
- Verify complete download sizes and signed hashes for the Windows yt-dlp and gallery-dl executables, the Mac yt-dlp zipapp, and the universal gallery wheel from PyPI. The wheel must also match the PyPI hash and size.
- Check the gallery wheel's Python requirement and active dependency requirements against the fixed Mac closure. Optional extras remain disabled. A changed gallery license requires manual notice review.
- Read the bundled EJS version and yt-dlp's declared Python and Deno minimums. Reject incompatible fixed runtime pins.
- Run actual candidate version probes on Windows and Apple Silicon. Both downloaders receive --ignore-config on both platforms. The Mac check downloads the fixed Python archive and all six exact wheels, then runs the original app launcher and entry with their unchanged hashes.
- Regenerate the candidate independently on Ubuntu. Its exact before and after bytes must match the candidate digests from both native jobs. Run the focused Python unit checks before publishing.

The native probes establish executable startup and reported versions. They do not establish account access, site coverage, older macOS compatibility, or complete license and corresponding-source coverage. They do not build or package Ameow.

The candidate artifact is named downloader-candidate-<yt_version>-<gallery_version>. It contains candidate.patch, candidate.json with exact allowlisted file contents, result.json, and validation.md. Failed verification is a nonzero red run. No artifact or recommendation edit is published from a failed verification.

The writer job then creates or reuses one PR on automation/downloader-updates. Every successful update refreshes that PR's version claims and validation body through a body file. Only this job requests contents:write and pull-requests:write. The normal jobs use contents:read. The writer runs only on main in Wutpeach/Ameow. It uses the built-in Actions token, preserves branch history without force pushes, and never approves or merges a PR. If main has advanced, it retains the candidate for a later run. If PR write permissions are unavailable, the run retains the validated candidate and reports the reason without pretending that a PR exists.

Bot-token PRs might not trigger PR CI. The daily workflow therefore completes native checks before it can create a PR. The existing Pull request checks workflow also selects Windows and Apple Silicon probes for relevant changes. Those PR probes verify the exact currently pinned versions even when daily discovery would report no_change. Current validation checks the outer asset identity, every downloader file record's name, archive path, probe, nested hash and version, the original Mac launcher hash, and the baseline gallery.whl pin. PR jobs cannot write or publish candidates.

## Candidate file boundary

The generator can change only these files:

- assets/runtime-manifest.json
- src/download/macos-runtime-manifest.json
- src/download/macos_gallery.rs, only the baseline gallery.whl entry
- distribution/notices/runtime-acquisition.md, only its current yt-dlp row and gallery-dl paragraph
- src/download/macos-runtime-notice-inputs.md, only current gallery and downloader provenance
- src/download/macos-runtime-licenses.txt, only the gallery version header when the license body is unchanged
- distribution/macos-license-inputs.json, the hashes of the two changed notice sources

Historical examples remain intact. The candidate includes unchanged allowlisted files too, so its digest binds the complete recommendation and notice context. Checkout uses LF without automatic line-ending conversion on both native runners, so the same inputs produce the same exact bytes.

## Machine result

RunResult has schema, status, versions, notification_key, validation, pr_url, and reason fields. Schema is 1. Status is no_change, candidate, pr_opened, or failed. Versions maps yt-dlp and gallery-dl to validated numeric version strings.

The deterministic notification_key groups candidate and pr_opened results by their target version pair. A permission fallback retains that same update key. Failed results retain every target version successfully parsed before the failure. A failed key includes the target versions and a stable failure code, so temporary paths and subprocess command strings cannot create duplicate failure notifications. Reason contains the code and exception category, such as E_SIGNATURE: InvalidSignature or E_PROBE: CalledProcessError. The codes distinguish metadata, recommendation, download, signature, asset, compatibility, generation, current manifest, probe, validation, publication, and PR failures.

Validation records completed checks. pr_url is present only after a real PR creation or lookup succeeds. A denied writer retains status candidate and includes a reason. The artifact's result.json describes the validated candidate before the separate writer runs. The named writer step exposes status, notification_key, versions, pr_url, and result_json as writer job outputs. Its step summary also includes the final result and any PR URL. Notification delivery belongs to the main chat.

## Local entry points

Python 3.13 runs the workflow. The validation dependencies are pinned to cryptography 46.0.7, packaging 26.1, and PyYAML 6.0.3. Signature verification uses cryptography's established RSA PKCS#1 v1.5 and SHA-512 implementation with the same narrow OpenPGP packet subset as the app.

Run unit checks without a Rust build:

    python -B scripts/test_downloader_updates.py
    python -B scripts/test_pr_checks.py

Check current pinned native assets on the matching platform:

    python -B scripts/downloader_updates.py check --validate-current --platform windows
    python -B scripts/downloader_updates.py check --validate-current --platform macos

Daily discovery uses check without --validate-current. Finalize accepts the independent Windows and Mac candidate digests and writes the artifact directory only after they match. Repeating an identical publication in the same directory leaves its bytes and timestamps unchanged. A differing existing payload fails without overwriting it. Open-pr is reserved for the isolated workflow writer job.
