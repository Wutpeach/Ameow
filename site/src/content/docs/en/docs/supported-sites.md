---
title: Supported links and quality
description: Supported video links, and download quality choices.
---

## Links you can paste

| Source | Supported entry |
| --- | --- |
| YouTube | Public single videos: watch, youtu.be, shorts, embed, live. |
| Bilibili | Public single videos: BV, av, b23.tv, including one specified part. |
| Xiaohongshu | Single-video notes; keep the full sharing URL and its parameters. |
| Douyin and Weibo | Try a single video post. Access and available formats vary. |
| Other public HTTP(S) links | Can be attempted. The downloader must identify and deliver a single video; arbitrary web pages are not guaranteed. |

YouTube and Bilibili playlist or series parameters are rejected; copy the specific video address. Unauthorized sites use anonymous attempts; you can also [authorize a site's session](../extension/). Login, membership, region, and site changes can affect downloads; see [download problems](../troubleshooting/#downloads).

<span id="quality"></span>

## Choose quality

Before submitting, choose in Full's right-click menu:

| Choice | Video height cap |
| --- | --- |
| Highest | No cap |
| Balanced (default) | 1080p |
| Saver | 480p |

Resolution and format depend on the site's media. Tasks and retries retain their submitted quality. The menu stays open after saving; choices are unavailable while saving, and failure keeps the previous value and shows a message.

If the site has no video format within the selected cap, the task shows **No format**. For example, Saver does not resize a source offered only at 1080p to 480p. Change quality and submit the link again; retrying the original task keeps its original quality.

Use the [extension menu](../extension/#page-tools) to choose quality for one download. Options depend on the current video. Reopen the menu if a resolution becomes unavailable. Audio-only downloads require an available audio track. Download cover saves the video’s cover image.

## File formats

For full SDR downloads, Ameow keeps compatible H.264 or HEVC Main (8-bit 4:2:0) video in MP4. It copies AAC-LC tracks and converts audio such as HE-AAC or Opus to AAC-LC without re-encoding compatible video. Silent sources stay silent. Other video formats such as VP9 and AV1 may need conversion to H.264. This takes longer and can affect quality and file size. HEVC import depends on your editor and system decoder.

Compatible full-range H.264 (8-bit 4:2:0) can also be copied without re-encoding. For full SDR videos, MP4 output can retain existing JPEG or PNG cover art and `mov_text` subtitle tracks. [Subtitles downloaded from the player](../extension/#subtitles) are saved separately.

Fast clips retain their keyframe boundaries. Precise clips are re-encoded for accurate time boundaries, aiming to produce compatible MP4 in that same pass. A task continues to show processing while conversion or verification is still running after the transfer ends.

HDR keeps its existing processing and output behavior. Ameow does not automatically convert HDR to SDR or guarantee that every HDR source works directly in editing software. If [an editor has no sound](../troubleshooting/#editor-audio), keep the original and check the file and the editor's support.
