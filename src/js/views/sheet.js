// Il pannello che si apre a sinistra, lasciando l'isola ben visibile a destra.

import { scene } from '../scene.js';
import { emit } from '../state.js';
import { button, fill, h } from '../ui/dom.js';

const el = () => document.getElementById('sheet');
let now = null; // il pannello aperto: { close, back }
const under = []; // quelli messi da parte mentre si guarda il personaggio

export const sheetOpen = () => !el().hidden;

/** Apre un pannello nella sua pagina. Restituisce la funzione che chiude proprio lui. */
export function openSheet(title, parts, where = 'home') {
  closeAllSheets();
  emit('go', where);
  return put(title, parts);
}

/**
 * Apre un pannello sopra a quello che c'è, senza cambiare pagina: chiudendolo si
 * ritrova tutto com'era, comprese le scelte non ancora salvate.
 */
export function openOver(title, parts) {
  if (sheetOpen()) {
    now.scroll = el().querySelector('.body')?.scrollTop || 0;
    now.content = document.createDocumentFragment();
    now.content.append(...el().childNodes);
    under.push(now);
  }
  return put(title, parts);
}

function put(title, { body, footer, close }) {
  const mine = { close, back: document.activeElement };
  now = mine;
  fill(el(),
    h('header', h('h2', title), button('', { icon: 'close', title: 'Chiudi', kind: 'bare', onclick: closeSheet })),
    h('div.body', body),
    footer && h('footer', footer));
  el().hidden = false;
  document.body.classList.add('with-sheet');
  scene.setSheet(true);
  return () => {
    if (now === mine) return closeSheet();
    const at = under.indexOf(mine);
    if (at >= 0) under.splice(at, 1)[0].close?.();
  };
}

export function closeSheet() {
  if (!sheetOpen()) return;
  const { close, back } = now;
  now = under.pop() || null;
  fill(el(), now?.content);
  if (now) {
    const body = el().querySelector('.body');
    if (body) body.scrollTop = now.scroll;
  } else {
    el().hidden = true;
    document.body.classList.remove('with-sheet');
    scene.setSheet(false);
  }
  close?.();
  if (back?.isConnected) back.focus({ preventScroll: true });
  if (!now) emit('sheet'); // la pagina sotto rimette la sua isola
}

/** Si cambia pagina: via tutti. */
export function closeAllSheets() {
  while (sheetOpen()) closeSheet();
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !document.querySelector('dialog[open]')) closeSheet();
});

/** Un campo con etichetta e, se serve, una spiegazione. */
export function field(label, control, hint) {
  return h('div.field', h('label', { for: control.id || undefined }, label), control, hint);
}
