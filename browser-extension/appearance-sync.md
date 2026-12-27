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
