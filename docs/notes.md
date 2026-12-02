# Native Notes development

Notes uses the existing Rust/GPUI host. It creates its editor window on first open and keeps download preparation, output directories and tool lifetime separate. Full exposes Notes as a real tool action. The default is enabled with lazy editor creation.

Windows defaults to Ctrl+Alt+Shift+N. macOS defaults to Control+Shift+N. Settings records each tool's combination separately; clearing a combination disables that hotkey, while disabling Notes keeps its configured combination and saved notes. Existing Ameow combinations and inherited old preference conflicts are preserved.

The Notes shortcut shows and focuses a hidden window, focuses an existing unfocused window, and hides an already focused window. Closing hides; losing focus keeps it visible. The window stays above ordinary windows and remembers its geometry. Escape closes composition or an inner search/menu/image preview before hiding the editor. Full collapse leaves Notes alone.

The more menu exposes heading, bold, italic, unordered/ordered lists, tasks, links, image selection, export and recent deletion. Ctrl/Cmd+B, I and K format; Z and Shift+Z undo/redo; F searches; N creates another note; S requests save. Image paste, external file drop and the file picker copy into Notes-owned storage before committing a reference. Clicking an image opens its preview. Ctrl/Cmd-click opens a link.

Search and recent deletion use the same window. Titles derive from the first nonempty text line. Search includes body fragments, and notes sort by content modification. Switching keeps each note's independent selection, scroll and undo history. Undo history lasts for the live session; saved text, supported marks, lists, tasks, images and editing position survive restart. Recent deletion has no expiry. Permanent deletion asks explicitly and removes only that note and its owned files.

Healthy saves are silent. Failed saves keep dirty input and offer retry. Hiding does not reactivate the window after an asynchronous save failure. Exit and tool disable wait for determinate input and successful flush; failures retain the recovery session. Regular quit obtains this permission before sending the download owner its irreversible Stop. Update restart obtains it before helper authorization or restart commit; an update scheduled while downloads run obtains fresh permission when they become idle. The editor freezes during this final save, so a granted revision cannot be followed by unsaved new edits. Cancellation or save failure restores editing. CLI quit/restart uses the same permission before arming its observer and stopping the queue. Disabling Notes then releases its window, input, tasks and hotkey without stopping downloads. A host quit still ends Notes.

## Data

Default storage is `%LOCALAPPDATA%/Ameow/notes` on Windows and `~/Library/Application Support/AmeowNative/notes` on macOS. An isolated instance uses `<instance-root>/notes`. Changing the download output or runtime components does not move Notes.

workspace.json stores enablement, recent note identity and window bounds. Each stable note directory contains note.json and assets/. The UTF-8 schemaVersion 1 envelope holds note ID, monotonic revision, creation/content modification/deletion timestamps, a structured snapshot and scroll. Blocks have stable IDs and paragraph, heading or list/task kinds. Inline text runs merge equal marks; images use content-addressed asset IDs. Selection offsets are UTF-8 bytes; platform input is explicitly mapped to UTF-16. One model owns text, formatting, images, composition and history. Session identity isolates asynchronous receipts.

Saves stage and sync a complete immutable snapshot, then replace the note file atomically. Same-note writes are serialized; old acknowledgements cannot clear newer dirty input. Composition updates remain temporary and do not raise an autosave error while a candidate is being composed. An explicit exit during composition asks the user to finish it and leaves the recovery session open. Note files use compact JSON, with a common 64 MiB encoded-file limit at both read and write boundaries, in addition to the model limits of 8 MiB UTF-8 body text and 100,000 blocks. Encoding capacity is checked before replacing an existing file or acknowledging a revision; a rejected revision remains dirty. This accommodates the valid 99,999-line regression without reducing normal text capacity. Bad/unsupported documents retain their files and expose an error instead of being overwritten with an empty note. Undo and recent deletion keep image copies available for redo/restore. Back up the complete notes directory with Ameow stopped, including assets; note JSON alone is insufficient for images.

Plain-text export creates a new directory with note.txt. Markdown export creates note.md and relative assets/ copies. Move the complete result together. Export never overwrites an unrelated existing file, and a missing/damaged image fails the Markdown export.

## Isolated native checks

~~~text
cargo test --locked --lib notes:: -j 4
cargo build --locked --features notes-fixture --bin ameow -j 4
ameow --notes-fixture <absolute fresh isolated root> --show
ameow --notes-fixture <absolute isolated root> --notes-capture <absolute output directory>
ameow --notes-fixture <absolute fresh isolated root> --notes-capture <output> --notes-exercise
ameow --notes-fixture <absolute fresh isolated root> --notes-capture <output> --notes-host-exercise
~~~

The explicit debug fixture uses the production model/view/store, has its own root, and creates no download owner or global hotkey. A window is shown only with --show. Capture uses an owned hidden native GPUI raster; exercise calls are scripted input callbacks. The exercise checks cross-note import ownership, saved snapshots, long-document caret following, actual Windows file-sharing write failure/retry and save-before-disable. The Windows host exercise additionally uses an unmounted host with an isolated command transport, proves that a real Notes write failure emits no Stop, retries the latest revision, rejects late edits, and emits exactly one Stop before simulating the original queue acknowledgement. It runs no download owner or installer. Those scripts do not establish real IME, candidate popup location, native clipboard, drag or focus behavior. Verify these separately on each platform. The test-support feature is rejected for release GUI builds and is absent from normal product builds.
