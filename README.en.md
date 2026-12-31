<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/v7-hero-dark.webp">
    <img src="docs/images/readme/v7-hero-light.webp" width="100%" alt="Ameow desktop downloader. Paste a link to get started. The banner shows cat styles, download progress and the queue.">
  </picture>
</p>

<p align="center">
  <a href="https://wutpeach.github.io/Ameow/en/docs/downloads/#windows"><img src="docs/images/readme/badge-windows.svg" alt="Windows x64"></a>&nbsp;<a href="https://wutpeach.github.io/Ameow/en/docs/downloads/#mac"><img src="docs/images/readme/badge-macos.svg" alt="macOS 13+ · Apple Silicon"></a>
  <a href="Cargo.toml"><img src="docs/images/readme/badge-rust.svg" alt="Rust / GPUI"></a>&nbsp;<a href="LICENSE"><img src="docs/images/readme/badge-license.svg" alt="License MIT"></a>
</p>

<p align="center">
  Ameow is a little desktop cat that downloads videos for you.<br>
  It sits quietly in a corner of your screen. Hover over the cat, paste a video link and let it finish the download.
</p>

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/latest"><strong>Download latest</strong></a> · <a href="https://wutpeach.github.io/Ameow/en/docs/downloads/">Install</a> · <a href="https://wutpeach.github.io/Ameow/en/docs/">Guide</a> · <a href="README.md">中文</a>
</p>

<br>

<h3 align="center">Browser extension</h3>

<p align="center">
  In Chrome or Edge, click the <b>cat by the player</b> to download the video you’re watching.<br>
  Choose a quality in the extension for this download only. Your usual settings stay the same. Some videos also let you save just the audio or cover.<br>
  For videos with separate subtitles, choose Quality → Download subtitles by the player and pick a language.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/v7-web-dark.webp">
    <img src="docs/images/readme/v7-web-light.webp" width="100%" alt="Soot rests on Ginger and Milk. The Ameow controls sit at the top right of the player, alongside a view of the extension popup.">
  </picture>
</p>

<br>

<h3 align="center">Video clips</h3>

<p align="center">
  Sometimes all I want from a ten-minute video is the few seconds when the cat yawns.<br>
  Click Clip on a YouTube or Bilibili video. Drag the ends of the blue selection, preview it and <b>save just that part</b>.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/v7-clip-dark.webp">
    <img src="docs/images/readme/v7-clip-light.webp" width="100%" alt="Milk naps on the page and yawns in the clip preview. The blue range below the preview marks the clip to save.">
  </picture>
</p>

<br>

<h3 align="center">Screenshots, pins and screen recording</h3>

<p align="center">
  A screenshot and an arrow can save a lot of explaining.<br>
  Following a tutorial? <b>Pin the screenshot</b> to your desktop. If it’s easier to show the steps, record the same area. In Normal mode, you can trim the recording and save an MP4 or a silent GIF.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/v7-capture-dark.webp">
    <img src="docs/images/readme/v7-capture-light.webp" width="100%" alt="A selection around Ginger waving on a web page. A red arrow points to a button, with the capture toolbar below and arrow styles on the right.">
  </picture>
</p>

<br>

<h3 align="center">Desktop notes</h3>

<p align="center">
  When you’re editing a video, paste a reference image into a note and add a few things to do.<br>
  The note stays in view when you switch back to your editor. Close it and you can find it again with search.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/v7-notes-dark.webp">
    <img src="docs/images/readme/v7-notes-light.webp" width="100%" alt="A note titled “Soot and Friends” with reference images for the opening and closing shots and a checklist.">
  </picture>
</p>

<br>

<h3 align="center">Download and install</h3>

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/latest"><b>Windows x64</b></a> comes as an installer or a portable ZIP. Extract the entire ZIP before running <code>Ameow.exe</code>.<br>
  <a href="https://github.com/Wutpeach/Ameow/releases/latest"><b>Apple Silicon Mac</b></a> requires macOS 13 or later. Unzip Ameow and move it to Applications.
</p>

<p align="center">
  On first launch, choose a folder for your videos and follow the prompts to set up the download tools. If you have trouble downloading the tools, try the <b>Offline edition</b>.<br>
  You can paste links without the extension. Install it to download a video or pick a clip right on the page.
</p>

<div align="center">

<details>
<summary><strong>Upgrading and PIN compatibility</strong></summary>

<div align="left">

Follow the in-app prompts for routine updates. To refresh the Windows uninstaller, quit Ameow and run the full installer in the existing folder without uninstalling first. For manual updates, extract the entire portable ZIP to a new folder or replace the whole app on Mac.

**PIN compatibility** — You can still edit older pins. Versions that don’t support the current format can’t open pins created or saved again in it. Before downgrading, export important pins as images. Exported images don’t include your edit history.

</div>

</details>

</div>

<div align="center">

<details>
<summary>Install or reload the browser extension</summary>

<div align="left">

In Settings → Maintenance → Set up extension, copy the current path. Open the extensions page in Chrome or Edge, enable Developer mode, click Load unpacked and select that folder. Chromium 120 or later is required.

When prompted, reload the extension, review site access and refresh the page. If the path changes, remove the old entry and load the new folder. To sync a signed-in session, confirm the site and its subdomains.

You can manage site access and session sync separately. The check mark on the cat means Ameow accepted your request. Check the desktop queue for progress and results.

</div>

</details>

</div>

<div align="center">

<details>
<summary>Why does my clip start or end at a slightly different time?</summary>

<div align="left">

Fast clipping is the default. It can place the start or end near a keyframe. For more accurate timing, turn on Precise. Ameow will re-encode the clip, which takes longer.

</div>

</details>

</div>

<div align="center">

<details>
<summary>Which sites work? What if a download fails?</summary>

<div align="left">

See the [list of sites supported by yt-dlp](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md). Site changes, permissions and network conditions can affect downloads. Copy a link to a single video and check the message in the queue. Follow the [troubleshooting guide](https://wutpeach.github.io/Ameow/en/docs/troubleshooting/) to retry or copy diagnostics.

</div>

</details>

</div>

<br>

<h3 align="center">Development and contributions</h3>

<p align="center">
  Scripts and agents can use the <a href="https://wutpeach.github.io/Ameow/en/docs/cli/">CLI</a> to add downloads to the same queue you see on your desktop.<br>
  To get involved, start with the <a href="CONTRIBUTING.md">contributing guide</a>.<br>
  If something feels awkward or you have an idea, come talk to us in <a href="https://github.com/Wutpeach/Ameow/issues">Issues</a>.
</p>

<p align="center"><sub><a href="LICENSE">MIT License</a> · <a href="THIRD_PARTY_NOTICES.md">Third-party notices</a></sub></p>
