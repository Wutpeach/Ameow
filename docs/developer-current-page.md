# Isolated current-page development

Desktop paste, ordinary CLI and browser links, menu queries and whole-video capsule submissions use the managed yt-dlp extractor and format selector by default. The optional Ameow Extractor only supplies missing parsing. New upstream sites need no entry in the supplemental parser. A supported current-page capture binds one work and uses the actual same-work document or a verified same-origin Weibo post link. Keep request parameters in transient engine input, separate from the public work identity. Do not borrow session cookies for a capture.

Use an existing verified snapshot directly for Douyin jingxuan, Xiaohongshu bare explore, and desktop Weibo home, newlogin or detail without a verified author/post permalink. For Douyin detail pages, both quality lookup and submission also use the verified player snapshot when the managed parser is ready. Otherwise the observed detail URL remains eligible for native resolution. Choose the route before making a request. A Douyin detail lookup failure alone does not establish an expired session. Ask the user to open the video and click the cat beside the player to supply a new snapshot.

A generated identity URL cannot substitute for an observed work URL. Desktop links retain their existing normalization. A settled, unadmitted native resolution can fall back once on explicit unsupported URL or a confirmed same-work format gap. Exact selections retain their exact edge. Never retry access, identity, cancellation, network, storage or delivery failures through a different parser.

Local component provisioning requires a debug build with `dev-tools`. It does not configure the ordinary application, install an extension, or publish a component. Release builds have no local component provisioning API. Production loads trusted releases under the existing signature, digest, version and rollback rules.

## Pinterest carousel (whole video only)

The extension and Host negotiate `pinterest_carousel_v1` on protocol 1. The Host checks the same capability on a running owner. This indicates command support only. An active Extractor before 0.1.1, a disabled component, or a missing verified local runtime can leave the capsule unavailable. Keep the original three sites' minimum at 0.1.0. Discovery does not install an update or override a chosen version. Use the managed update action to advance a cached older release.

* `pinterest_candidates` takes only the canonical HTTPS www.pinterest.com Pin URL. The owner (or standalone Host with the desktop closed) obtains an anonymous PinResource snapshot. It supplies just the response data object as JSON to the offline component, with the same parent URL as input and document. Return only the decimal parent string, item strings, SHA-256 digests of complete MP4 URLs and per-item quality options. Never forward browser credentials or player URLs.
* The isolated world requires an unambiguous active closeup player, matching literal src and currentSrc and one exact digest. Recheck document, generation and selection after asynchronous calls. `submit_pinterest` carries the canonical parent, a decimal `slot_id:video_id` string and optionally a preset or exact short edge. Use the standard request ID and acceptance receipt. Never resend as a parent submission.
* Queue admission and duplicate checks include the pair. Execution and explicit retry resolve a fresh snapshot with that exact selection and only transfer a verified matching item using the managed media path. Missing or conflicting items fail closed. Popup, clips and side artifacts do not select carousel items. Pasted URLs never infer an active slide.

## Transfer and delivery

Ordinary links and progressive videos selected from a page use managed yt-dlp. Eligible transfers can use the optional managed aria2 accelerator. For supplemental parsing, after the host verifies work identity and selects a progressive candidate, it supplies one minimal, locked --load-info-json file inside the candidate workspace. It contains the media URL and a fixed site Referer, never the page cookie jar, captured headers or page body. The workspace is private to the attempt and is cleaned up with the job. A transfer failure never switches to a Rust media downloader.

For local progressive media the host checks the MP4 structure, probes the saved file and validates quality and audio. An unchanged compatible SDR MP4 skips the local yt-dlp invocation. Conversion, HDR handling and remuxing still use the managed output processor. Windows can reuse the probe while a deny-write file lease and matching file ID bind it to the verified bytes. macOS rechecks the final object. An eligible same-volume file retains its identity through exclusive publication. A necessary copy computes its verification digest while writing. History retains a real SHA-256 in either case.

On Windows run python -B scripts/test_lean_transport.py --runner <dev-tools-lib-test-exe> --mode current --case range with the owned loopback inputs. Mode native runs yt-dlp without optional aria2. Check child identity, final digest and the actual destinations contacted. The canary case must fail before the target listener sees a request.

## Build and identify the binaries

Use the project's coordinated build wrapper and a granted build window. Build the library and bins with `--locked --features dev-tools`. Use the binary identity from that build. A pre-existing ordinary binary in a shared target is not a development binary.

The component path and its expected SHA-256 are explicit runtime inputs. The host verifies a plain non-reparse file, holds its read-only identity lease, and probes JSON protocol 1. It does not search PATH, trust a path alone, copy a private executable into the repository, or compile private source.

## Windows desktop owner

Opening the menu is a read. The default and cover actions are independent of format discovery. A compatible Native host can retain one document connection for 20 seconds of inactivity. Every read first checks for a desktop owner. Only an absent owner permits the same resolver to run locally, with existing managed files only. The bridge retains successful summaries in memory, never a downloadable page document for handoff. Submission captures fresh input. A running desktop may reuse its own validated discovery. Closing the menu discards late results.

For an isolated Windows debug host built with dev-tools, pass the absolute component path and its independently trusted digest in the launching process environment as AMEOW_BROWSER_EXTRACTOR and AMEOW_BROWSER_EXTRACTOR_SHA256. Ensure the matching ameow.exe is beside the host. The host verifies the component and forwards the same explicit inputs on isolated current-page launch. Without these inputs a stopped desktop does not advertise the optional component. For an already running desktop, its own component configuration wins. Do not set these variables globally. AMEOW_BROWSER_FIXTURE_PORT is for isolated tests only and selects the existing fixed example.com loopback route.

With a Windows debug build using dev-tools, start ameow.exe with --instance-root DIR, --dev-extractor FILE and --dev-extractor-sha256 HEX. The GUI provisions the verified component before creating its queue. Use a private trial directory, with its owner subdirectory as DIR. Run a copy of the matching browser host named ameow-trial-host.exe directly inside the trial directory. This named host uses the adjacent owner directory, even when Edge restarts without the original environment. Register only a distinct trial Native name, scope it to the extension origin, and point a separate extension copy and Edge profile to that name. Do not install over a normal registration.

For snapshot-only tests confirm current_page_ready and matching desktop PID before submitting. The per-attempt current-page-selection.json diagnostic identifies the component and selected stream. Check the queue terminal state separately for file delivery. Do not set --fixture-media-port for a real site. That test-only option restricts current-page transport to the same fixed synthetic routes as the finite test host.

## Finite queue run from stdin

Run `ameow-cli dev current-page --root DIR --extractor FILE --extractor-sha256 HEX`. Give it one PageSubmission JSON document on stdin. The root must be fresh and isolated from production data. An owned copy of the existing verified runtime cache may be preseeded as described in the ordinary developer CLI guide.

The JSON has `capture` and nullable `quality`. The capture contains `site`, `work_id`, `tab_id`, `document_id`, `page_epoch`, `url`, `document_url`, and `body`. The body is a JSON string containing only the selected current work's allowlisted fields. Keep original access parameters only in this in-memory input. Never put capture JSON or session credentials in command arguments, request files or evidence. Do not persist temporary media URLs in diagnostics or logs.

On Xiaohongshu's bare /explore page, require a single active player tied to the current video note. On Weibo /newlogin, require one 16-digit layerid and a matching player-bound post. The extension sends the actual tab address in document_url and a separate single-work URL in url. The host checks the document and projected JSON before using the work URL for the offline v1 snapshot. Cache identity still includes the original capture. An anonymous HTTP document retains its actual final URL.

Desktop paste converts a Weibo layer to https://m.weibo.cn/status/<mid> before yt-dlp selection. The nested login return URL is discarded. The optional document parser still requires a validated target and the original request authorization.

The command reads at most 384 KiB. The decoded capture body has a stricter 256 KiB limit. It returns safe queue and file receipts. An accepted task is not a saved-file claim. Inspect `owner_settled`, terminal phase, and files verified on disk. Confirm real decoding and picture identity in the authorized validation run.

`scripts/test_current_page_local.py` is a bounded stdin driver for this command. It accepts explicit CLI, component, digest and task-root paths, never echoes the input or raw process output, and prints only a fixed safe receipt. The task root must be under this checkout's evidence directory. It does not obtain current-page data itself.

## Finite isolated Native and Control owner

Run `ameow-cli dev current-page-host --root DIR --extractor FILE --extractor-sha256 HEX --timeout 180`. This owns a finite isolated Control server and queue. It waits for explicit browser or test submissions. After all submitted tasks settle, it retains their terminal results for five seconds so the extension can observe them. A new task or attempt resets that retention period. The hard overall timeout still ends the instance. It is not a scheduled service.

An authorized browser test can use an isolated profile and task-owned Native manifest pointing to the newly built Host with the same instance root. Do not change the user's installed manifest, browser profile, permissions, extension, settings, or daily instance. The new Native operation is `submit_current_page` with a PageSubmission. Capability `current_page_video_v1` means that the protocol is implemented, not that a component is installed. A bridge advertising official_page_v1 accepts one bound submission without preflighting the optional parser. The desktop owner chooses the route. Older bridges retain their readiness protocol and the earlier signed-share compatibility path. Rejection or a lost response never triggers a second fallback write.

The extension captures only on an actual download click, checks the top active tab and document ID, validates current-player identity before and after capture, and keeps payload bytes in process memory. Existing Popup, appearance caching, quality, cover, task status and Peek remain. No capture occurs during binding, options, status or idle synchronization.

## Current limits and evidence

Only one primary video is supported. Multiple or unavailable sibling primary items are not cropped. Unknown metadata stays unknown. Source audio facts and proven associated audio candidates remain separate from facts measured in the saved file. Muxed candidates are preferred. A known-audio work cannot succeed with a video-only file. Separate-track joining is explicitly unsupported in this phase. HLS, DASH and disguised manifests are rejected before requesting children. The host still fetches eligible work documents separately. Media uses the existing per-invocation bandwidth channel, including when no numerical limit is set.

Eligible progressive candidates are sorted, deduplicated by their exact media URL, and visited once. The private response stream-count bound is an input limit, not an additional network-attempt policy. Media has no fixed total-duration or 4-GiB cap. Each candidate owns a separate processing directory. The downloader owns connection and read timeouts. The queue controls cancellation and aggregate bandwidth. Local processing has no inherited capture deadline.

The existing channel checks HTTP destinations and HTTPS CONNECT authorities before opening upstream connections. Cleartext credentials and HTTPS downgrades are rejected. Direct connections use only validated addresses from one DNS answer. System proxy hops require a site CDN host and do not fall back to direct. TLS remains end to end, so the channel cannot inspect headers or paths inside a tunnel. The tool starts without page credentials. Direct-only receipts use direct_pinned and any proxy hop uses system_proxy_trusted_routing. Fixture traffic has its own label. Check local MP4 references before demux. Automatic yt-dlp fixups are disabled for this raw transfer.

Capture expires after 120 seconds while waiting in the queue. That expiry does not stop an admitted active media transfer; the finite development host has its own explicit overall test timeout. Retry after expiry or consumption needs a new explicit click. The host does not export Cookie or Authorization for this input, refresh a page in the background, or fall back to another credential source.

Safe selection evidence contains the component digest, stable work alias, item and stream digests, chosen preset and transport kind. It does not contain page JSON, media URLs or original opaque item strings.

Capture accepts bounded normalized address arrays as well as supported address objects. It copies only known URL fields and scalar metadata, including null or unknown codec facts. It rejects malformed entries, excessive nesting and overlong addresses rather than silently replacing them with empty objects.

Task failures retain fixed host-generated discovery, selection, transfer, local-probe and local-output codes and stages. Candidate exhaustion retains the last safe internal cause; its optional `candidate_failure` is a closed enum identifying the last internal failure. Safe diagnostic copy includes that code and its fixed reason. External component errors, response text and signed addresses are never used as diagnostic text.

Windows source checks and synthetic tests do not establish a real three-site saved-file pass. Apple Silicon requires its own component and native run. Build and validation receipts for the current implementation are under `evidence/extractor-phase3/build/` and the implementation handoff.

## Private protocol compatibility still pending

Private v1 response schema defines media_dns_validation as a const requiring consumer resolve/validate/pin behavior. The authorized host policy for a configured system proxy is system_proxy_trusted_routing and does not attest the proxy final connection IP. This is an unresolved contract difference, not a freely replaceable hint or a complete v1 compatibility pass. The current isolated development validation is authorized with that difference recorded. The private schema and source remain unchanged. The protocol owner must explicitly document/version the proxy responsibility before claiming complete contract compatibility.

Capture uses the same Xiaohongshu player scope for binding and submission. Unknown stream duration is accepted with independent work/player identity; observed duration conflicts still reject. Douyin nonempty image albums are rejected before projection and accepted identity aliases normalize only after agreement. Weibo detail reads use the same AbortController for response/body, a ten-second metadata wait limit and navigation abort, then clear their timer/guard for the next click. This limit is not a media-transfer deadline.

A slow Direct DNS lookup records a local DNS failure and joins its owned thread before continuing candidates. It does not set the task cancellation bit. Actual cancel/stop still waits for resolver settlement and stops candidate traversal. A disallowed proxy media domain is never requested; another candidate can be tried, and an all-denied set retains E_MEDIA_PROXY_HOST.
