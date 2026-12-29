<h1 align="center"><img src="site/public/ameow-logo.png" alt="Ameow app icon" width="48" align="middle"> Ameow</h1>

<p align="center">Your little desktop download cat. Just paste a link.</p>

Ameow is a desktop media downloader for editors and content creators. Collect videos and cover images, mark clips on supported video pages, and reuse browser sessions you authorize. Follow progress, manage the queue and check saved results from the floating window.

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><strong>Download Ameow</strong></a> ·
  <a href="https://wutpeach.github.io/Ameow/en/docs/"><strong>User manual</strong></a> ·
  <a href="README.md">简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><img src="https://img.shields.io/github/v/release/Wutpeach/Ameow?style=flat-square&amp;labelColor=30363d&amp;label=&amp;color=0b78d0&amp;logo=github&amp;logoColor=white" alt="Latest stable Ameow release" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><img src="https://img.shields.io/badge/Windows-x64-0b78d0?style=flat-square&amp;labelColor=30363d" alt="Windows x64" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><img src="https://img.shields.io/badge/macOS-arm64-0b78d0?style=flat-square&amp;labelColor=30363d&amp;logo=apple&amp;logoColor=white" alt="macOS Apple Silicon arm64" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/blob/main/Cargo.toml"><img src="https://img.shields.io/badge/Rust-GPUI-0b78d0?style=flat-square&amp;labelColor=30363d&amp;logo=rust&amp;logoColor=white" alt="Rust / GPUI" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-MIT-0b78d0?style=flat-square&amp;labelColor=30363d" alt="MIT license for the application code" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/actions/workflows/rust.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/Wutpeach/Ameow/rust.yml?style=flat-square&amp;labelColor=30363d&amp;branch=main&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="Ameow Rust Windows CI on the main branch" height="20"></a>
</p>

## What you can do

0.6.0 is unreleased. The current download is [v0.5.4](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4). The new features below require 0.6.0.

- **Download a video:** paste a video link and save the file to your chosen folder.
- **Download a clip:** use Peek and Marker on supported video pages to select the part you want.
- **Manage progress and quality:** follow the queue, cancel tasks, retry failures, and choose Highest, Balanced or Data saver.
- **Desktop tools:** open Notes, Screenshot or Recording from the corner of Full. Keep text and images in notes, and annotate or pin screenshots. In Normal mode, trim a recording before exporting an MP4 or a silent GIF.
- **Use a browser or scripts:** the optional extension adds page tools and session sync; the CLI shares the desktop queue.

Check the [yt-dlp site list](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md) for video support. Use a link to a single video when possible. Websites change; actual support depends on whether the link can be resolved and downloaded.

## Download and get started

| System | Package to choose |
| --- | --- |
| Windows x64 | [Installer or portable ZIP](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4) |
| Apple Silicon Mac, macOS 13 or later | [Mac ZIP](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4) |

No Intel Mac or Linux build is provided.

1. **Install and open.** Launch the Windows installer build from Start. For the portable build, extract everything and run `Ameow.exe`. On Mac, move `Ameow.app` to `/Applications` or `~/Applications` and open it from Finder.
2. **Choose a save folder.** Select a writable folder in Settings, or drop a folder onto the floating window. Follow the prompts to prepare download components online on first use.
3. **Paste a media link.** Paste into the floating window and follow progress in the queue. Collect the files from your save folder when the task finishes.

See the [installation guide](https://wutpeach.github.io/Ameow/en/docs/downloads/) and [user manual](https://wutpeach.github.io/Ameow/en/docs/) for detailed steps.

When upgrading from 0.5.4 to 0.6.0 on Windows, quit and run the full installer in the existing folder without uninstalling first. An in-app update leaves the old uninstaller in place. For portable use, extract to a new folder. On Mac, replace the whole app.

**PIN compatibility** — You can open and edit older pins in this version. Earlier versions cannot read new PIN records or older records saved again in this version. If you plan to switch back, save important pins as images first. An image preserves the view, but you cannot use it to restore the editing history in an older version.

The following examples use sample data.

## Your desktop cat

Move closer to the desktop cat to expand the floating window, paste a link or check tasks, then move away to tuck it back in. Keep the cat nearby and expand the controls when you need them.

<p align="center">
  <img src="docs/images/readme/desktop-cat.gif" alt="The Ameow desktop cat waits, expands into the download window as the pointer approaches, then returns when it leaves." width="400">
</p>

## Paste a link

Copy a media link and paste it into the floating window. By default, three downloads run at once. You can choose one to six in Settings. Additional tasks wait in the queue. Follow progress, cancel a task or retry a failure in the queue. Completed files go to the folder chosen when the task was submitted.

Eligible ordinary HTTP(S) files can use multiple connections; speed depends on the source and network. Components are prepared as needed. When video needs encoding, Ameow prefers an available GPU by default. Choose Automatic, GPU, or CPU under Video encoding in Download settings. Full and the queue show actual encoding in orange; compatible tracks are still copied.

<p align="center">
  <img src="docs/images/readme/paste-link.gif" alt="After a link is pasted into Ameow, the same example task moves from accepted to downloading." width="400">
</p>

## Keep the part you want

With the extension loaded, use Peek and Marker on a YouTube or Bilibili page playing a single on-demand video to adjust a clip range, then send it to the cat. Fast cuts are the default and may start or end near a keyframe. Enable Precise for re-encoding, which takes longer. The choice is retained when reopening the same work and resets for a different work.

<p align="center">
  <img src="docs/images/readme/clip-selection.gif" alt="A Peek example marks one second and extends the range to four seconds, with Precise off by default." width="560">
</p>

## Download from the browser

On a recognized video page, click the cat by the player to use your default quality. You can also open the extension and choose **Download current video**, even with the page capsule turned off for that site. Open **Download options** to change quality or, when available, choose **Download audio only** or **Download cover**. These choices apply just once.

For regular video downloads, the check mark on the cat means Ameow accepted the task. Check progress and results in the desktop app. Full shows the transcoding stage only while Ameow is actually re-encoding media.

For a first installation in Chrome or Edge (Chromium 120 or later), copy the path from **Set up extension** in Ameow. Enable Developer mode on the extensions page and choose **Load unpacked** to open that folder.

**Chrome and Edge extension** — In Settings → Maintenance, choose **Set up extension** and copy the current path. Reload Ameow at `chrome://extensions` or `edge://extensions`. If the path changed, remove the old entry and choose **Load unpacked** to select the new folder. Review the permissions, refresh open pages and check site sync.

Browser site access and session sync are separate. To sync, check the site and its subdomains, then choose **Allow & sync**.

<p align="center">
  <img src="docs/images/readme/popup-060-en.png" alt="The extension shows the current site, Download current video, Page capsule and Session sync." width="276">
</p>

## Frequently asked questions

**Do ordinary downloads require the extension or a login?**

No. You can try a regular link without a browser session. Load the extension when you want video-page clip tools or to reuse a session, and grant permission for the feature you need.

**Why do some links fail?**

Changes to a site, permissions, the network or download components can affect results. Start with the queue's error message, then retry or copy diagnostics as directed. See [troubleshooting](https://wutpeach.github.io/Ameow/en/docs/troubleshooting/) for specific steps.

**Where are my downloaded files?**

First check that the task has finished, including post-processing. Files go to the folder chosen when the task was submitted; changing the save folder affects new tasks. Double-click an empty area of the floating window to open the confirmed folder. See [save folders](https://wutpeach.github.io/Ameow/en/docs/desktop/output-folder/).

**Why is there no Mac Dock icon?**

Ameow runs from the menu bar by default. Use the cat icon there to open the app or Settings. Closing Settings does not quit the app.

## Development and contributing

Scripts and agents can use `ameow-cli` to submit tasks, query progress and wait for results in the same desktop queue. See the [CLI user guide](https://wutpeach.github.io/Ameow/en/docs/cli/) for installation and commands.

See [Contributing](CONTRIBUTING.md) for setup, builds and tests. Report problems or suggestions in [Issues](https://github.com/Wutpeach/Ameow/issues), with reproduction steps and diagnostics you have checked before sharing.

## License

Application code is licensed under [MIT](LICENSE). Third-party dependencies, download components and assets follow their own notices; see [Third-party notices](THIRD_PARTY_NOTICES.md).

---

[User manual](https://wutpeach.github.io/Ameow/en/docs/) · [Changelog](https://github.com/Wutpeach/Ameow/releases) · [简体中文](README.md) · [GIF sources](docs/images/readme/README.md)
