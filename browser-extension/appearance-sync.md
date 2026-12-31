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
The approved transparent watercolor is the front-facing, little-tongue portrait.
The desktop uses the supplied 300 px artwork and 60 px icon unchanged. The extension
copies the 60 px icon byte for byte to `src/cats/huajuan.png` for the action and
player. Light outlines on dark cats are presentation effects, not painted into the files.

| Approved input | SHA-256 |
| --- | --- |
| huajuan-little-tongue.png (source, not bundled) | E22907FFA664D6B0AB5DB182B7704F924E7533B3A025373160E58E44D1D100DA |
| huajuan-little-tongue-300.png → assets/cat-appearance/huajuan-art.png | 048EA0F1B8FE76ECC79A4F77C1100B74C59AEB6EC8DF0B6581AC7E87636A3CEC |
| huajuan-little-tongue-60.png → assets/cat-appearance/huajuan.png | 10A2B7D2A9D3CA1264D30723730E9E1EEA0FD4E6D3A901EB13AC9841C56AC513 |
