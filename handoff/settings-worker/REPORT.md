# Settings integration handoff

Goal: apply approved Artifact 33 to the native Rust settings UI while preserving real settings, diagnostics and lifecycle behavior. Source baseline is `06458bfafd31ed446ced071e16f387c2c6877d86`.

## Integration prerequisite

In `src/download_ui.rs`, change the existing method signature from `fn request_quality(&mut self, quality: Quality, now: u64) -> bool` to `pub(crate) fn request_quality(...) -> bool`. Its body stays with its current owner. The new settings quality menu already calls that method. This is the only required cross-owner code change; no main module registration is needed because `settings_appearance.rs` is a private child of `settings_window`. The worker did not modify `download_ui.rs`.

The quality dropdown reads `DownloadUi::settings().quality` through `Projection`, matching the confirmed state used by Full. It disables during a pending settings save. It does not update its production selection before ACK. Rejection uses the existing failed settings status and keeps the confirmed value. Preview changes remain confined to the disposable projection.

## Implemented scope

- Keep 580 × 440 placement, all four pages and all existing business actions. Apply 20px surface corners, compact 38px rows, 22px content insets, neutral film and fine controls. The dark sidebar and content share one background.
- Place startup and language on separate rows. Display Light, Dark and System as native previews, with one selection contour. Display the three existing tray PNG styles in a shared neutral capsule. The capsule uses `ui_motion` for confirmed selection transitions.
- Preserve Language, Default quality and Encoding as text menus. Use 14px menus, 10px option corners, 4px menu inset and 31px option rows. Menus remain anchored, dismissible and keyboard controlled.
- Render actual shortcut modifiers as keycaps, including native Mac symbols, plus the edit pencil. Preserve clear, blur/Tab save, Esc cancel, pending, success and repair states.
- Apply the control vocabulary to browser session menus, setup paths, component restore menu and notices reader. Session actions keep their text and now include familiar icons. Actual site branding, grant identity and diagnostics remain unchanged.
- Preserve existing ordinary motion and explicit Reduced Motion endpoints. No new timer or resting repaint loop is introduced.

## Shared values for Full

Use `tokens::NeutralMaterial::new(night)` for `control_fill()`, `control_hover()`, `control_edge()`, `menu_fill()`, `menu_shadow()`, `well()`, `selected_segment()`, `selected_nav()` and `rim()`. It is a copyable presentation value with no settings or persistence. `settings_film()` and `reflection()` are the settings surface painting helpers. Full should retain its own approved synth film and source distribution while reusing the control and menu values.

| Value | Native token |
| --- | --- |
| 10px fields and text actions | `FIELD_RADIUS` |
| 14px menu / 10px item | `MENU_RADIUS` / `MENU_ITEM_RADIUS` |
| 20px settings surface | `SETTINGS_RADIUS` |
| 12px theme card / 8px preview | `THEME_CARD_RADIUS` / `THEME_PREVIEW_RADIUS` |
| 38px settings row | `SETTINGS_ROW_HEIGHT` |
| 192px text field | existing `SETTINGS_CONTROL_WIDTH` |

Global `CONTROL_RADIUS` stays 6px; semantic Palette colors, ring glow and Compact values are unchanged. Surface painting uses native GPUI gradients, with opaque film stops for stable content readability. It does not implement browser backdrop blur or claim pixel-identical HTML compositing.

Lead should synchronize the global design reference and sidecar with these desktop-specific values and the dark shared-background rule. Add the new default quality control and direct Theme/Tray choices to the existing desktop interaction change. This worker did not edit global design files or OpenSpec.

## Native fixture observations

`SettingsWindow::acceptance_snapshot` now includes `controls`, each with an actual logical-pixel `[x, y, width, height]` and current focus. `scale_factor` converts those values for owned-HWND input. Bounds are recorded only in test or debug `app-update-fixture` builds, from prepainted controls; production creates no bounds cache.

Stable IDs are `theme-light`, `theme-dark`, `theme-system`; `tray-appearance`, `tray-blue`, `tray-apricot`; `nav-general`, `nav-download`, `nav-components`, `nav-about`. Text triggers remain `language-menu`, `encoding-menu`, with new `quality-menu`. Open text choices have bounds named `<trigger>-option-0` through `-2`. The existing `selects` array also reports `cursor` and `presentation` (`choices` or `menu`).

Confirmed index meanings remain System/Light/Dark = 0/1/2 and Follow/Blue/Apricot = 0/1/2. Quality is Highest/Balanced/Saver = 0/1/2. Theme display order is Light/Dark/System. Theme/Tray arrow keys wrap in that visible order; Home/End select the visible first/last option. Sidebar arrow keys, Home/End and existing Tab/Enter/Space are supported.

Existing Gallery `theme-menu` and `tray-menu` states now focus direct choices. They no longer open obsolete dropdowns. The `quality-menu` state is supported by the settings scene applier; Lead may add it to the shared scene catalogue.

## Verification and remaining scope

Passed Rust parsing through `rustfmt --edition 2024 --emit stdout --config skip_children=true` on all seven changed Rust files. Passed `git diff --check`. Checked new GPUI APIs against the installed 0.3.11 and Base 0.9.0 sources, including native gradients, radio metadata, disabled Button behavior, image embedding and root background refinement.

No Cargo build, Cargo test, app launch, screenshot, user foreground operation or computer use ran. An attempted separate static review twice received unreadable messages from the native subagent transport and returned no findings; it is not a review PASS. The worker performed the scoped API and diff review directly.

After exposing `request_quality`, the narrow central compile is `cargo check --locked --bin ameow --features app-update-fixture --jobs 4`. Relevant existing tests are `settings_window::tests`, `full_menu_quality_repeats_after_ack_without_changing_frozen_jobs`, `settings_ack_round_trip_uses_real_store_and_recovers_after_write_failure` and `next_quality_save_keeps_acknowledged_folder_before_snapshot_catches_up`. Run through the established independent BelowNormal process.

Capture the actual 580 × 440 general and download pages in both themes first. Then cover text menus at the lower viewport edge, a long browser diagnostic, component restore menu, shortcut recording/conflict, startup failure, and the notices reader. Use the existing isolated fixture to verify Theme/Tray click and keyboard saves, Quality changes from settings and Full in both directions, pending disabled controls, failed-save retention and reopening. Native pixels, menu clipping, focus, real ACK persistence and user experience remain unverified here.

Only the owned Rust files and this handoff are intended for the worker commit. The unrelated generated `AGENTS.md` modification is preserved and excluded. No push or merge was performed.
