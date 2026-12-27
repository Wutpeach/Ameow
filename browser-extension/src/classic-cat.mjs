import light from '../../assets/mascot/light-02-corner.svg';
import night from '../../assets/mascot/night-02-corner.svg';
import blue from '../../assets/mascot/blue-02-corner.svg';
import apricot from '../../assets/mascot/apricot-02-corner.svg';

const sources = { light, night, blue, apricot };
const templates = new Map();
let nextInstance = 0;
const namespace = 'http://www.w3.org/2000/svg';
const ease = 'cubic-bezier(.22,.8,.3,1)';

export const CLASSIC_DURATION = 1500;
export const CLASSIC_TRACKS = [
  { part:'head', property:'translate', neutral:'0px 0px', frames:[
    { translate:'0px 0px', offset:0, easing:ease },
    { translate:'0px -7px', offset:.2 },
    { translate:'0px -7px', offset:.7, easing:ease },
    { translate:'0px 0px', offset:1 },
  ] },
  ...['eye-left','eye-right'].map(part => ({ part, property:'scale', neutral:'1 1', frames:[
    { scale:'1 1', offset:0 },
    { scale:'1 1', offset:.17, easing:'ease-out' },
    { scale:'1 .12', offset:.21 },
    { scale:'1 .12', offset:.24, easing:'ease-out' },
    { scale:'1 1', offset:.29 },
    { scale:'1 1', offset:1 },
  ] })),
  { part:'paw0', property:'translate', neutral:'0px 0px', frames:[
    { translate:'0px 0px', offset:0 },
    { translate:'0px 0px', offset:.32, easing:ease },
    { translate:'0px -4px', offset:.4, easing:ease },
    { translate:'0px 0px', offset:.51 },
    { translate:'0px 0px', offset:1 },
  ] },
  { part:'paw1', property:'translate', neutral:'0px 0px', frames:[
    { translate:'0px 0px', offset:0 },
    { translate:'0px 0px', offset:.52, easing:ease },
    { translate:'0px -4px', offset:.6, easing:ease },
    { translate:'0px 0px', offset:.71 },
    { translate:'0px 0px', offset:1 },
  ] },
];

function templateFor(key) {
  if (!templates.has(key)) {
    const svg = new DOMParser().parseFromString(sources[key], 'image/svg+xml').documentElement;
    for (const { part, property, neutral } of CLASSIC_TRACKS) {
      const node = svg.querySelector('#' + part);
      const wrapper = svg.ownerDocument.createElementNS(namespace, 'g');
      wrapper.setAttribute('data-cat-part', part);
      wrapper.style[property] = neutral;
      if (property === 'scale') {
        wrapper.style.transformBox = 'fill-box';
        wrapper.style.transformOrigin = 'center';
      }
      node.replaceWith(wrapper);
      wrapper.append(node);
    }
    templates.set(key, svg);
  }
  return templates.get(key);
}

export function createClassicCat(appearance) {
  const cat = appearance.cat_appearance;
  const key = cat === 'ameow_blue' ? 'blue' : cat === 'apricot' ? 'apricot' : appearance.theme === 'dark' ? 'night' : 'light';
  const svg = document.importNode(templateFor(key), true);
  const prefix = 'classic-cat-' + ++nextInstance + '-';
  const ids = new Map([...svg.querySelectorAll('[id]')].map(node => [node.id, prefix + node.id]));
  for (const node of svg.querySelectorAll('*')) {
    for (const attribute of [...node.attributes]) {
      let value = attribute.value.replace(/url\(#([^)]*)\)/g, (match, id) => ids.has(id) ? 'url(#' + ids.get(id) + ')' : match);
      if ((attribute.localName === 'href') && value.startsWith('#') && ids.has(value.slice(1))) value = '#' + ids.get(value.slice(1));
      if (attribute.name === 'id') value = ids.get(value);
      if (value !== attribute.value) node.setAttribute(attribute.name, value);
    }
  }
  svg.setAttribute('viewBox', '4 2.5 52 52');
  svg.setAttribute('width', '28');
  svg.setAttribute('height', '28');
  svg.setAttribute('class', 'classic-cat');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  svg.style.cssText = 'width:28px;height:28px;display:block;fill:none;stroke:none;';
  return svg;
}
