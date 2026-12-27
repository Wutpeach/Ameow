# Approved cat artwork

These transparent PNGs render the exact embedded artwork in the approved
Ameow-One-Cat-04.html prototype. No shapes or colors were redrawn.
Classic follows the resolved desktop theme. Blue and Apricot retain their
approved logo in the browser action and Popup. Milk, Ginger and Soot use the
approved head and eye layers on all three extension surfaces.

The input SHA-256 is recorded in source.json. From the repository root, rerun
the retained extractor with the approved HTML path and a Chromium executable.

    node browser-extension/tests/extract-cat-assets.mjs <One-Cat-04.html> <browser.exe>

The extractor uses a dedicated headless browser, writes only this directory,
and leaves the source prototype unchanged.
