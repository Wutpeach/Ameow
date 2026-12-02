# Settings integration plan

Goal: implement the approved Artifact 33 settings surface in Rust/GPUI while retaining every existing settings action and its confirmed-state owner. Baseline `06458bfafd31ed446ced071e16f387c2c6877d86`; worktree `D:/Ameow/.cindy-worktrees/cheerful-colden`.

## Source and approved-demo mapping

| Approved surface | Native owner | Implementation |
| --- | --- | --- |
| 580 × 440 settings, 20px outer radius, shared film | `settings_window.rs`, `tokens.rs` | Native gradient, fine rim, restrained reflection; dark sidebar and content share one background |
| Startup and language on separate rows | `general_page` | Retain startup permission/error states and confirmed language select |
| Light / Dark / System previews, single outer selection | new settings appearance module | Native compact preview, existing `ThemePreference` and `select_option` save path |
| Original three tray styles in one capsule | new settings appearance module | Embed existing tray PNGs, use existing `TrayIconPreference` and save path |
| 10px controls, 14px menus / 10px options / 4px inset | shared neutral tokens and settings renderers | Keep text choices, focus, keyboard, clipping, dismiss and disabled behavior |
| Keycaps and identifiable shortcut editor | `settings_shortcut.rs` | Existing chord, save-on-blur/Tab, Esc cancel and clear action |
| Default quality text menu | `Projection`, `PreferenceKind::Quality`, download page | Read confirmed `DownloadUi::settings().quality`; call the existing quality save owner, shared with Full |
| Sessions / components / diagnostics / notices | respective existing settings modules | Carry density and materials through all pages without removing business actions |

Approved input: `D:/Ameow-handoffs/ui-main-integration-20261202/approved-demo/index.html`, SHA256 `635bd404c4e8152de049d3abfcc3d26f2846bb52f3d2a3ac385b0c8ad2555edb`. Later CSS rules override the earlier prototype rules, especially dark-neutral refinement and the single theme contour.

## Data shape and ownership

Keep `Projection` as the only settings snapshot. `PreferenceKind` already maps confirmed enum values to indices; reuse it for visual choice buttons. A pure, copyable neutral material token value supplies surface/control/menu colors and radii. It owns no settings, timers or persistence. The appearance renderer is a private child module of `settings_window`, requiring no main-module wiring.

Considered keeping dropdowns with ornamental previews versus replacing only Theme/Tray presentations. Choose the latter because the approved surface exposes those choices directly, while Language/Encoding keep the existing text select and keyboard owner.

## Work and checks

1. Add neutral material values and apply compact shared settings chrome and controls.
2. Add theme previews and original tray segments, retaining confirmed-value selection and existing saves.
3. Bring shortcut, sessions, components and notices into the same control vocabulary; inspect all diffs for lost actions or focus paths.
4. Run only formatting, diff and focused static checks. Give Lead exact narrow Cargo checks and native scenes to run centrally. Native rendering and user experience remain unverified until that stage.

Throughput checkpoint: blocking first step is mapping the approved cascade and existing owners; independent workstreams are already split by Lead; shared mutable state is isolated by worktree and file ownership; smallest safe decomposition is one settings owner because all child renderers share the same focus and confirmed snapshot.

No builds, app launches, foreground control, pushes, merges, global design/spec writes, version/release or tracker changes in this worker.

Implementation and static review are complete. Lead integration must expose the existing `DownloadUi::request_quality` method to sibling UI modules. Build and native checks remain with Lead.
