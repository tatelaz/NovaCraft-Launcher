// I mondi dell'isola: entrarci subito e farne una copia di sicurezza.

import { image, invoke } from '../api.js';
import { enterWorld } from '../play.js';
import { thumbInto } from '../scene.js';
import { active, on, state } from '../state.js';
import { ago, button, bytes, failed, fill, h, stamp, toast } from '../ui/dom.js';
import { head } from './head.js';

const MODES = ['Sopravvivenza', 'Creativa', 'Avventura', 'Spettatore'];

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
      const backup = button('Copia di sicurezza', { icon: 'copy', kind: 'small' });
      backup.addEventListener('click', async () => {
        backup.disabled = true;
        backup.lastChild.textContent = 'Copio…';
        try {
          await invoke('world_backup', { id: p.id, folder: w.folder, label: stamp() });
          toast(`Copia di ${w.name} salvata.`, { action: { label: 'Mostra', run: () => invoke('open_folder', { id: p.id, folder: 'backups' }).catch(failed('Cartella non aperta')) } });
        } catch (e) {
          failed('Copia non riuscita')(e);
        }
        backup.disabled = false;
        backup.lastChild.textContent = 'Copia di sicurezza';
      });
      const facts = [w.hardcore ? 'Hardcore' : MODES[w.mode] || '', w.version && `Minecraft ${w.version}`, bytes(w.size)].filter(Boolean);
      return h('article.world',
        w.icon ? h('img', { src: image('world', p.id, w.folder), alt: '' }) : thumbInto(h('img.isle-pic', { alt: '' }), p.biome, p.seed),
        h('div.text', h('h2', w.name), h('p', facts.join(', ')), h('small', `Giocato ${ago(w.lastPlayed)}`)),
        h('div.row', direct && button('Gioca', { icon: 'play', kind: 'go', disabled: state.game.status !== 'idle', onclick: () => enterWorld(w) }), backup));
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
