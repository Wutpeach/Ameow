# Ameow — third-party notices

Open `THIRD_PARTY_NOTICES.html` in the installed licenses directory. On Windows,
use `versions/<version>/licenses/` or the portable root's `licenses/`. On macOS,
choose Show Package Contents and open `Contents/Resources/licenses/`.

The [packaging guide](distribution/packaging.md) describes how to reproduce the
offline document. Sources include [JetBrains Mono](assets/fonts/OFL.txt),
[icons](distribution/notices/icon-licenses.txt), [Rust](distribution/notices/rust-notices.txt),
[Mac additions](distribution/notices/rust-macos.txt), [Windows aria2](distribution/notices/aria2/windows-slim2.txt),
[GPLv3](assets/runtime-GPL-3.0.txt) and [Mac aria2](src/download/macos-runtime-licenses.txt).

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
