// Scelta della versione di Minecraft: si scrive o si scorre.

import { loadVersions, on, state } from '../state.js';
import { failed, fill, h, ico, segmented } from '../ui/dom.js';

const KINDS = { release: ['release'], snapshot: ['snapshot'], old: ['old_beta', 'old_alpha'] };

export function versionPicker(value, onchange) {
  let kind = 'release';
  const known = state.versions.find((v) => v.id === value);
  if (known && known.kind !== 'release') kind = known.kind === 'snapshot' ? 'snapshot' : 'old';

  const search = h('input', { type: 'text', placeholder: 'Cerca, ad esempio 1.21', 'aria-label': 'Cerca una versione', spellcheck: false });
  const list = h('div.versions', { role: 'listbox', 'aria-label': 'Versioni di Minecraft' });
  const tabs = segmented([['release', 'Stabili'], ['snapshot', 'Anteprime'], ['old', 'Storiche']], kind, (k) => {
    kind = k;
    draw();
  }, 'Tipo di versione');

  function draw() {
    const text = search.value.trim().toLowerCase();
    const found = state.versions.filter((v) => (text ? v.id.toLowerCase().includes(text) : KINDS[kind].includes(v.kind))).slice(0, 400);
    fill(list,
      found.length
        ? found.map((v) =>
            h('button', { type: 'button', role: 'option', 'aria-selected': String(v.id === value), 'data-id': v.id },
              h('b', v.id),
              h('small', new Date(v.time).toLocaleDateString('it-IT', { month: 'long', year: 'numeric' })),
              v.installed && h('span.have', ico('check'), 'scaricata')))
        : h('p.empty', state.versions.length ? 'Nessuna versione con questo nome.' : 'Elenco non disponibile: serve internet.'));
    list.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' });
  }

  list.addEventListener('click', (e) => {
    const id = e.target.closest('[data-id]')?.dataset.id;
    if (!id) return;
    value = id;
    for (const b of list.children) b.setAttribute('aria-selected', String(b.dataset.id === id));
    onchange(id);
  });
  search.addEventListener('input', draw);

  const el = h('div.picker', h('div.row', search, tabs), list);
  const off = on('versions', draw);
  draw();
  if (!state.versions.length) loadVersions(true).catch(failed('Elenco delle versioni non disponibile'));
  return { el, off };
}
