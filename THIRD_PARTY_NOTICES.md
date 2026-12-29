# Ameow — third-party notices

离线查看：在本目录用文本编辑器打开下列文件。Rust 许可按组件名和版本索引，
按整行查找对应的 T 或 M 编号即可阅读完整条款。

Open the files below in a text editor. In Rust notices, look up the component
and version, then find the matching text number on its own line.

- Ameow MIT — Windows: ../LICENSE, macOS: Ameow-MIT.txt
- JetBrains Mono, SIL Open Font License — JetBrains-Mono-OFL.txt
- Icons, ISC and Feather MIT — icon-licenses.txt
- Rust dependencies and standard library — rust-notices.txt (T numbers)
- Browser extension — see LICENSES.txt in the browser-extension folder

## Windows

- aria2, authors, GPLv2 and linked libraries — aria2-windows.txt
- GPLv3 — runtime-GPL-3.0.txt
- Source commit and material hashes — license-inputs.json

## macOS

- Additional Rust dependencies — rust-macos.txt (M numbers, T numbers above)
- aria2, GPLv2, authors, CPython and pip — macos-runtime-licenses.txt
- Runtime sources and scope — macos-runtime-notice-inputs.md
- FFmpeg and ffprobe GPLv3 — runtime-GPL-3.0.txt
- Deno and yt-dlp — deno-MIT.txt and yt-dlp-zipapp.txt

The Rust inventory includes build tools and procedural macros. Inclusion does
not imply that every package is linked. On-demand downloads have separate
licenses and source obligations. The matching source tree retains the original
texts, hashes and audits in distribution/notices.

## Source review limits

mac@0.1.1 declares MIT/Apache-2.0 in its locked source but did not include a
LICENSE file. This distribution uses its declared Apache-2.0 option and supplies
the ASF's complete standard text, retaining the original declaration in the source audit.
seahash@4.1.0 declares MIT; its upstream directly following commit adds the missing
MIT license text, which is supplied here and identified as a later supplement.
Neither locked source supplied a copyright notice; no replacement was invented.
The source inventory records these upstream omissions separately from supplied texts.
Exact historical tags for three
icons, brand redistribution rights, applicable MSVC terms and separately acquired
runtime/source obligations remain in the source audit. These notices do not
constitute legal approval or claim that those open questions have been resolved.
