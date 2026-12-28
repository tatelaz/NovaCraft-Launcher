// Il pannello che si apre a sinistra, lasciando l'isola ben visibile a destra.

import { scene } from '../scene.js';
import { emit } from '../state.js';
import { button, fill, h } from '../ui/dom.js';

const el = () => document.getElementById('sheet');
let onClose = null;
let back = null;

export const sheetOpen = () => !el().hidden;

export function openSheet(title, { body, footer, close }, where = 'home') {
  closeSheet();
  emit('go', where);
  onClose = close;
  back = document.activeElement;
  fill(el(),
    h('header', h('h2', title), button('', { icon: 'close', title: 'Chiudi', kind: 'bare', onclick: closeSheet })),
    h('div.body', body),
    footer && h('footer', footer));
  el().hidden = false;
  document.body.classList.add('with-sheet');
  scene.setSheet(true);
}

export function closeSheet() {
  if (!sheetOpen()) return;
  el().hidden = true;
  fill(el());
  document.body.classList.remove('with-sheet');
  scene.setSheet(false);
  const run = onClose;
  onClose = null;
  run?.();
  if (back?.isConnected) back.focus({ preventScroll: true });
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !document.querySelector('dialog[open]')) closeSheet();
});

/** Un campo con etichetta e, se serve, una spiegazione. */
export function field(label, control, hint) {
  return h('div.field', h('label', { for: control.id || undefined }, label), control, hint);
}
