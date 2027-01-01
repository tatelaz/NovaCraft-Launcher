// Intestazione delle schermate, con la scelta dell'isola a cui si riferiscono.

import { thumbInto } from '../scene.js';
import { active, islands, on, select, state } from '../state.js';
import { failed, fill, h, ico } from '../ui/dom.js';

export function head(title, ...tools) {
  const chip = h('button.chip', { type: 'button', 'aria-haspopup': 'listbox' });
  const menu = h('div.menu', { hidden: true, role: 'listbox', 'aria-label': 'Scegli un’isola' });
  const draw = () => {
    const p = active();
    fill(chip, thumbInto(h('img', { alt: '' }), p.biome, p.seed, p), h('b', p.name), ico('down'));
  };
  const close = () => (menu.hidden = true);
  chip.addEventListener('click', (e) => {
    e.stopPropagation();
    menu.hidden = !menu.hidden;
    if (menu.hidden) return;
    fill(menu, islands().map((p) =>
      h('button', { type: 'button', role: 'option', 'aria-selected': String(p.id === state.active), onclick: () => { close(); select(p.id).catch(failed('Isola non selezionata')); } },
        thumbInto(h('img', { alt: '' }), p.biome, p.seed, p), h('b', p.name), h('small', p.version))));
    document.addEventListener('click', close, { once: true });
  });
  draw();
  const off = on('active', draw);
  const name = h('h1', title);
  const pick = h('div.pick', chip, menu);
  return { el: h('header.head', name, pick, h('div.tools', tools)), name, pick, off };
}
