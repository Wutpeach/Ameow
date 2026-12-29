from collections import defaultdict
import re

from yt_dlp.postprocessor.common import PostProcessor


def known_audio(row):
    # Keep unknown codec markers aligned with SourceAudio::codec.
    codec = row.get('acodec')
    if not isinstance(codec, str):
        return False
    codec = codec.strip()
    return (codec not in ('', 'none', 'unknown', 'N/A', 'n/a', '?')
            and len(codec) <= 64 and codec.isascii()
            and all(c.isalnum() or c in '_-.' for c in codec))


def copy_candidate(row):
    # Extractor hints only. The downloaded streams still need probing.
    if (str(row.get('dynamic_range') or '').upper().startswith(('HDR', 'HLG', 'DV', 'PQ'))
            or row.get('color_transfer') in ('smpte2084', 'arib-std-b67')
            or row.get('pix_fmt') not in (None, 'yuv420p', 'yuvj420p')
            or str(row.get('bit_depth') or 8) != '8'):
        return False
    codec = str(row.get('vcodec') or '').lower()
    profile = str(row.get('profile') or '').lower()
    if codec in ('h264', 'avc', 'avc1', 'avc3') or re.fullmatch(r'avc[13]\.(42|4d|58|64)[0-9a-f]{4}', codec):
        return profile in ('', 'baseline', 'constrained baseline', 'main', 'high')
    hevc = codec in ('hevc', 'h265', 'hev1', 'hvc1') or codec.startswith(('hev1.1.', 'hvc1.1.'))
    return hevc and profile in ('', 'main')


def audio_preference(row):
    codec = str(row.get('acodec') or '').lower()
    return (codec == 'mp4a.40.2', codec == 'aac')


def prefer_compatible(formats):
    # yt-dlp already sorted worst to best. Keep native slots across qualities,
    # track layouts and languages. Missing dimensions never establish equality.
    groups = defaultdict(list)
    for index, row in enumerate(formats):
        audio_only = row.get('vcodec') == 'none'
        if audio_only:
            if not known_audio(row):
                continue
        elif not row.get('_ameow_short_edge') or row['_ameow_audio_viable'] != 'yes':
            continue
        key = (audio_only, row.get('acodec') == 'none', row.get('width'), row.get('height'),
               row.get('fps'), row.get('dynamic_range'), row.get('color_transfer'),
               row.get('language'), row.get('language_preference'), row.get('audio_channels'),
               row.get('asr'), row.get('quality'))
        groups[key].append(index)

    def preference(row):
        return (known_audio(row), copy_candidate(row), audio_preference(row))

    for indices in groups.values():
        if len(indices) > 1:
            rows = sorted((formats[i] for i in indices), key=preference)
            for i, row in zip(indices, rows):
                formats[i] = row


class AmeowQualityPP(PostProcessor):
    def __init__(self, downloader=None, precise='no'):
        super().__init__(downloader)
        self.precise = precise == 'yes'

    def run(self, info):
        formats = info.get('formats') or [info]
        source_audio = any(known_audio(row) for row in formats)
        separate_audio = any(row.get('vcodec') == 'none' and known_audio(row) for row in formats)
        for row in [info, *formats]:
            unjoined = source_audio and not separate_audio and row.get('acodec') == 'none' and row.get('vcodec') != 'none'
            row['_ameow_audio_viable'] = 'no' if unjoined else 'yes'
            edge = None
            width, height = row.get('width'), row.get('height')
            if all(isinstance(n, (int, float)) and not isinstance(n, bool) and n > 0 for n in (width, height)):
                edge = min(width, height)
                if isinstance(edge, float) and edge.is_integer():
                    edge = int(edge)
                row['_ameow_short_edge'] = f'edge{edge}'
            else:
                row.pop('_ameow_short_edge', None)
            # yt-dlp supports equality, but not numeric comparisons on custom fields.
            # Unknown dimensions remain eligible for presets, never for an exact edge.
            row['_ameow_balanced'] = 'yes' if edge is None or edge <= 1080 else 'no'
            row['_ameow_saver'] = 'yes' if edge is None or edge <= 480 else 'no'
        if not self.precise and len(formats) > 1:
            prefer_compatible(formats)
        return [], info
