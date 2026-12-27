---
version: 1
slug: "src-recording-window-live-rs"
primary_target: "src/recording_window/live.rs"
related_targets: ["src/capture_editor/floating.rs","src/capture_editor/recording/finder.rs"]
---

# Capture and recording controls

Mode: Operate. Scope: custom color entry, live color/width, live target-loss feedback, recording storage menu. Native desktop Rust/GPUI. Existing material, tool behavior and all other approved interfaces stay authoritative.

## Direction contract

THESIS: Keep editing and recording in compact horizontal groups. Each state uses the space of its control, with readable feedback and an available next action.

OWN-WORLD: Existing Ameow system UI font, paired Palette roles, NeutralMaterial menu fill, fine edge, local focus and hover. Match property fields and ordinary menu rows.

STORY: Enter or correct a color without losing text or focus. Select an ink color and width in one row. Recognize a missing target while retaining pause and stop. Open the native folder picker from one normal menu item. Recover drafts when they exist.

FIRST VIEWPORT: Stable one-line color editor. One horizontal palette/slider/value row at the existing recording bar width. Target warning inside the status area of the 40px visible recording bar. Directory and recovery commands share a compact single-line row with no folder name, subtitle or placeholder space.

FORM: seed: none (pinned). The user explicitly requires compact single-line correction, horizontal color/width organization, an integrated target warning, and a plain single-line directory menu item. These four controls inherit the existing application identity.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Proof and boundary

Use hidden native GPUI windows with generated source pixels. Retain unscaled crops and full context, with executable hash and command receipts. Exercise light/dark, normal/error, narrow layout, palette/width changes, target available/lost, and menus with/without recoverable material. Folder cancel/failure must preserve setup and selection. Native dialog default-directory support is checked against the actual platform API. No desktop-wide capture or physical input. Product acceptance stays with the user.

## Initial critique

The input error adds height below the field and changes the popup anchor. The recording palette puts its width stepper on a second row and leaves a large blank region to the right. Target loss is drawn as an unrelated caption below the bar. The folder name adds a subtitle to an action whose result is already a folder picker. These are hierarchy and layout defects, so color-only changes cannot satisfy the request.

## Ownership

Blocking work: preserve the 40-entry dirty baseline and read the three annotated originals before code. One implementation owner handles the coupled controls and behavior fixtures. Lead owns design records, image comparisons, serial builds and delivery. Shared cache and default-feature developer binary are built serially with four jobs and low priority only on the build process.
