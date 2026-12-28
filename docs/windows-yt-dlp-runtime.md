# Windows managed yt-dlp directory runtime

Windows x64 acquires the official `yt-dlp_win.zip`. The component's size and
SHA-256 describe the signed archive; the first file record describes the
`yt-dlp.exe` launcher. Every regular `_internal` member has a separate digest,
including Python, extension modules, certificates and third-party licenses.
The archive is not repacked and no custom Python distribution is installed.

## Preparation and trust

Recommendations are embedded in `assets/runtime-manifest.json`. Online selected
versions authenticate the upstream checksum list with the existing pinned key
before deriving the same full member model from the official archive. The daily
recommendation generator uses the same asset and rejects layouts the application
cannot install. See [Downloader Updates](downloader-updates.md).

Archive names are bounded canonical ASCII paths. Windows aliases, unsafe names,
links/reparse entries, ambiguous ZIP headers, duplicate files or directories and
unlisted loader files are rejected. Package and launcher hashes are independent.
Only the launcher is probed, once per cold preparation, with configuration and
external plugins disabled. Dependency files are never executed as probes.

Preparation uses the existing serialized transaction and a new immutable sibling
directory. Every extracted file is synced before the complete marker is
published without replacement. Installation receipts retain file and parent
directory stamps. Cold reopening authenticates file contents; receipt metadata
alone cannot authorize a changed dependency.

A live lease holds the launcher, dependencies and parent directories against
replacement. Windows change notifications trigger a name inventory check when
the tree changes. Normal calls on the same reliable lease do not rehash or
enumerate the complete tree. Replacing the complete directory requires a new
lease; no background process or per-download runtime copy is introduced.

## Legacy caches and selection

The previous official standalone EXE cache has a different identity, even when
the version number matches the new directory package. It is never overwritten
in place. A successful migration publishes the new directory and leaves a live
old lease usable. Failed or cancelled preparation does not rewrite the old
cache, selection or user data.

The last compiled standalone pins can be reused offline. A non-recommended
selected version additionally requires its existing valid signed release proof.
During ordinary startup, a failed directory preparation can retain an already
verified same-version standalone lease only when the active selection still
matches, cancellation is clear and all started probes have confirmed resource
release. A leftover ZIP cannot disable this fallback. An explicit update, proof
repair or invalid signature does not take this recovery path.

Unknown selected versions retain the existing version-selection rules and
native HTTP fallback when their private aria2 bridge has not been reviewed.
The Windows bridge explicitly supports 2026.11.23 and 2026.12.12. Its version
probes and transfer policy are unchanged. Mac retains managed Python and the
official zipapp; its independent native bridge checks also approve exactly
2026.11.23 and 2026.12.12. Both platforms keep the existing applicability rules
and native fallback for unreviewed engine versions.

## Reclamation and uninstall

The existing ownership-checked lifecycle recognizes validated historical
directory inventories. Reclamation requires a closed tree and verified
replacement coverage. It does not infer that a directory launcher replaces a
unique standalone rollback cache merely because the version strings match.
An active lease, changed file, unknown member or unsupported receipt prevents
automatic retirement. Current, previous, pending and trial protections remain.

Uninstall removes only declared files whose digests still match, then declared
empty parents from deepest to shallowest. Unknown files remain. A held member
preserves the complete marker and cleanup retry information. Parent paths are
validated and protected against reparse substitution; no broad recursive
deletion of the runtime tree is used. Existing job/media preservation rules
still apply.

## Focused checks

Normal tests under `download::runtime::onedir_tests`,
`download::runtime_update_trust::selected_onedir_tests` and
`app_update::installer::onedir_tests` cover inventory, trust, lease reuse,
migration, release barriers, ownership and cleanup. Ignored official-asset tests
require their documented `AMEOW_ONEDIR_*` or `AMEOW_SELECTED_*` inputs. They
must be explicitly run; ignored tests are not evidence of success.

Real media checks must use the newly prepared directory runtime through the
production queue. Distinguish actual aria2 transfers from version probes by
process invocation and Range observations, then verify output hashes, complete
decoding, effective progress, cancellation and process/connection cleanup.
Small-current-page routing is an independent adapter policy and is not part of
the directory package implementation.
