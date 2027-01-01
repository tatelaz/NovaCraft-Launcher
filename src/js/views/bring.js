// Portare un mondo su un'isola: dal Minecraft ufficiale, da un'altra isola, o il contrario.

import { invoke } from '../api.js';
import { thumbInto } from '../scene.js';
import { emit, islands, profileOf } from '../state.js';
import { ago, button, dialog, failed, fill, h, ico, toast } from '../ui/dom.js';

/** "1.21.4" è più nuova di "1.20"? Nel dubbio no. */
function isNewer(a, b) {
  const numbers = (v) => (/^\d+(\.\d+)*$/.test(v || '') ? v.split('.').map(Number) : null);
  const [x, y] = [numbers(a), numbers(b)];
  if (!x || !y) return false;
  const at = [0, 1, 2].find((i) => (x[i] || 0) !== (y[i] || 0));
  return at !== undefined && (x[at] || 0) > (y[at] || 0);
}

/** I mondi che si possono copiare su quest'isola. */
export async function bringWorlds(isle) {
  const list = h('div.copies', h('p.wait', 'Cerco i tuoi mondi…'));
  const close = dialog(`Porta un mondo su ${isle.name}`, h('div.stack', h('p', 'Ne faccio una copia: quello di partenza resta dov’è.'), list), [button('Fatto', { kind: 'go', onclick: () => close() })]);
  const found = await invoke('world_offers', { id: isle.id }).catch((e) => (failed('Mondi non disponibili')(e), []));
  if (!found.length) return void fill(list, h('p.empty', 'Non ne ho trovati, né nel Minecraft ufficiale né sulle altre isole. Se ne hai uno in un file zip o in una cartella, trascinalo sulla finestra.'));
  fill(list, found.map((w) => {
    const newer = isNewer(w.version, isle.version);
    const act = button('Copia qui', { icon: 'download', kind: 'small', onclick: async () => {
      act.disabled = true;
      act.lastChild.textContent = 'Copio…';
      try {
        await invoke('world_bring', { id: isle.id, from: w.from, folder: w.folder });
        act.replaceWith(h('span.done', ico('check'), 'Copiato'));
        emit('imported');
        emit('installed');
      } catch (e) {
        act.disabled = false;
        act.lastChild.textContent = 'Copia qui';
        failed(`${w.name} non copiato`)(e);
      }
    } });
    return h('div.copy',
      h('div', h('b', w.name), h('small', [w.fromName, w.version && `Minecraft ${w.version}`, `giocato ${ago(w.lastPlayed)}`].filter(Boolean).join(', ')),
        newer && h('small.bad', `È più nuovo di quest’isola (${isle.version}): potrebbe non aprirsi.`)),
      act);
  }));
}

/** Il contrario: un mondo di quest'isola va anche su un'altra. */
export function sendWorld(isle, world) {
  const others = islands().filter((p) => p.id !== isle.id);
  if (!others.length) return void toast('Hai una sola isola: creane un’altra, poi da qui ci porti il mondo.');
  const close = dialog(`Copia ${world.name} su…`, h('div.picks', others.map((p) =>
    h('button', { type: 'button', onclick: async () => {
      close();
      const wait = toast(`Copio ${world.name} su ${p.name}…`, { time: 600000 });
      try {
        await invoke('world_bring', { id: p.id, from: isle.id, folder: world.folder });
        toast(`${world.name} adesso è anche su ${profileOf(p.id)?.name || p.name}.`);
      } catch (e) {
        failed(`${world.name} non copiato`)(e);
      }
      wait();
    } },
    thumbInto(h('img', { alt: '' }), p.biome, p.seed, p), h('b', p.name), h('small', isNewer(world.version, p.version) ? `${p.version}, più vecchia del mondo` : p.version)))),
  [button('Annulla', { onclick: () => close() })]);
}
