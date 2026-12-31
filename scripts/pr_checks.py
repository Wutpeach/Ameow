"""Run scoped pull request checks against the merge base and local edits."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
READINESS = '.agents/skills/ameow-release-prep/scripts'
sys.path.insert(0, str(ROOT / READINESS))
import check_release_readiness as receipts

MEDIA_PATHS = (
    'src/download/adapters/yt_dlp/compatible_mp4', 'src/download/adapters/yt_dlp/local_output.rs',
    'src/download/adapters/yt_dlp/mod.rs', 'src/download/adapters/yt_dlp/selection.rs',
    'src/download/adapters/yt_dlp/diagnostics', 'src/download/diagnostics.rs',
    'src/download/verification/video', 'src/download/contract.rs',
    'scripts/test_compatible_mp4.py', 'scripts/test_encoding_events.py',
)


def changed_paths(base):
    def paths(*args):
        output = subprocess.check_output(['git', *args], cwd=ROOT)
        return set(output.decode('utf-8', 'surrogateescape').split('\0')) - {''}

    return paths('diff', '--merge-base', '--no-renames', '--name-only', '-z', base, '--') | paths(
        'ls-files', '--others', '--exclude-standard', '-z')


def behavior_check(paths):
    shared = paths & {'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'build.rs', 'src/lib.rs'} or any(
        path.startswith(('.cargo/', 'build_support/', 'vendor/')) for path in paths)

    def affected(*prefixes):
        return shared or any(path.startswith(prefixes) for path in paths)

    library, desktop = [], []
    if any(path.startswith(MEDIA_PATHS) for path in paths):
        if os.environ.get('GITHUB_ACTIONS') == 'true':
            yield [sys.executable, '-m', 'pip', 'install', '--no-deps', 'yt-dlp==2026.3.17']
        yield [sys.executable, '-B', 'scripts/test_compatible_mp4.py']
        yield [sys.executable, '-B', 'scripts/test_encoding_events.py']
        library.extend('download::adapters::yt_dlp::compatible_mp4_tests::' + name for name in (
            'quality_exact_checks_actual_output_before_generic_source_dimension_conflict',
            'rotation_requires_source_evidence_and_matching_delivery',
            'original_track_receipt_needs_a_matching_request_and_verified_file',
            'output_receipt_is_separate_from_source_codec_and_rejects_dimension_changes',
        ))
        library.extend([
            'download::adapters::yt_dlp::local_output::tests::only_unchanged_sdr_mp4_can_skip_the_output_policy',
            'download::adapters::yt_dlp::diagnostics::tests::media_reasons_use_only_confirmed_fixed_evidence',
            'download::verification::video::tests::covers_and_text_require_one_main_video_and_preserved_tracks',
            'download::verification::video::tests::compatible_output_checks_actual_tracks_pixels_dimensions_and_fps',
        ])
    if affected('src/download/runtime', 'src/download/upstream.rs', 'assets/runtime-manifest.json'):
        library.extend('download::runtime::onedir_tests::' + name for name in (
            'archive_inventory_rejects_aliases_links_malformed_and_wrong_members',
            'lease_holds_every_member_and_parent_without_per_call_hash_sweep',
            'missing_extra_and_wrong_directory_fail_even_with_receipt',
            'legacy_same_version_is_separate_and_survives_failed_or_cancelled_migration',
            'forged_receipt_cannot_authorize_mutated_dependency_or_unlisted_paths',
            'historical_inventory_allows_versioned_dependencies_and_only_declared_parents',
        ))
        library.append('download::runtime_update_trust::selected_onedir_tests::fallback_requires_active_selection_and_confirmed_probe_settlement')
    if affected('src/app_update/installer', 'src/download/runtime', 'assets/runtime-manifest.json'):
        library.extend('app_update::installer::onedir_tests::' + name for name in (
            'uninstall_prunes_declared_historical_parents_but_preserves_unknown_files',
            'uninstall_held_dependency_preserves_retry_marker_and_then_cleans',
            'reclaim_checks_full_historical_tree_and_will_not_remove_live_or_unknown_members',
        ))
    if affected('src/download/queue', 'src/download/mod.rs', 'src/download/runtime',
                'src/download/process_supervisor', 'src/download_ui'):
        library.extend([
            'download::queue::tests::cancelled_ready_after_waiting_job_preserves_the_slot',
            'download::queue::tests::cancelled_ready_before_waiting_job_preserves_the_slot',
            'download::queue::tests::cancelled_inspection_cannot_lend_its_runtime_to_a_download',
            'download::queue::tests::prestart_identity_loss_preserves_fifo_and_first_attempt_until_components_return',
            'download::queue::tests::cancelling_pending_job_does_not_cancel_shared_preparation_until_stop',
            'download::queue::tests::retry_of_unstarted_ordinary_url_queues_behind_existing_waiters',
            'download::queue::tests::settlement_finished_owner_without_proof_is_retained_and_not_actionable',
            'download::queue::tests::settlement_latest_terminal_waits_for_outer_owner_and_releases_once',
            'download::queue::tests::settlement_workspace_old_retry_does_not_cross_barriers_or_spin',
            'download::queue::tests::settlement_workspace_single_retry_during_removal_advances',
            'download::queue::tests::settlement_wrong_identity_or_missing_release_cannot_settle_even_with_full_history',
        ])
    if affected('src/control/', 'src/app_update/service.rs'):
        library.extend([
            'control::cli::receipt_tests::receipt_new_operation_survives_old_wait_and_status',
            'control::cli::receipt_tests::receipt_terminal_result_survives_old_wait',
            'control::cli::receipt_tests::receipt_all_writers_obey_the_cross_process_file_lock',
            'control::cli::receipt_tests::receipt_new_install_recovers_invalid_legacy_records_without_old_queries_repairing_them',
            'control::cli::receipt_tests::receipt_long_errors_remain_readable',
            'control::maintenance::receipt_tests::receipt_maintenance_late_status_preserves_new_operations_and_completed_results',
            'control::cli::receipt_tests::receipt_followup_cli_surfaces_real_maintenance_receipt_failure',
            'control::cli::receipt_tests::receipt_followup_rejected_install_preserves_the_accepted_operation',
            'control::cli::receipt_tests::receipt_followup_unrelated_actions_do_not_replace_installation_results',
            'control::maintenance::receipt_tests::receipt_followup_rejected_replacement_retires_the_previous_local_binding',
            'control::maintenance::receipt_tests::receipt_followup_terminal_is_retained_before_another_tracked_request',
        ])
    if affected('src/download/queue', 'src/download_ui'):
        desktop.extend([
            'download_ui::tests::settlement_lost_attempt_hides_cleanup_cancel_and_exit_retry',
            'download_ui::tests::settlement_diagnostics_cannot_disable_a_live_cleanup',
            'download_ui::tests::settlement_task_details_follow_visible_lost_jobs_not_retry_targets',
        ])
    if affected('src/notes', 'src/capture_host', 'src/download_ui'):
        desktop.extend([
            'notes_window::export_tests::notes_export_picker_defers_control_permit_until_cancel',
            'notes_window::export_tests::notes_export_write_defers_control_permit_until_output_acknowledged',
            'notes_window::export_tests::notes_export_disable_failure_keeps_persisted_enabled_and_retry_can_disable',
            'notes_window::export_tests::notes_export_final_control_and_committed_local_exit_recheck_owned_write',
            'notes_window::export_tests::notes_export_rejected_quit_keeps_the_pending_disable_locked',
            'notes_window::export_tests::notes_export_cancel_after_duplicate_keeps_unrelated_error',
        ])
    if affected('src/screen_tools.rs'):
        library.append('screen_tools::tests::retired_editor_preferences_fall_back_without_changing_other_settings')
    if affected('src/capture_editor', 'src/capture_annotation', 'src/capture_host'):
        desktop.extend([
            'capture_editor::gesture_tests::slider_active_drag_cannot_retarget_another_parameter_panel',
            'capture_editor::gesture_tests::slider_switch_tool_settles_the_original_target_before_release_or_deactivation',
            'capture_editor::gesture_tests::parameter_panel_survives_deactivation',
            'capture_editor::gesture_tests::slider_missing_release_settles_and_ignores_buttonless_move',
            'capture_editor::gesture_tests::slider_late_release_does_not_settle_twice_and_can_undo_redo',
        ])
    if affected('src/download/adapters/', 'src/download/mod.rs', 'src/download/request',
                'src/download/current_page', 'src/download/work_identity', 'src/download/network'):
        library.extend([
            'download::adapters::automatic::tests::ordinary_weibo_former_gallery_and_generic_have_one_native_attempt_without_retired_tools',
            'download::adapters::yt_dlp::route_tests::official_capsules_share_query_and_transfer_without_extractor',
            'download::adapters::yt_dlp::route_tests::f9_real_adapter_routes_drive_guards_and_engine_arguments',
        ])
    if affected('src/capture_pin', 'src/capture_host', 'src/capture_annotation', 'src/capture_editor', 'src/screen_tools'):
        desktop.extend('capture_pin::fast_tests::' + name for name in (
            'damaged_pixels_are_isolated_and_open_pin_can_repair_them',
            'failed_descriptor_drops_staged_pixels_and_keeps_previous_pair',
            'matching_file_stamp_cannot_hide_damage_in_the_last_pixel',
            'external_change_with_original_mtime_is_repaired_before_saving',
        ))
    mascot = []
    if affected('src/mascot', 'src/cat_', 'src/model.rs', 'src/repair_motion', 'src/tokens.rs',
                'tests/mascot_reveal', 'assets/mascot/'):
        mascot.extend([
            'layers_keep_both_approved_resting_compositions_and_hidden_endpoints',
            'cached_layers_preserve_the_surface_mask_rest_and_hidden_endpoints',
        ])
    if library or desktop or mascot:
        command = ['cargo', 'test', '--locked']
        if library:
            command.append('--lib')
        if desktop:
            command.extend(['--bin', 'ameow'])
            if any(name.startswith(('notes_window::', 'capture_editor::')) for name in desktop):
                command.extend(['--features', 'screen-tools-fixture,notes-fixture'])
        if mascot:
            command.extend(['--test', 'mascot_reveal'])
        yield command + ['--', '--test-threads=1', '--color', 'never', '--exact', *library, *desktop, *mascot]


def run_behavior(command):
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, encoding='utf-8', errors='replace')
    print(result.stdout, end='')
    if result.returncode:
        return result.returncode
    expected = command[command.index('--exact') + 1:]
    lines = set(result.stdout.splitlines())
    missing = [name for name in expected if f'test {name} ... ok' not in lines]
    if missing:
        print('Required Rust tests did not pass:', *missing, sep='\n', file=sys.stderr)
        return 1
    return 0


def downloader_native(paths):
    return bool(paths & {
        'scripts/downloader_updates.py', 'src/download/adapters/yt_dlp/aria2.py',
        'assets/runtime-manifest.json', 'src/download/macos-runtime-manifest.json',
        'src/download/runtime_archive_windows.rs', 'src/download/runtime_archive_macos.rs',
        'src/download/release_signature.rs', 'src/download/upstream.rs', 'src/download/runtime_update.rs',
        'src/download/runtime.rs', 'src/download/runtime_update_trust.rs', 'src/download/runtime_installation.rs',
        'assets/yt-dlp-release-rsa-modulus.bin',
    })


def downloader_change(paths):
    return downloader_native(paths) or bool(paths & {
        'scripts/pr_checks.py', 'scripts/test_pr_checks.py', 'scripts/test_downloader_updates.py',
        '.github/workflows/downloader-updates.yml', '.github/workflows/pr-checks.yml', '.github/workflows/rust.yml',
        'assets/runtime-notices.md', 'distribution/notices/runtime-acquisition.md',
        'src/download/macos-runtime-notice-inputs.md', 'distribution/macos-license-inputs.json',
    } or any(path.startswith('assets/test/yt-dlp-') and 'SHA2-256SUMS' in path for path in paths))


def checks(paths, *, windows=None):
    if windows is None:
        windows = sys.platform == 'win32'
    # Site changes are built by Deploy Docs, including the shared logo.
    paths = {path for path in paths if not path.startswith('site/')}
    if paths & {'scripts/release_checks.py', 'scripts/test_release_checks.py', '.github/workflows/rust.yml'}:
        yield [sys.executable, '-B', 'scripts/test_release_checks.py']
    core = paths & {'scripts/pr_checks.py', 'scripts/test_pr_checks.py', '.github/workflows/pr-checks.yml',
                    '.github/workflows/rust.yml'}
    if core:
        yield [sys.executable, '-B', 'scripts/test_pr_checks.py']
    if core or downloader_change(paths):
        yield [sys.executable, '-B', 'scripts/test_downloader_updates.py']
    if core or any(receipts.input_change(path) or (path.startswith(READINESS + '/') and path.endswith('.py')) for path in paths):
        yield [sys.executable, '-B', f'{READINESS}/test_release_readiness.py']
    materials = json.loads((ROOT / 'distribution/license-inputs.json').read_bytes())['materials']
    materials += json.loads((ROOT / 'distribution/macos-license-inputs.json').read_bytes())['materials']
    license_inputs = {item['source'] for item in materials} | {
        'distribution/macos-license-inputs.json', 'scripts/package_notices.py',
        'Cargo.lock', 'Cargo.toml', 'rust-toolchain.toml', 'distribution/license-inputs.json',
        'scripts/compact_licenses.py', 'scripts/test_compact_licenses.py', '.gitattributes',
    }
    if paths & license_inputs or any(path.startswith((
            'distribution/notices/', 'vendor/accesskit_windows/', '.cargo/')) for path in paths):
        yield [sys.executable, '-B', 'scripts/test_compact_licenses.py']
        yield ['cargo', 'fetch', '--locked', '--target', receipts.WINDOWS]
        yield [sys.executable, '-B', 'scripts/compact_licenses.py', '--check-graph']
    if windows:
        yield from behavior_check(paths)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', default='main')
    parser.add_argument('--needs-rust', action='store_true', help='print whether the selected checks use Cargo')
    parser.add_argument('--ci-scope', action='store_true')
    parser.add_argument('--needs-downloaders', action='store_true')
    args = parser.parse_args()
    paths = changed_paths(args.base)
    if args.ci_scope:
        commands = list(checks(paths, windows=True))
        print('windows=' + str(bool(commands)).lower())
        if not commands:
            reason = ('site checks handled by Deploy Docs' if any(p.startswith('site/') for p in paths)
                      else 'no affected Windows checks')
            print('Skipping Windows: ' + reason, file=sys.stderr)
        elif not any(command[0] == 'cargo' for command in commands):
            print('Skipping Cargo: only script checks selected.', file=sys.stderr)
        if not downloader_native(paths):
            print('Skipping native probes: no pinned downloader inputs changed.', file=sys.stderr)
        print('units=' + str(downloader_change(paths)).lower())
        print('native=' + str(downloader_native(paths)).lower())
        return 0
    if args.needs_downloaders:
        print('true' if downloader_change(paths) else 'false')
        return 0
    commands = list(checks(paths))
    if args.needs_rust:
        print('true' if any(command[0] == 'cargo' for command in commands) else 'false')
        return 0
    if not commands:
        print('No affected checks.')
    for command in commands:
        print('+', *command, flush=True)
        code = (run_behavior(command) if command[:2] == ['cargo', 'test']
                else subprocess.run(command, cwd=ROOT).returncode)
        if code:
            return code
    return 0


if __name__ == '__main__':
    sys.exit(main())
