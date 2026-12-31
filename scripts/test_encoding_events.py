"""Lightweight output-policy protocol checks; no network, FFmpeg or user media."""
import contextlib
import importlib.util
import io
import json
import socket
import threading
from pathlib import Path
import unittest
from unittest.mock import patch

from yt_dlp import YoutubeDL


SOURCE = Path(__file__).resolve().parents[1] / 'src/download/adapters/yt_dlp/compatible_mp4.py'
spec = importlib.util.spec_from_file_location('ameow_encoding_test', SOURCE)
policy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(policy)


def video(codec='h264'):
    return dict(codec_type='video', codec_name=codec, pix_fmt='yuv420p', profile='High',
                width=320, height=180, avg_frame_rate='30/1', r_frame_rate='30/1')


def audio(codec='aac'):
    return dict(codec_type='audio', codec_name=codec, profile='LC', channels=6)


def events(stream):
    result = [json.loads(line.removeprefix('AMEOW_ENCODING=')) for line in stream.getvalue().splitlines()
              if line.startswith('AMEOW_ENCODING=')]
    for event in result:
        assert set(event) == {'run', 'state', 'kind', 'encoder'}, event
    return result


class EncodingEvents(unittest.TestCase):
    def setUp(self):
        self.ydl = YoutubeDL({'quiet': True, 'noprogress': True})
        self.merger = policy.FFmpegMergerPP.run
        self.native = policy.external.FFmpegFD._call_downloader
        self.output = io.StringIO()

    def tearDown(self):
        policy.FFmpegMergerPP.run = self.merger
        policy.external.FFmpegFD._call_downloader = self.native
        self.ydl.close()

    def compatible(self, streams, encoder='libx264', container='mov,mp4', failure=None):
        self.ydl.params['_ameow_encoder'] = encoder
        pp = policy.AmeowCompatibleMP4PP(self.ydl)
        probe = dict(streams=streams, format=dict(format_name=container, tags=dict(major_brand='isom')))
        calls = []
        def ffmpeg(source, target, options):
            calls.append(options)
            if failure and len(calls) == 1:
                pp.write_debug(failure)
                raise policy.FFmpegPostProcessorError('Conversion failed!')
        with patch.object(pp, 'get_metadata_object', return_value=probe), \
                patch.object(pp, 'run_ffmpeg', side_effect=ffmpeg), \
                patch.object(policy.os, 'replace'), contextlib.redirect_stdout(self.output):
            pp.run(dict(filepath='owned.mkv', ext='mkv'))
        return calls, events(self.output)

    def test_mux_error_requires_explicit_ffmpeg_output_failure(self):
        for streams in ([video('vp9')], [video()]):
            with self.assertRaisesRegex(policy.PostProcessingError, '^E_MEDIA_MUX$'):
                self.compatible(streams, container='matroska', failure='[out#0/mp4 @ 0000ffee] Could not write header: secret')
            with self.assertRaises(policy.FFmpegPostProcessorError):
                self.compatible(streams, container='matroska', failure='Conversion failed!')

    @contextlib.contextmanager
    def simulate_encoder(self, *, click=True, completed=False):
        # Exercise the scoped Popen subclass and actual loopback protocol without
        # starting a process. Returning from native run stands for process settlement.
        killed = threading.Event()
        calls = []
        def launched(proc, cmd, **kwargs):
            proc.poll = lambda: None
            proc.kill = killed.set
            calls.append(cmd)
            if '-progress' in cmd:
                self.assertIsNone(kwargs['stdout'])

        def communicate(proc, **kwargs):
            if click:
                ready = next(line for line in self.output.getvalue().splitlines()
                             if line.startswith('AMEOW_SKIP_READY='))
                run, port, token = map(int, ready.split('=')[1].split(':'))
                self.assertEqual(run, events(self.output)[-1]['run'] if events(self.output) else 1)
                self.assertTrue(0 < token < 2**64)
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
                    for _ in range(2):
                        sender.sendto(f'skip:{token}'.encode(), ('127.0.0.1', port))
                self.assertTrue(killed.wait(2))
            proc.poll = lambda: 0
            proc.returncode = 0 if completed or not killed.is_set() else -9
            return '', ''

        with patch.object(policy.subprocess.Popen, '__init__', launched), \
                patch.object(policy.subprocess.Popen, '__exit__', return_value=False), \
                patch.object(policy._LiveProgressProcess, 'communicate_or_kill', communicate), \
                patch.object(policy.os, 'remove'), patch.object(policy.os, 'replace'), \
                contextlib.redirect_stdout(self.output):
            yield calls

    def test_single_skip_preserves_audio_and_live_progress_without_recovery(self):
        self.ydl.params['_ameow_encoder'] = 'h264_qsv'
        pp = policy.AmeowCompatibleMP4PP(self.ydl)
        probe = dict(streams=[dict(video('vp9'), duration='10', nb_frames='300'), audio('opus')],
                     format=dict(format_name='mov,mp4', tags=dict(major_brand='isom')))
        def invoke(source, target, options):
            policy.ffmpeg.Popen.run(['ffmpeg', '-i', source, *options, target])
        with self.simulate_encoder() as calls, patch.object(pp, 'get_metadata_object', return_value=probe), \
                patch.object(pp, 'run_ffmpeg', side_effect=invoke):
            deleted, result = pp.run(dict(filepath='owned.mp4', ext='mp4'))
        self.assertEqual(deleted, [])
        self.assertEqual(len(calls), 1)
        self.assertIn('-progress', calls[0])
        self.assertEqual([e['state'] for e in events(self.output)], ['begin', 'end'])
        token = self.output.getvalue().split('AMEOW_SKIP_READY=')[1].splitlines()[0].split(':')[-1]
        self.assertEqual(result['_ameow_output'], dict(skipped_encoding=token, container='mp4',
                         rotation=0, autorotate=False, auxiliary=[],
                         compatible_mp4=False, video_codec='vp9', width=320, height=180,
                         duration=10, fps=30, audio_channels=[6], audio_codecs=['opus']))

    def test_single_skip_preserves_webm_and_remuxes_transport_without_encoding(self):
        for container, ext, copies in [('matroska,webm', 'webm', []), ('mpegts', 'ts', [['-map', '0', '-c', 'copy']])]:
            self.output = io.StringIO()
            pp = policy.AmeowCompatibleMP4PP(self.ydl)
            probe = dict(streams=[dict(video('vp9'), duration='5')], format=dict(format_name=container))
            operations = []
            def invoke(source, target, options):
                operations.append(options)
                if len(operations) == 1:
                    policy.ffmpeg.Popen.run(['ffmpeg', '-i', source, *options, target])
            with self.simulate_encoder(), patch.object(pp, 'get_metadata_object', return_value=probe), \
                    patch.object(pp, 'run_ffmpeg', side_effect=invoke):
                _, info = pp.run(dict(filepath=f'owned.{ext}', ext=ext))
            self.assertEqual(operations[1:], copies)
            self.assertEqual(info['filepath'], 'owned.mkv')
            self.assertEqual(info['_ameow_output']['container'], 'mkv')
            self.assertEqual(info['_ameow_output']['audio_codecs'], [])

    def test_skip_merge_copies_every_input_and_never_reencodes(self):
        pp = policy._CompatibleMergerPP(self.ydl)
        probes = [dict(streams=[dict(video(), duration='5')]), dict(streams=[audio('opus'), audio()])]
        operations = []
        def merge(paths, target, options):
            operations.append(options)
            if len(operations) == 1:
                policy.ffmpeg.Popen.run(['ffmpeg', '-i', paths[0], *options, target])
        paths = ['v.mp4', 'a.mka']
        with self.simulate_encoder(), patch.object(pp, 'get_metadata_object', side_effect=probes), \
                patch.object(pp, 'run_ffmpeg_multiple_files', side_effect=merge):
            removed, info = pp.run({'filepath': 'owned.mkv', 'ext': 'mkv', '__files_to_merge': paths})
            final = policy.AmeowCompatibleMP4PP(self.ydl)
            with patch.object(final, 'get_metadata_object', side_effect=AssertionError):
                _, result = final.run(info)
        self.assertEqual(removed, paths)
        self.assertEqual(operations[1:], [['-c', 'copy', '-map', '0', '-map', '1']])
        self.assertEqual(result['_ameow_output']['audio_codecs'], ['opus', 'aac'])
        self.assertEqual(result['_ameow_output']['container'], 'mkv')
        self.assertEqual([e['kind'] for e in events(self.output)], ['audio', 'audio'])
        self.assertFalse(hasattr(self.ydl, '_ameow_skip'))

    def test_invalid_packets_cannot_stop_process_and_shutdown_wakes_receiver(self):
        control = policy._SkipControl(7)
        calls = []
        process = type('Process', (), {'poll': lambda _: None, 'kill': lambda _: calls.append(True)})()
        with contextlib.redirect_stdout(self.output):
            control.start(process)
            thread = control.thread
            try:
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
                    packet = f'skip:{control.token}'.encode()
                    for bad in (b'', b'skip:0', packet + b'\n', packet + b'\0', b' ' + packet, packet + b'1' * 128):
                        sender.sendto(bad, control.address)
            finally:
                control.close()
        self.assertEqual(calls, [])
        self.assertFalse(thread.is_alive())

    def test_racing_completion_wins_and_unavailable_listener_does_not_fail_encode(self):
        for unavailable in (False, True):
            self.output = io.StringIO()
            with self.simulate_encoder(click=not unavailable, completed=True), contextlib.ExitStack() as stack:
                if unavailable:
                    stack.enter_context(patch.object(policy.socket, 'socket', side_effect=OSError))
                result = policy._encoding_process(1).run(['ffmpeg', '-i', 'video', '-c:v:0', 'libx264'])
            self.assertEqual(result[2], 0)
            self.assertEqual('AMEOW_SKIP_READY=' in self.output.getvalue(), not unavailable)

    def test_clip_invalid_probe_and_metadata_cannot_authorize_skip(self):
        probe = dict(streams=[dict(video('vp9'), duration='10')])
        for info in ({'section_start': 0}, {'section_end': 2}, {'_ameow_precise': True}, {'is_live': True}):
            self.assertIsNone(policy._skip_source(info, [probe]))
        for streams in ([video()], [audio()], [dict(video(), duration='10'), audio() | {'channels': 0}]):
            self.assertIsNone(policy._skip_source({}, [dict(streams=streams)]))
        self.assertIsNone(policy._skip_source({'acodec': 'aac'}, [probe]))
        self.assertEqual(policy._skip_source({}, [probe])['audio_codecs'], [])
        forged = {'skipped_encoding': '42', 'compatible_mp4': False}
        pp = policy.AmeowCompatibleMP4PP(self.ydl)
        with patch.object(pp, 'get_metadata_object', return_value=probe), patch.object(pp, 'run_ffmpeg'), \
                patch.object(policy.os, 'replace'), contextlib.redirect_stdout(self.output):
            _, result = pp.run(dict(filepath='owned.mp4', ext='mp4', _ameow_output=forged,
                                    _ameow_source_media=forged, _ameow_skip=forged))
        self.assertNotIn('skipped_encoding', result['_ameow_output'])
        self.assertNotIn('AMEOW_SKIP_READY=', self.output.getvalue())

    def test_duration_uses_the_owned_video_input_only(self):
        probe = dict(streams=[video('vp9')], format={'duration': '10.25'})
        sound = dict(streams=[audio()], format={'duration': '60'})
        self.assertEqual(policy._duration_us([sound, probe]), 10_250_000)
        self.assertIsNone(policy._duration_us([sound]))
        self.assertIsNone(policy._duration_us([probe, probe]))
        for value in ('nan', '-2', '0', 'inf', 'N/A', None):
            probe['format']['duration'] = value
            self.assertIsNone(policy._duration_us([probe]))
        probe['streams'][0]['duration'] = '10.0'
        self.assertEqual(policy._duration_us([probe]), 10_000_000)

    def test_live_output_is_scoped_to_video_and_restarts_with_the_encoder(self):
        original = policy.ffmpeg.Popen
        video_input = dict(video('vp9'), duration='30')
        calls, observed = self.compatible([video_input, audio()], 'h264_qsv',
                                           failure='[h264_qsv] Error creating a MFX session: -9.')
        headers = [line for line in self.output.getvalue().splitlines() if line.startswith('AMEOW_VIDEO_TIME=')]
        self.assertEqual(headers, [f"AMEOW_VIDEO_TIME={e['run']}:30000000" for e in observed if e['state'] == 'begin'])
        self.assertEqual([opts.count('-progress') for opts in calls], [1, 1])
        self.assertIs(policy.ffmpeg.Popen, original)
        for streams in [[video('vp9')], [dict(video(), duration='30'), audio('opus')]]:
            self.output = io.StringIO()
            calls, _ = self.compatible(streams)
            self.assertNotIn('-progress', calls[0])
            self.assertNotIn('AMEOW_VIDEO_TIME=', self.output.getvalue())

    def test_needed_tracks_and_copy_are_distinct(self):
        for streams, kind in [([video(), audio()], None), ([video(), audio('opus')], 'audio'),
                              ([video('vp9'), audio()], 'video'), ([video('vp9'), audio('opus')], 'av')]:
            with self.subTest(kind=kind):
                self.output = io.StringIO()
                calls, observed = self.compatible(streams)
                if kind is None:
                    self.assertEqual(calls, [])
                    self.assertEqual(observed, [])
                else:
                    self.assertEqual([e['state'] for e in observed], ['begin', 'end'])
                    self.assertEqual(observed[0]['kind'], kind)
                    self.assertEqual(observed[0]['encoder'], 'aac' if kind == 'audio' else 'libx264')
                    self.assertEqual(observed[0]['run'], observed[1]['run'])

    def test_remux_hdr_and_silent_copy_emit_no_encoding(self):
        for streams in ([video()], [dict(video('vp9'), color_transfer='smpte2084'), audio('opus')]):
            self.output = io.StringIO()
            _, observed = self.compatible(streams, container='matroska')
            self.assertEqual(observed, [])

    def test_hardware_error_recovers_once_with_new_run(self):
        calls, observed = self.compatible([video('vp9'), audio('opus')], 'h264_qsv',
                                           failure='[h264_qsv] Error creating a MFX session: -9.')
        self.assertEqual([e['state'] for e in observed], ['begin', 'end', 'recovery', 'begin', 'end'])
        self.assertEqual([e['encoder'] for e in observed], ['h264_qsv'] * 3 + ['libx264'] * 2)
        self.assertGreater(observed[3]['run'], observed[0]['run'])
        self.assertIn('h264_qsv', calls[0])
        self.assertIn('libx264', calls[1])

    def test_unknown_network_and_cancellation_never_retry(self):
        for failure in ('Unknown encoder failure', 'HTTP error 403 Forbidden',
                        'Error creating a MFX session: -9. Immediate exit requested'):
            self.output = io.StringIO()
            with self.assertRaises(policy.FFmpegPostProcessorError):
                self.compatible([video('vp9')], 'h264_qsv', failure=failure)
            self.assertEqual([e['state'] for e in events(self.output)], ['begin', 'end'])

    def test_failed_cpu_recovery_is_final(self):
        self.ydl.params['_ameow_encoder'] = 'h264_qsv'
        pp = policy.AmeowCompatibleMP4PP(self.ydl)
        probe = dict(streams=[video('vp9')], format=dict(format_name='matroska'))
        calls = []
        def fail(source, target, options):
            calls.append(options)
            pp.write_debug('[h264_qsv] Error creating a MFX session: -9.')
            raise policy.FFmpegPostProcessorError('Conversion failed!')
        with patch.object(pp, 'get_metadata_object', return_value=probe), \
                patch.object(pp, 'run_ffmpeg', side_effect=fail), contextlib.redirect_stdout(self.output):
            with self.assertRaises(policy.FFmpegPostProcessorError):
                pp.run(dict(filepath='owned.mkv', ext='mkv'))
        self.assertEqual(len(calls), 2)
        self.assertEqual([e['state'] for e in events(self.output)],
                         ['begin', 'end', 'recovery', 'begin', 'end'])

    def test_policy_keeps_fast_copy_and_hdr_separate(self):
        self.ydl.params['force_keyframes_at_cuts'] = True
        pp = policy.AmeowOutputPolicyPP(self.ydl, encoder='h264_nvenc')
        info = dict(section_start=1, section_end=2, dynamic_range='SDR')
        pp.run(info)
        self.assertIn('h264_nvenc', info['downloader_options']['ffmpeg_args_out'])
        self.assertIn('-c:V', info['downloader_options']['ffmpeg_args_out'])
        self.assertIn('copy', info['downloader_options']['ffmpeg_args_out'])
        self.assertTrue(info['_ameow_precise'])
        hdr = dict(section_start=1, section_end=2, dynamic_range='HDR10')
        pp.run(hdr)
        self.assertIn('libx264', hdr['downloader_options']['ffmpeg_args_out'])
        self.assertIn('matroska', hdr['downloader_options']['ffmpeg_args_out'])
        self.ydl.params['force_keyframes_at_cuts'] = False
        fast = dict(section_start=1, section_end=2)
        pp.run(fast)
        self.assertNotIn('_ameow_precise', fast)
        self.assertNotIn('h264_nvenc', fast['downloader_options']['ffmpeg_args_out'])

    def test_policy_can_attach_downloader_after_construction(self):
        pp = policy.AmeowOutputPolicyPP(encoder='h264_nvenc')
        pp.set_downloader(self.ydl)
        pp.run({})
        self.assertEqual(self.ydl.params['_ameow_encoder'], 'h264_nvenc')

    def test_precise_native_operation_recovers_without_restarting_downloader(self):
        self.ydl.params['force_keyframes_at_cuts'] = True
        info = dict(section_start=1, section_end=2, dynamic_range='SDR')
        policy.AmeowOutputPolicyPP(self.ydl, encoder='h264_qsv').run(info)
        invocations = []
        class Process:
            def __init__(self, *args, **kwargs):
                self.stderr = io.BufferedReader(io.BytesIO(
                    b'[h264_qsv] Error creating a MFX session: -9.' if len(invocations) == 1 else b''))
                self.returncode = 171 if len(invocations) == 1 else 0
            def __enter__(self):
                return self
            def __exit__(self, *args):
                self.wait()
            def wait(self, *args, **kwargs):
                return self.returncode
        def native(fd, filename, current):
            invocations.append(current['downloader_options']['ffmpeg_args_out'])
            with policy.external.Popen(['owned-ffmpeg']) as proc:
                return proc.wait()
        fd = type('Downloader', (), {'params': self.ydl.params})()
        with patch.object(policy.external, 'Popen', Process), \
                patch.object(policy, '_NATIVE_FFMPEG_CALL', native), \
                contextlib.redirect_stdout(self.output), contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(policy._precise_call(fd, 'owned.part', info), 0)
        observed = events(self.output)
        self.assertEqual([e['state'] for e in observed], ['begin', 'end', 'recovery', 'begin', 'end'])
        self.assertTrue(all(e['kind'] == 'precise' for e in observed))
        self.assertIn('h264_qsv', invocations[0])
        self.assertIn('libx264', invocations[1])
        self.assertEqual(len(invocations), 2)

    def test_precise_cancellation_ends_and_propagates(self):
        info = dict(_ameow_precise=True, _ameow_precise_encoder='h264_qsv')
        fd = type('Downloader', (), {'params': self.ydl.params})()
        def interrupted(fd, filename, info):
            with policy.external.Popen(['unused']):
                raise KeyboardInterrupt
        class Process:
            def __init__(self, *args, **kwargs):
                self.stderr = io.BufferedReader(io.BytesIO(b''))
            def __enter__(self):
                return self
            def __exit__(self, *args):
                self.wait()
            def wait(self, *args, **kwargs):
                return 255
        with patch.object(policy.external, 'Popen', Process), \
                patch.object(policy, '_NATIVE_FFMPEG_CALL', interrupted), \
                contextlib.redirect_stdout(self.output):
            with self.assertRaises(KeyboardInterrupt):
                policy._precise_call(fd, 'owned.part', info)
        self.assertEqual([e['state'] for e in events(self.output)], ['begin', 'end'])

    def test_precise_preflight_failure_emits_no_encoding(self):
        info = dict(_ameow_precise=True, _ameow_precise_encoder='h264_qsv')
        with patch.object(policy, '_NATIVE_FFMPEG_CALL', return_value=False), \
                contextlib.redirect_stdout(self.output):
            self.assertFalse(policy._precise_call(None, 'owned.part', info))
        self.assertEqual(events(self.output), [])


if __name__ == '__main__':
    unittest.main()
