# Appearance refresh timing

Mounted capsules read the last confirmed appearance from local extension storage.
Storage change events update their cat and theme without contacting the native host.
The repeated 800ms player-binding checks and task-status reads never request appearance.

The extension refreshes appearance on browser startup, extension installation,
the existing one-minute sync alarm, existing permission-removal reconciliation,
opening the settings Popup, and explicit
video download, quality-menu or cover actions. Page actions share the existing
three-second request throttle; Popup and scheduled refreshes request fresh data.
Opening a new video page adds no separate appearance request.

While the desktop connection is unavailable, all surfaces keep the last confirmed
appearance. A later explicit or scheduled refresh updates that cache on reconnect.
There are no additional alarms, permissions, services or high-frequency refresh loops.

## Huajuan artwork

The seventh desktop appearance uses the wire name `huajuan` and the English label Huajuan.
The approved transparent watercolor is the front-facing, open-mouth portrait (B, “啊呜”).
The desktop uses the supplied 300 px artwork and 60 px icon unchanged. The extension
copies the 60 px icon byte for byte to `src/cats/huajuan.png` for the action and
player. Light outlines on dark cats are presentation effects, not painted into the files.

| Approved input | SHA-256 |
| --- | --- |
| open-2.png (source, not bundled) | 1AAEAD1EDC2ED66E24A323B24A217A294CA484D16E2FBBA52FA8AFFCFCBE9666 |
| open-2-300.png → assets/cat-appearance/huajuan-art.png | D7BE37135F2600C6244809ADC81E56A6993828A7F70FA7E23900A84D469E841D |
| open-2-60.png → assets/cat-appearance/huajuan.png | A098E59A3E164B9581DFFD51CDA34BF811B73A0ACED8D162FF6B878E44920147 |
