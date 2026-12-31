import { HOST } from './core.mjs';
export const CAT_APPEARANCES = ['classic', 'ameow_blue', 'apricot', 'milk', 'ginger', 'soot', 'huajuan', 'waipi', 'jojo', 'huoguo'];
export const QUALITY_PRESETS = ['Highest', 'Balanced', 'Saver'];
export function normalizeAppearance(value, fallback = { cat_appearance:'classic', theme:'light' }) {
  const settings = value?.appearance || value?.settings || value?.snapshot?.settings || value || {};
  const legacy = { follow_appearance:'classic', ameow_blue:'ameow_blue', apricot:'apricot' };
  const cat = CAT_APPEARANCES.includes(settings.cat_appearance) ? settings.cat_appearance : legacy[settings.tray_icon];
  return { cat_appearance:cat || fallback.cat_appearance, theme:['light','dark'].includes(settings.theme) ? settings.theme : fallback.theme };
}
export function catAssetName(appearance, icon = false) {
  const value = normalizeAppearance(appearance);
  const name = value.cat_appearance === 'classic' ? 'classic-' + value.theme : value.cat_appearance;
  return (icon && ['classic','ameow_blue','apricot'].includes(value.cat_appearance) ? 'icon-' : '') + name;
}
export class Appearance {
  constructor(api, renderIcon = null) { this.api = api; this.renderIcon = renderIcon; }
  async current() { return normalizeAppearance((await this.api.storage.local.get('appearance')).appearance); }
  async refresh(force = false) {
    if (this.pending) return this.pending;
    if (!force && Date.now() - (this.checked || 0) < 10000) return this.current();
    this.checked = Date.now();
    this.pending = this.read().finally(() => { this.pending = null; });
    return this.pending;
  }
  async read() {
    const {appearance:cached} = await this.api.storage.local.get('appearance');
    const previous = normalizeAppearance(cached);
    let timeout;
    try {
      const request_id = crypto.randomUUID();
      const reply = await Promise.race([this.api.runtime.sendNativeMessage(HOST, {version:1, request_id, operation:{operation:'appearance'}}),
        new Promise((_, reject) => { timeout = setTimeout(() => reject(Error('E_BRIDGE')), 5000); })]);
      if (reply?.version !== 1 || !reply.ok || reply.request_id && reply.request_id !== request_id || !reply.appearance && !reply.settings) return previous;
      const appearance = normalizeAppearance(reply, previous);
      if (cached?.cat_appearance !== appearance.cat_appearance || cached.theme !== appearance.theme || Object.keys(cached).length !== 2) {
        await this.api.storage.local.set({appearance});
      }
      if (this.renderIcon) await this.renderIcon(appearance);
      return appearance;
    } catch { return previous; } finally { clearTimeout(timeout); }
  }
}
