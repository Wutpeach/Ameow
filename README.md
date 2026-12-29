<h1 align="center"><img src="site/public/ameow-logo.png" alt="Ameow 应用图标" width="48" align="middle"> Ameow</h1>

<p align="center">桌面上的下载小猫，贴个链接就开工。</p>

Ameow 是面向后期和内容创作者的桌面素材下载工具。采集视频和封面，在支持的视频页面圈选片段，也可复用自己授权的浏览器会话。下载进度、队列和保存结果都在桌面浮窗里查看。

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><strong>下载 Ameow</strong></a> ·
  <a href="https://wutpeach.github.io/Ameow/docs/"><strong>使用手册</strong></a> ·
  <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><img src="https://img.shields.io/github/v/release/Wutpeach/Ameow?style=flat-square&amp;labelColor=30363d&amp;label=&amp;color=0b78d0&amp;logo=github&amp;logoColor=white" alt="Ameow 最新正式版本" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><img src="https://img.shields.io/badge/Windows-x64-0b78d0?style=flat-square&amp;labelColor=30363d" alt="Windows x64" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4"><img src="https://img.shields.io/badge/macOS-arm64-0b78d0?style=flat-square&amp;labelColor=30363d&amp;logo=apple&amp;logoColor=white" alt="macOS Apple Silicon arm64" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/blob/main/Cargo.toml"><img src="https://img.shields.io/badge/Rust-GPUI-0b78d0?style=flat-square&amp;labelColor=30363d&amp;logo=rust&amp;logoColor=white" alt="Rust / GPUI" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-MIT-0b78d0?style=flat-square&amp;labelColor=30363d" alt="应用代码 MIT 许可" height="20"></a>
  <a href="https://github.com/Wutpeach/Ameow/actions/workflows/rust.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/Wutpeach/Ameow/rust.yml?style=flat-square&amp;labelColor=30363d&amp;branch=main&amp;label=CI&amp;logo=githubactions&amp;logoColor=white" alt="Ameow main 分支 Rust Windows CI 状态" height="20"></a>
</p>

## 能做什么

0.6.0 尚未发布。当前下载为 [v0.5.4](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4)，以下新功能需使用 0.6.0。

- **下载视频**：粘贴作品链接，将视频保存到指定目录。
- **片段下载**：在支持的视频页面，用 Peek 和 Marker 选出需要的一段。
- **队列与画质**：查看进度、取消任务、重试失败项，选择最高、均衡或省流量。
- **桌面工具**：从 Full 角落打开便笺、截图或录屏。在便笺里整理文字和参考图，标注或钉住截图。普通录制可在回放中选段，导出 MP4 或无声 GIF。
- **浏览器与脚本**：可选扩展提供页面工具和登录态同步；CLI 与桌面共用同一队列。

视频站点可查 [yt-dlp 支持列表](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md)。请优先使用单个视频的作品链接。站点会变化，最终以实际解析与下载结果为准。

## 下载与上手

| 系统 | 选择的下载包 |
| --- | --- |
| Windows x64 | [安装程序或便携 ZIP](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4) |
| Apple Silicon Mac，macOS 13 或更新 | [Mac ZIP](https://github.com/Wutpeach/Ameow/releases/tag/v0.5.4) |

Intel Mac 和 Linux 没有对应构建。

1. **安装并打开。** Windows 安装版从开始菜单启动；便携版完整解压后运行 `Ameow.exe`。Mac 将 `Ameow.app` 移入 `/Applications` 或 `~/Applications`，从 Finder 打开。
2. **选好保存位置。** 在设置中选择可写文件夹，也可把文件夹拖入浮窗。首次使用按提示联网准备下载组件。
3. **粘贴媒体链接。** 在浮窗粘贴链接，打开队列查看进度；完成后到保存目录取文件。

详细步骤见[安装指南](https://wutpeach.github.io/Ameow/docs/downloads/)和[使用手册](https://wutpeach.github.io/Ameow/docs/)。

从 0.5.4 升级到 0.6.0 时，Windows 安装版请正常退出后用新版完整安装程序覆盖原目录，无需先卸载。应用内更新不会替换旧卸载器。便携版请解压到新目录，Mac 请替换完整 App。

**PIN 贴图兼容性**：新版能打开并继续编辑旧记录。新建的记录，以及在新版重新保存过的旧记录，旧版都无法读取。如果打算换回旧版，请先把重要贴图另存为图片。图片只保留画面，回到旧版后无法用它恢复编辑历史。

以下动图使用示例数据演示操作。

## 桌面小猫

需要下载时，靠近桌面小猫展开浮窗，粘贴链接或查看任务；离开后收回。空闲时保留小猫，需要操作时再展开。

<p align="center">
  <img src="docs/images/readme/desktop-cat.gif" alt="Ameow 桌面小猫待机，靠近时展开下载浮窗，离开后收回小猫。" width="400">
</p>

## 粘贴链接

复制媒体链接，在浮窗粘贴。默认同时下载 3 个任务，可在设置中调整为 1 至 6 个。其余任务排队等待。可在队列中查看进度、取消任务或重试失败项。完成的文件保存在任务提交时选定的目录。

适用的普通 HTTP(S) 文件可使用多连接传输，实际速度取决于来源与网络。组件按任务需要准备。需要转码时，默认优先使用本机可用的 GPU；可在下载设置的「视频编码」中选择自动、GPU 或 CPU。Full 和队列以橙色显示实际转码阶段，兼容轨道继续复制。

<p align="center">
  <img src="docs/images/readme/paste-link.gif" alt="在 Ameow 浮窗粘贴链接后，同一个示例任务从受理转入下载进度。" width="400">
</p>

## 切片功能

加载扩展后，在 YouTube 或 Bilibili 的单作品点播页面，用 Peek 和 Marker 调整片段选区，再交给小猫。默认快速粗切，实际边界可能落在关键帧附近；开启「精确」会重新编码，耗时更长。同一作品重新打开保留选择，换作品重置。

<p align="center">
  <img src="docs/images/readme/clip-selection.gif" alt="Peek 示例在 1 秒处设置 Marker，并将片段范围扩展至 4 秒；精确开关默认关闭。" width="560">
</p>

## 在浏览器里下载

在可识别的视频页，点击播放器旁的猫头按默认画质下载。也可打开扩展，点击「下载当前视频」，即使本站的页面胶囊已关闭也能用。展开本次下载选项可改选画质，或在可用时选择「仅下载音频」「下载封面」。这些选择只对本次生效。

普通视频提交后，网页猫头上的小勾只表示任务已受理。到桌面端查看进度和结果。只有实际转码时，Full 才会显示「转码中」。

Chrome 或 Edge（Chromium 120 或更新）首次加载时，请在「配置扩展」复制路径，到扩展管理页启用开发者模式，选择「加载已解压的扩展程序」并打开对应目录。

**Chrome 和 Edge 扩展**：在「设置 → 更新与维护」中选择「配置扩展」，复制当前路径。打开 `chrome://extensions` 或 `edge://extensions` 重载 Ameow。若路径变了，先移除旧加载项，再选择「加载已解压的扩展程序」并选中新目录。按提示确认权限，刷新已打开的网页并检查站点同步状态。

浏览器的网站访问与登录态同步分开管理。需要同步时请核对站点及其子域，再选择「授权并同步」。

<p align="center">
  <img src="docs/images/readme/popup-060-zh.png" alt="扩展显示当前站点、下载当前视频、页面胶囊和登录态同步。" width="276">
</p>

## 常见问题

**普通下载必须装扩展或登录吗？**

不需要。普通链接可直接匿名尝试下载；需要视频页面上的片段工具，或希望复用已有登录态时，再加载扩展并按用途授权。

**为什么有些链接下载失败？**

站点、权限、网络或下载组件变化都可能影响结果。先看队列中的错误提示，按提示重试或复制诊断；具体处理见[排查问题](https://wutpeach.github.io/Ameow/docs/troubleshooting/)。

**下载的文件在哪里？**

先确认任务已完成，后处理未结束时继续等待。文件写入任务提交时的目录；之后更改保存位置只影响新任务。可双击浮窗空白处打开已确认目录，详见[保存位置](https://wutpeach.github.io/Ameow/docs/desktop/output-folder/)。

**Mac 为什么没有 Dock 图标？**

Ameow 默认从菜单栏运行。点击菜单栏猫咪图标打开应用或设置；关闭设置窗口不会退出应用。

## 开发与贡献

脚本与 Agent 可通过 `ameow-cli` 提交任务、查询进度和等待结果，与桌面共用同一队列；安装和命令见 [CLI 用户指南](https://wutpeach.github.io/Ameow/docs/cli/)。

开发环境、构建与测试见[贡献指南](CONTRIBUTING.md)。问题和建议可提交到 [Issues](https://github.com/Wutpeach/Ameow/issues)，附上复现步骤和经过检查的诊断信息。

## 许可

应用代码采用 [MIT 许可](LICENSE)。第三方依赖、下载组件和素材遵循各自声明，见[第三方说明](THIRD_PARTY_NOTICES.md)。

---

[使用手册](https://wutpeach.github.io/Ameow/docs/) · [更新记录](https://github.com/Wutpeach/Ameow/releases) · [English](README.en.md) · [动图来源](docs/images/readme/README.md)
