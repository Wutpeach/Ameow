import light from './cats/classic-light.png';
import dark from './cats/classic-dark.png';
import blue from './cats/ameow_blue.png';
import apricot from './cats/apricot.png';
import milk from './cats/milk.png';
import ginger from './cats/ginger.png';
import soot from './cats/soot.png';
import huajuan from './cats/huajuan.png';
import waipi from './cats/waipi.png';
import jojo from './cats/jojo.png';
import huoguo from './cats/huoguo.png';
import lightIcon from './cats/icon-classic-light.png';
import darkIcon from './cats/icon-classic-dark.png';
import blueIcon from './cats/icon-ameow_blue.png';
import apricotIcon from './cats/icon-apricot.png';
import { catAssetName } from './appearance.mjs';
const cats = { 'classic-light':light, 'classic-dark':dark, ameow_blue:blue, apricot, milk, ginger, soot, huajuan, waipi, jojo, huoguo,
  'icon-classic-light':lightIcon, 'icon-classic-dark':darkIcon, 'icon-ameow_blue':blueIcon, 'icon-apricot':apricotIcon };
export function catArt(appearance, icon = false) { return cats[catAssetName(appearance, icon)]; }
