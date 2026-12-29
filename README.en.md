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
  Ameow is a desktop downloader that stays out of the way as a little cat.<br>
  Move closer to open the floating window, paste a link, check progress or open your download folder.
</p>

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/latest"><strong>Download latest</strong></a> · <a href="https://wutpeach.github.io/Ameow/en/docs/downloads/">Install</a> · <a href="https://wutpeach.github.io/Ameow/en/docs/">Guide</a> · <a href="README.md">中文</a>
</p>

<br>

<h3 align="center">Browser extension</h3>

<p align="center">
  In Chrome or Edge, click the cat by the player to add a video to your <b>download queue</b>.<br>
  <b>Choose the quality</b> for this download. Some videos also let you save just the audio or cover image.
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
  On a YouTube or Bilibili video, click Clip to open the preview.<br>
  Drag either end of the blue range as you watch, then <b>save just the part you want</b>.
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
  Add arrows, notes or pixelation to a screenshot, or <b>pin it to your desktop</b>.<br>
  You can also record a region. In Normal mode, trim the recording in playback and export an <b>MP4 or silent GIF</b>.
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
  Keep reference images, editing ideas and a <b>checklist</b> in one note.<br>
  Notes <b>stay on top</b> as you switch apps. Close a note and find it again with search.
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
  <a href="https://github.com/Wutpeach/Ameow/releases/latest"><b>Windows x64</b></a> — Choose the installer or the portable ZIP. Extract the entire ZIP before running <code>Ameow.exe</code>.<br>
  <a href="https://github.com/Wutpeach/Ameow/releases/latest"><b>Apple Silicon Mac</b></a> — Requires macOS 13 or later. Move the app to Applications.
</p>

<p align="center">
  On first launch, choose a download folder and follow the prompts to get the download tools online.<br>
  You can paste links without the extension. Set it up to download or select clips directly on a page.
</p>

<div align="center">

<details>
<summary><strong>Upgrading and PIN compatibility</strong></summary>

<div align="left">

Follow the in-app prompts for routine updates. To refresh the Windows uninstaller, quit Ameow and run the full installer in the existing folder without uninstalling first. For manual updates, extract the entire portable ZIP to a new folder or replace the whole app on Mac.

**Older builds cannot read the new PIN format**, including older pins saved again in that format. Before downgrading, save important pins as images. Images preserve the picture without the editing history.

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
  Scripts and agents can submit tasks through the <a href="https://wutpeach.github.io/Ameow/en/docs/cli/">CLI</a> and share the desktop queue.<br>
  See the <a href="CONTRIBUTING.md">contributing guide</a> to get started. Report problems or suggest changes in <a href="https://github.com/Wutpeach/Ameow/issues">Issues</a>.
</p>

<p align="center"><sub><a href="LICENSE">MIT License</a> · <a href="THIRD_PARTY_NOTICES.md">Third-party notices</a></sub></p>
