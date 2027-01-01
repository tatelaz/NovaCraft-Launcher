// I mondi dell'isola: entrarci subito e farne una copia di sicurezza.

import { image, invoke } from '../api.js';
import { enterWorld } from '../play.js';
import { thumbInto } from '../scene.js';
import { active, emit, on, state } from '../state.js';
import { ago, button, bytes, confirm, dialog, failed, fill, h, toast } from '../ui/dom.js';
import { head } from './head.js';
import { islandFromWorld } from './worldisle.js';

const MODES = ['Sopravvivenza', 'Creativa', 'Avventura', 'Spettatore'];

const WHY = { auto: 'fatta da sola', mano: 'chiesta da te', prima: 'prima di cambiare versione', zip: 'nella cartella backups' };

/** "oggi alle 18:20" */
const when = (ms) => `${ago(ms)} alle ${new Date(ms).toLocaleTimeString('it-IT', { hour: '2-digit', minute: '2-digit' })}`;

/** Le copie di un mondo: farne una adesso, o tornare a una di prima. */
function openCopies(p, world, redraw) {
  const list = h('div.copies', h('p.wait', 'Cerco le copie…'));
  const now = button('Fai una copia adesso', { icon: 'copy', kind: 'go' });
  now.addEventListener('click', async () => {
    now.disabled = true;
    try {
      await invoke('world_backup', { id: p.id, folder: world.folder, before: false });
      await draw();
    } catch (e) {
      failed('Copia non riuscita')(e);
    }
    now.disabled = false;
  });
  const back = async (copy) => {
    if (!(await confirm(`Tornare a ${when(copy.time)}?`, `${world.name} torna com’era in quel momento. Quello di adesso lo tengo da parte per 30 giorni, così puoi ripensarci.`, 'Torna indietro'))) return;
    try {
      const token = await invoke('world_restore', { id: p.id, folder: world.folder, copy: copy.id });
      close();
      redraw();
      emit('played', p.id);
      toast(`${world.name} è tornato a ${when(copy.time)}.`, { time: 15000, action: { label: 'Annulla', run: () => undo(token) } });
    } catch (e) {
      failed('Non riesco a tornare indietro')(e);
    }
  };
  const undo = async (token) => {
    try {
      // Il mondo appena ripristinato è ancora fra le copie: si può togliere e rimettere l'altro.
      await invoke('world_restore_undo', { id: p.id, folder: world.folder, token });
      redraw();
      emit('played', p.id);
      toast(`${world.name} è di nuovo com’era.`);
    } catch (e) {
      failed('Non riesco ad annullare')(e);
    }
  };
  async function draw() {
    const all = await invoke('world_copies', { id: p.id, folder: world.folder });
    fill(list, all.length ? all.map((c) => h('div.copy', h('div', h('b', when(c.time)), h('small', `${WHY[c.why] || ''}, ${bytes(c.size)}`)), button('Torna qui', { icon: 'back', kind: 'small', onclick: () => back(c) }))) : h('p.empty', 'Ancora nessuna. Ne faccio una da solo ogni volta che finisci di giocare.'));
  }
  const close = dialog(`Copie di ${world.name}`, h('div.stack', h('p', state.settings.autoCopies ? 'Dopo ogni partita ne faccio una da solo, salvando soltanto quello che è cambiato.' : 'Le copie automatiche sono spente: si riaccendono in Impostazioni.'), list), [button('Chiudi', { onclick: () => close() }), now]);
  draw().catch(failed('Copie non disponibili'));
}

export function worlds(page) {
  const top = head('Mondi', button('Apri cartella', { icon: 'folder', onclick: () => invoke('open_folder', { id: active().id, folder: 'saves' }).catch(failed('Cartella non aperta')) }));
  const body = h('div.scroll');
  page.append(h('section.view', top.el, body));
  let seq = 0;

  async function draw() {
    const mine = ++seq;
    const p = active();
    const [list, summary] = await Promise.all([
      invoke('world_list', { id: p.id }).catch((e) => (failed('Mondi non disponibili')(e), [])),
      invoke('profile_summary', { id: p.id }).catch(() => null),
    ]);
    if (mine !== seq) return;
    if (!list.length) {
      return void fill(body, h('div.blank', h('h2', 'Nessun mondo, per ora'), h('p', 'Avvia il gioco e creane uno: comparirà qui. Se ne hai scaricato uno in un file zip, trascinalo su questa finestra.')));
    }
    const direct = !!summary?.world; // questa versione sa entrare subito in un mondo
    fill(body, h('div.worlds', list.map((w) => {
      const isle = w.readable && button('Isola', { icon: 'spark', kind: 'small', title: 'Fai diventare questo mondo la tua isola' });
      if (isle) {
        isle.addEventListener('click', async () => {
          isle.disabled = true;
          try {
            await islandFromWorld(p, w);
            emit('go', 'home');
            toast('Ecco il pezzo di mondo dove hai vissuto di più. Per sceglierne un altro apri la Mappa.', { time: 12000 });
          } catch (e) {
            isle.disabled = false;
            failed('Isola non creata')(e);
          }
        });
      }
      const facts = [w.hardcore ? 'Hardcore' : MODES[w.mode] || '', w.version && `Minecraft ${w.version}`, bytes(w.size)].filter(Boolean);
      return h('article.world',
        w.icon ? h('img', { src: image('world', p.id, w.folder), alt: '' }) : thumbInto(h('img.isle-pic', { alt: '' }), p.biome, p.seed, p),
        h('div.text', h('h2', w.name), h('p', facts.join(', ')), h('small', `Giocato ${ago(w.lastPlayed)}`)),
        h('div.row', direct && button('Gioca', { icon: 'play', kind: 'go', disabled: state.game.status !== 'idle', onclick: () => enterWorld(w) }),
          w.readable && button('Mappa', { icon: 'map', kind: 'small', onclick: () => emit('go', { name: 'map', world: w }) }),
          isle,
          button('Copie', { icon: 'clock', kind: 'small', onclick: () => openCopies(p, w, draw) })));
    })));
  }

  const off = [on('active', draw), on('imported', draw), on('game', draw)];
  draw();
  return () => {
    seq++;
    top.off();
    off.forEach((f) => f());
  };
}
