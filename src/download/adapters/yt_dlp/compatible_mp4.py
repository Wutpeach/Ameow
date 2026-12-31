"""Application-owned output policy; loaded only in one isolated transfer process."""
import itertools
import json
import math
import os
import re
import secrets
import socket
import subprocess
import sys
import threading
from contextlib import suppress

from yt_dlp.downloader import external
from yt_dlp.postprocessor import ffmpeg
from yt_dlp.postprocessor.common import PostProcessor
from yt_dlp.postprocessor.ffmpeg import FFmpegMergerPP, FFmpegPostProcessor, FFmpegPostProcessorError
from yt_dlp.utils import PostProcessingError, prepend_extension, replace_extension


_RUNS = itertools.count(1)
_VIDEO_ENCODERS = {
    'libx264': ('-preset', 'faster', '-crf', '18', '-threads', '4'),
    'h264_nvenc': ('-preset', 'p5', '-tune', 'hq', '-rc', 'vbr', '-cq', '18', '-b', '0',
                   '-spatial-aq', '1', '-temporal-aq', '1'),
    'h264_qsv': ('-preset', 'medium', '-global_quality', '20'),
    'h264_amf': ('-quality', 'balanced', '-rc', 'cqp', '-qp_i', '20', '-qp_p', '22'),
    'h264_videotoolbox': ('-q', '65', '-allow_sw', '0'),
}


def _event(run, state, kind, encoder):
    print('AMEOW_ENCODING=' + json.dumps(dict(run=run, state=state, kind=kind, encoder=encoder),
                                        separators=(',', ':')), flush=True)


def _video_options(encoder, suffix):
    settings = _VIDEO_ENCODERS[encoder]
    args = ['-c' + suffix, encoder]
    for index in range(0, len(settings), 2):
        args += [settings[index] + suffix, settings[index + 1]]
    return [*args, '-fps_mode' + suffix, 'passthrough', '-enc_time_base' + suffix, 'demux']


def _encoder_failure(message, encoder, returncode=1):
    if (encoder == 'libx264' or returncode < 0
            or returncode in (0, 255, 3221225786)):
        return False
    message = message.lower()
    if encoder not in message:
        return False
    excluded = ('received signal', 'immediate exit requested', 'keyboardinterrupt',
                'server returned', 'http error', '403 forbidden', '429 too many',
                'connection timed out', 'connection reset', 'connection refused', 'input/output error',
                'no space left', 'permission denied', 'error opening input',
                'error opening output', 'error writing trailer', 'error submitting a packet',
                'invalid data found when processing input')
    if any(token in message for token in excluded):
        return False
    failures = {
        'h264_nvenc': ('cannot load nvcuda', 'cannot load nvencodeapi', 'no nvenc capable devices',
                       'openencodesessionex failed', 'initializeencoder failed',
                       'driver does not support the required nvenc', 'unsupported device',
                       'no capable devices found'),
        'h264_qsv': ('error initializing an internal mfx session', 'error creating a mfx session',
                     'error initializing a mfx session', 'unsupported (-3)', 'device failed (-17)'),
        'h264_amf': ('amfrt64.dll failed to open', 'cannot load amfrt', 'amf failed to initialise',
                     'amf failed to initialize', 'createcomponent(amfvideoencoder',
                     'amf initialise failed', 'no capable devices found'),
        'h264_videotoolbox': ('cannot create compression session', 'error creating compression session',
                              'videotoolbox session failed', 'hardware encoder is not available'),
    }
    return any(token in message for token in failures.get(encoder, ()))


def _encoding_kind(options):
    video = any(arg.startswith('-c:v:') for arg in options)
    audio = any(arg.startswith('-c:a:') for arg in options)
    return 'av' if video and audio else 'video' if video else 'audio' if audio else None


def _duration_us(inputs):
    # Use the downloaded video, never a remote duration or an audio-only input.
    videos = [(s, item.get('format') or {}) for item in inputs for s in item['streams']
              if _main_video(s)]
    if len(videos) != 1:
        return None
    video, container = videos[0]
    duration = _positive(video.get('duration')) or _positive(container.get('duration'))
    if duration and duration < 2**53 / 1_000_000:
        return int(duration * 1_000_000) or None


class _LiveProgressProcess(ffmpeg.Popen):
    @classmethod
    def run(cls, cmd, **kwargs):
        # yt-dlp otherwise buffers stdout in communicate() until FFmpeg exits.
        # Inherit the supervised stdout pipe, keeping stderr and cancellation native.
        if '-progress' in cmd and 'pipe:1' in cmd:
            kwargs['stdout'] = None
        return super().run(cmd, **kwargs)


class _Skipped(Exception):
    """Only raised after the targeted FFmpeg process has settled."""


class _SkipControl:
    def __init__(self, run):
        self.run = run
        self.stopped = False
        self.thread = None
        self.sock = None

    def start(self, process):
        if process.poll() is not None:
            return
        try:
            self.token = str(1 + secrets.randbelow(2**64 - 1))
            self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            self.sock.bind(('127.0.0.1', 0))
            self.address = self.sock.getsockname()
            thread = threading.Thread(target=self._receive, args=(process,), daemon=True)
            thread.start()
            self.thread = thread
            sys.stdout.write(f'AMEOW_SKIP_READY={self.run}:{self.address[1]}:{self.token}\n')
            sys.stdout.flush()
        except (OSError, RuntimeError):
            self.close()

    def _receive(self, process):
        expected = f'skip:{self.token}'.encode('ascii')
        with suppress(OSError):
            while True:
                packet, peer = self.sock.recvfrom(65535)
                if peer == self.address and not packet:
                    return
                if peer[0] == '127.0.0.1' and packet == expected:
                    if process.poll() is None:
                        process.kill()
                        self.stopped = True
                    return

    def close(self):
        if self.thread is not None:
            # Wake the blocking receiver even when no skip was requested.
            try:
                self.sock.sendto(b'', self.address)
            except OSError:
                with suppress(OSError):
                    self.sock.shutdown(socket.SHUT_RDWR)
            self.thread.join()
            self.thread = None
        if self.sock is not None:
            self.sock.close()


def _encoding_process(run):
    class EncodingProcess(_LiveProgressProcess):
        def __init__(self, cmd, **kwargs):
            super().__init__(cmd, **kwargs)
            if '-i' in cmd and any(arg.startswith(('-c:v:', '-c:a:')) for arg in cmd):
                self.control.start(self)

        @classmethod
        def run(cls, cmd, **kwargs):
            cls.control = _SkipControl(run)
            try:
                result = super().run(cmd, **kwargs)
            finally:
                cls.control.close()
            # Natural success racing a click still owns the completed encode.
            if cls.control.stopped and result[2] in (-9, 1):
                raise _Skipped(cls.control.token)
            return result

    return EncodingProcess


def _run_output(pp, streams, preserve_hdr, invoke, whole=True, duration_us=None, skippable=False):
    encoder = pp.get_param('_ameow_encoder', 'libx264')
    ext, options, _ = _options(streams, preserve_hdr, encoder, whole)
    kind = _encoding_kind(options)
    selected = encoder if kind != 'audio' else 'aac'
    for attempt in range(2):
        run = next(_RUNS)
        diagnostic = []
        original_debug = pp.write_debug
        def debug(message, *args, **kwargs):
            diagnostic.append(str(message)[-65536:])
            del diagnostic[:-2]
            return original_debug(message, *args, **kwargs)
        pp.write_debug = debug
        original_popen = ffmpeg.Popen
        try:
            if kind is None:
                invoke(options)
                return ext
            _event(run, 'begin', kind, selected)
            if whole and duration_us and kind in ('video', 'av'):
                print(f'AMEOW_VIDEO_TIME={run}:{duration_us}', flush=True)
                options = [*options, '-nostats', '-stats_period', '0.5', '-progress', 'pipe:1']
                ffmpeg.Popen = _LiveProgressProcess
            if whole and skippable:
                ffmpeg.Popen = _encoding_process(run)
            invoke(options)
            return ext
        except FFmpegPostProcessorError:
            stderr = diagnostic[-1] if diagnostic else ''
            if re.search(r'^\[(?:out#\d+/)?(?:mp4|matroska) @ [\da-fA-F]+\] (?:Could not write header|Error writing trailer)\b', stderr, re.M):
                raise PostProcessingError('E_MEDIA_MUX') from None
            if attempt or kind in (None, 'audio') or not _encoder_failure('\n'.join(diagnostic), selected):
                raise
        finally:
            ffmpeg.Popen = original_popen
            pp.write_debug = original_debug
            if kind:
                _event(run, 'end', kind, selected)
        _event(run, 'recovery', kind, selected)
        selected = 'libx264'
        ext, options, _ = _options(streams, preserve_hdr, selected, whole)


_NATIVE_FFMPEG_CALL = external.FFmpegFD._call_downloader


def _precise_call(fd, filename, info):
    if not info.get('_ameow_precise'):
        return _NATIVE_FFMPEG_CALL(fd, filename, info)
    encoder = info['_ameow_precise_encoder']
    original_popen = external.Popen
    for attempt in range(2):
        tail = bytearray()
        run = next(_RUNS)
        started = False
        class EncodingProcess(original_popen):
            def __init__(self, *args, **kwargs):
                nonlocal started
                kwargs['stderr'] = subprocess.PIPE
                _event(run, 'begin', 'precise', encoder)
                started = True
                super().__init__(*args, **kwargs)
                self._ameow_reader = threading.Thread(target=self._drain, daemon=True)
                self._ameow_reader.start()

            def _drain(self):
                while data := self.stderr.read1(4096):
                    tail.extend(data)
                    del tail[:-65536]
                    # Native FFmpeg progress still inherits stdout. Preserve its
                    # stderr diagnostics without holding an unbounded transcript.
                    stream = getattr(sys.stderr, 'buffer', None)
                    if stream is not None:
                        stream.write(data)
                        stream.flush()
                    else:
                        sys.stderr.write(data.decode('utf-8', 'replace'))

            def wait(self, *args, **kwargs):
                result = super().wait(*args, **kwargs)
                if hasattr(self, '_ameow_reader'):
                    self._ameow_reader.join()
                return result

        external.Popen = EncodingProcess
        try:
            result = _NATIVE_FFMPEG_CALL(fd, filename, info)
        finally:
            external.Popen = original_popen
            if started:
                _event(run, 'end', 'precise', encoder)
        if (attempt or not _encoder_failure(tail.decode('utf-8', 'replace'), encoder, result)):
            return result
        _event(run, 'recovery', 'precise', encoder)
        # The old FFmpeg has settled. Reuse only this frozen native invocation;
        # yt-dlp has not returned a final download failure or restarted.
        encoder = 'libx264'
        info = dict(info, downloader_options=dict(info.get('downloader_options') or {}))
        info['downloader_options']['ffmpeg_args_out'] = [
            *info['_ameow_precise_prefix'], *_precise_options(encoder, info['_ameow_precise_hdr']),
        ]


def _precise_options(encoder, hdr):
    # Uppercase V excludes attached pictures even before the owned cut can be probed.
    return ['-c:v', 'copy', *_video_options(encoder, ':V'), '-c:a', 'aac',
            '-f', 'matroska' if hdr else 'mp4', '-movflags', '+faststart']


def _hdr(stream):
    # Primaries and bit depth alone are not HDR. Unknown wide-gamut material
    # stays on the old path; explicit SDR transfer does not create an HDR exception.
    transfer = stream.get('color_transfer')
    sdr_transfers = ('bt709', 'smpte170m', 'smpte240m', 'gamma22', 'gamma28',
                     'iec61966-2-1', 'iec61966-2-4', 'bt1361e', 'bt2020-10', 'bt2020-12')
    return (transfer in ('smpte2084', 'arib-std-b67')
            or any(any(word in str(data.get('side_data_type', '')).lower()
                       for word in ('mastering display', 'content light', 'dovi', 'hdr'))
                   for data in stream.get('side_data_list', []))
            or (stream.get('color_primaries') == 'bt2020' and transfer not in sdr_transfers))


def _native_hdr(info):
    formats = info.get('requested_formats') or [info]
    return any(str(fmt.get('dynamic_range') or '').upper().startswith(('HDR', 'HLG', 'DV'))
               for fmt in [info, *formats])


def _rate(value):
    try:
        num, den = str(value).split('/')
        rate = float(num) / float(den)
        return rate if math.isfinite(rate) and rate > 0 else None
    except (ValueError, ZeroDivisionError):
        return None


def _positive(value):
    try:
        number = float(value)
        return number if math.isfinite(number) and number > 0 else None
    except (TypeError, ValueError):
        return None


def _main_video(stream):
    return stream.get('codec_type') == 'video' and not stream.get('disposition', {}).get('attached_pic')


def _source(streams, options=()):
    videos = [s for s in streams if _main_video(s)]
    if not videos:
        raise PostProcessingError('E_MEDIA_UNVERIFIED: output video evidence missing')
    if len(videos) != 1:
        raise PostProcessingError('E_MEDIA_TRACKS')
    auxiliary = []
    for stream in streams:
        kind, codec = stream.get('codec_type'), stream.get('codec_name')
        if kind == 'audio' or _main_video(stream):
            continue
        if not ((kind == 'video' and codec in ('mjpeg', 'png'))
                or (kind == 'subtitle' and codec == 'mov_text')):
            raise PostProcessingError('E_MEDIA_TRACKS')
        auxiliary.append(codec)
    video = videos[0]
    rotation = next((s['rotation'] for s in video.get('side_data_list', [])
                     if s.get('side_data_type') == 'Display Matrix' and 'rotation' in s), 0)
    average, nominal = _rate(video.get('avg_frame_rate')), _rate(video.get('r_frame_rate'))
    # Matroska may echo nominal fps without measuring packet cadence. Require
    # frame-count/duration evidence before treating the reported average as CFR.
    frames, duration = _positive(video.get('nb_frames')), _positive(video.get('duration'))
    measured = frames / duration if frames and duration else None
    fps = average if (average and nominal and measured
                      and abs(average - nominal) <= nominal * 0.001
                      and abs(measured - average) <= average * 0.001) else None
    return dict(width=video.get('width'), height=video.get('height'),
                fps=fps, auxiliary=sorted(auxiliary), rotation=rotation,
                autorotate=_encoding_kind(options) in ('video', 'av'),
                audio_channels=[s.get('channels') for s in streams if s.get('codec_type') == 'audio'])


def _keep_hevc(streams, whole):
    videos = [s for s in streams if _main_video(s)]
    return (whole and len(videos) == 1 and videos[0].get('codec_name') == 'hevc'
            and videos[0].get('profile') == 'Main' and videos[0].get('pix_fmt') == 'yuv420p'
            and not _hdr(videos[0]))


def _whole(info):
    return info.get('section_start') is None and info.get('section_end') is None


def _options(streams, preserve_hdr=False, encoder='libx264', whole=True):
    preserve_hdr = preserve_hdr or any(_hdr(s) for s in streams if _main_video(s))
    options = ['-c', 'copy']
    if preserve_hdr:
        return 'mkv', options, False
    video_index = audio_index = 0
    changed = False
    for stream in streams:
        kind = stream.get('codec_type')
        if kind == 'video':
            index = video_index
            video_index += 1  # -map retains covers in the video stream numbering.
            if not _main_video(stream):
                continue
            if _keep_hevc(streams, whole):
                options += [f'-tag:v:{index}', 'hvc1']
                changed |= stream.get('codec_tag_string') != 'hvc1'
            elif (stream.get('codec_name') != 'h264'
                    or not (stream.get('pix_fmt') == 'yuv420p'
                            or (stream.get('pix_fmt') == 'yuvj420p' and stream.get('color_range') == 'pc'))
                    or stream.get('profile') not in ('Baseline', 'Constrained Baseline', 'Main', 'High')):
                options += [*_video_options(encoder, f':v:{index}'),
                            f'-pix_fmt:v:{index}', 'yuv420p']
                changed = True
        elif kind == 'audio':
            if stream.get('codec_name') != 'aac' or stream.get('profile') != 'LC':
                # Preserve channel layout; no -ac, and no fixed mono/stereo bitrate for surround.
                options += [f'-c:a:{audio_index}', 'aac', f'-profile:a:{audio_index}', 'aac_low',
                            f'-b:a:{audio_index}', str(96000 * max(2, stream.get('channels') or 2))]
                changed = True
            audio_index += 1
    return 'mp4', options, changed


def _skip_source(info, inputs):
    if not _whole(info) or info.get('is_live') or info.get('_ameow_precise'):
        return None
    duration = _duration_us(inputs)
    streams = [s for item in inputs for s in item['streams']]
    videos = [s for s in streams if _main_video(s)]
    if not duration or len(videos) != 1 or any(not item['streams'] for item in inputs):
        return None
    if any(s.get('codec_name') in (None, '', 'unknown', 'none') for s in streams):
        return None
    source = _source(streams)
    if not all(_positive(n) for n in [source['width'], source['height'], *source['audio_channels']]):
        return None
    if not source['audio_channels'] and any(
            row.get('acodec') not in (None, '', 'unknown', 'none', 'N/A', 'n/a', '?')
            for row in (info.get('requested_formats') or [info])):
        return None
    return dict(source, compatible_mp4=False, duration=duration / 1_000_000,
                video_codec=videos[0]['codec_name'],
                audio_codecs=[s['codec_name'] for s in streams if s.get('codec_type') == 'audio'])


class _CompatibleMergerPP(FFmpegPostProcessor):
    def run(self, info):
        paths = info['__files_to_merge']
        inputs = [self.get_metadata_object(path) for path in paths]
        streams = [s for item in inputs for s in item['streams']]
        preserve_hdr = _native_hdr(info)
        ext, options, _ = _options(streams, preserve_hdr, whole=_whole(info))
        source = _source(streams, options)
        merge_options = []
        audio_index = 0
        for item in inputs:
            for stream in item['streams']:
                if stream.get('codec_type') == 'audio':
                    if stream.get('codec_name') == 'aac' and item.get('format', {}).get('format_name') in ('aac', 'mpegts'):
                        merge_options += [f'-bsf:a:{audio_index}', 'aac_adtstoasc']
                    audio_index += 1
        filename = replace_extension(info['filepath'], ext, info['ext'])
        temporary = prepend_extension(filename, 'temp')
        # Keep all selected tracks, including multiple audio tracks; unsupported muxing fails.
        for index in range(len(paths)):
            merge_options += ['-map', str(index)]
        self.to_screen('Merging selected tracks into ' + ext.upper())
        skip_source = _skip_source(info, inputs)
        try:
            _run_output(self, streams, preserve_hdr,
                        lambda options: self.run_ffmpeg_multiple_files(paths, temporary, [*options, *merge_options]),
                        whole=_whole(info), duration_us=_duration_us(inputs), skippable=bool(skip_source))
        except _Skipped as skipped:
            with suppress(FileNotFoundError):
                os.remove(temporary)
            ext = 'mkv'
            filename = replace_extension(info['filepath'], ext, info['ext'])
            temporary = prepend_extension(filename, 'temp')
            self.run_ffmpeg_multiple_files(paths, temporary, ['-c', 'copy', *merge_options])
            # Never accept a skip receipt from extractor-controlled metadata.
            self._downloader._ameow_skip = (filename, dict(skip_source, container=ext, skipped_encoding=str(skipped)))
        os.replace(temporary, filename)
        info.update(filepath=filename, ext=ext, _ameow_source_media=source)
        return paths, info


class AmeowOutputPolicyPP(PostProcessor):
    def __init__(self, downloader=None, encoder='libx264'):
        super().__init__(downloader)
        if encoder not in _VIDEO_ENCODERS:
            raise PostProcessingError('Unsupported application encoding choice')
        self._encoder = encoder
        if downloader is not None:
            downloader.params['_ameow_encoder'] = encoder

    def run(self, info):
        if self._downloader is not None:
            self._downloader.params['_ameow_encoder'] = self._encoder
        info.pop('_ameow_output', None)
        info.pop('_ameow_source_media', None)
        # The native merger has no plugin override hook. Scope this replacement to
        # the application-owned child, retaining native PP hooks and process ownership.
        FFmpegMergerPP.run = _CompatibleMergerPP.run
        external.FFmpegFD._call_downloader = _precise_call
        if info.get('section_start') is not None or info.get('section_end') is not None:
            precise = self.get_param('force_keyframes_at_cuts', False)
            hdr = _native_hdr(info)
            options = dict(info.get('downloader_options') or {})
            args = []
            if precise:
                encoder = 'libx264' if hdr else self.get_param('_ameow_encoder', 'libx264')
                info['_ameow_precise'] = True
                info['_ameow_precise_encoder'] = encoder
                info['_ameow_precise_hdr'] = hdr
                prefix = list(options.get('ffmpeg_args_out', []))
                if not info.get('requested_formats'):
                    prefix += ['-map', '0']
                info['_ameow_precise_prefix'] = prefix
                args = [*prefix, *_precise_options(encoder, hdr)]
                # Keep native depth/color until the owned output can be probed.
                # Ordinary 8-bit SDR already becomes the target in this single pass.
            # Fast copy must also accept codecs MP4 cannot mux. Inspect the owned
            # cut before conversion; do not preflight remote inputs or switch cut modes.
            else:
                args += ['-f', 'matroska', '-movflags', '+faststart']
                if not info.get('requested_formats'):
                    args += ['-map', '0']
                args = [*options.get('ffmpeg_args_out', []), *args]
            options['ffmpeg_args_out'] = args
            info['downloader_options'] = options
        return [], info


class AmeowCompatibleMP4PP(FFmpegPostProcessor):
    def run(self, info):
        path = info['filepath']
        pending = getattr(self._downloader, '_ameow_skip', None)
        if pending is not None:
            del self._downloader._ameow_skip
            if pending[0] != path or not _whole(info):
                raise PostProcessingError('E_MEDIA_UNVERIFIED: unexpected merged path')
            info['_ameow_output'] = pending[1]
            return [], info
        probe = self.get_metadata_object(path)
        streams = probe['streams']
        ext, options, changed = _options(streams, _native_hdr(info), whole=_whole(info))
        source = info.get('_ameow_source_media') or _source(streams, options)
        source = {key: source.get(key) for key in ('width', 'height', 'fps', 'audio_channels',
                                                    'auxiliary', 'rotation', 'autorotate')}
        container = probe.get('format', {}).get('format_name', '').split(',')
        brand = str(probe.get('format', {}).get('tags', {}).get('major_brand') or '').strip()
        right_container = ('mov' in container and brand and brand != 'qt'
                           if ext == 'mp4' else 'matroska' in container)
        filename = replace_extension(path, ext, info['ext'])
        if changed or not right_container:
            temporary = prepend_extension(filename, 'compatible.temp')
            self.to_screen('Preparing compatible MP4' if ext == 'mp4' else 'Preserving HDR output')
            skip_source = _skip_source(info, [probe])
            try:
                _run_output(self, streams, _native_hdr(info),
                            lambda encoding: self.run_ffmpeg(path, temporary, ['-map', '0', *encoding]),
                            whole=_whole(info), duration_us=_duration_us([probe]), skippable=bool(skip_source))
            except _Skipped as skipped:
                with suppress(FileNotFoundError):
                    os.remove(temporary)
                # Match the verifier's Matroska family extension, including WebM.
                ext = 'mp4' if right_container else 'mkv'
                filename = replace_extension(path, ext, info['ext'])
                deleted = []
                if right_container or 'matroska' in container:
                    if path != filename:
                        os.replace(path, filename)
                else:
                    temporary = prepend_extension(filename, 'copy.temp')
                    self.run_ffmpeg(path, temporary, ['-map', '0', '-c', 'copy'])
                    os.replace(temporary, filename)
                    if path != filename:
                        deleted = [path]
                info.update(filepath=filename, ext=ext,
                            _ameow_output=dict(skip_source, container=ext, skipped_encoding=str(skipped)))
                return deleted, info
            os.replace(temporary, filename)
            deleted = [path] if path != filename else []
        else:
            deleted = []
            if path != filename:
                os.replace(path, filename)
        if ext == 'mp4':
            source['video_codec'] = 'hevc' if _keep_hevc(streams, _whole(info)) else 'h264'
        info.update(filepath=filename, ext=ext, _ameow_output=dict(compatible_mp4=ext == 'mp4', **source))
        return deleted, info
