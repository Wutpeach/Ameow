# Appearance refresh timing

Mounted capsules read the last confirmed cat and resolved theme from local extension
storage. Changes reach already mounted players through storage events. The player
binding checks, hover quality prefetch, task status and one-minute sync alarm never
ask the native host for appearance. Session sync, permission cleanup, extension
identity reporting and development reload checks keep their existing schedules.

Startup, installation and opening the settings Popup request fresh appearance.
On browsers with window focus events, returning from another application also
refreshes it. Moving directly between browser windows does not. The worker filters
brief focus gaps between different windows (120 ms), combines returns for 180 ms
and spaces foreground reads by at least 1.2 seconds. A return during an older
read gets a trailing check. An intervening fresh read can satisfy that return.
Only the away flag and successfully applied icon path use browser session storage.

Explicit page downloads, quality-menu lookups, audio and cover requests share a
10-second appearance throttle and never wait for the result. An already populated
quality menu needs no new lookup. The last confirmed choice survives disconnects;
a later foreground return, Popup or eligible action checks again. An unchanged
cat and theme require no appearance write. The toolbar uses the resolved asset
name, so a theme-only change redraws only a theme-dependent icon. A failed icon
update can retry on the next refresh. Compact display preferences are not a cat
selection. No dedicated native connection, extra permission or polling is needed.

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
