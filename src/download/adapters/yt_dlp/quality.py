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


class AmeowQualityPP(PostProcessor):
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
        return [], info
