export async function ensurePageCapsule(popup) {
  // The hidden initial false is a placeholder until pages-status resolves.
  const ready = 'button#toggle-tools:enabled:not([data-initial-value])';
  const toggle = popup.locator(ready + ':is([aria-pressed="true"], [aria-pressed="false"])');
  await toggle.waitFor({ state: 'visible' });
  if (await toggle.getAttribute('aria-pressed') === 'false') {
    await popup.locator(ready + '[aria-pressed="false"]').click();
  }
  await popup.locator(ready + '[aria-pressed="true"]').waitFor({ state: 'visible' });
}

// Exercise the remaining I/O controls instead of the removed time editor.
export async function markRange(page, start = 1.25, end = 4.75) {
  const video = page.locator(".ameow-peek video, .ameow-peek bwp-video");
  const time = await video.evaluate(video => video.currentTime);
  await page.locator("ameow-peek-controls [data-action=marker]").focus();
  for (const [key, value] of [["KeyI", start], ["KeyO", end]]) {
    await video.evaluate((video, value) => { video.currentTime = value; }, value);
    await page.waitForFunction(value => {
      const video = document.querySelector('.ameow-peek video, .ameow-peek bwp-video');
      return video && !video.seeking && Math.abs(video.currentTime - value) < .002;
    }, value);
    await page.keyboard.press(key);
  }
  await video.evaluate((video, time) => { video.currentTime = time; video.dispatchEvent(new Event("timeupdate")); }, time);
}

export async function readDraft(page) {
  return page.locator("ameow-peek-controls").evaluate(host => {
    const value = selector => {
      const handle = host.shadowRoot.querySelector(selector);
      return handle.hasAttribute("data-unset") ? null : Number(handle.getAttribute("aria-valuenow"));
    };
    return { start_ms: value(".handle.in"), end_ms: value(".handle.out") };
  });
}
