// Creare un server rispondendo a poche domande, o modificarne uno.

import { invoke } from '../api.js';
import { progressText } from '../play.js';
import { scene, thumbInto } from '../scene.js';
import { isLive, reloadServers, servers, SOFTWARE, updateServer } from '../server.js';
import { emit, latestRelease, on, reloadStore, state } from '../state.js';
import { button, confirm, failed, fill, h, segmented, toast } from '../ui/dom.js';
import { BIOME_IDS } from '../world/islands.js';
import { lookPicker, ramField } from './island.js';
import { closeSheet, field, openSheet } from './sheet.js';
import { versionPicker } from './versions.js';
import { isModded, loaderName } from '../loaders.js';

/** Le domande in parole semplici; ognuna corrisponde a un programma e a dei preset. */
const KINDS = {
  plain: { name: 'Normale', text: 'Minecraft, ma più fluido' },
  plugins: { name: 'Con i plugin', text: 'Case, comandi, negozi' },
  island: { name: 'Come una mia isola', text: 'Stessa versione e mod' },
  modpack: { name: 'Da un modpack', text: 'Lo scegli e fa tutto lui' },
};

const choices = (options, value, pick, label) => {
  const el = h('div.loaders.even', { role: 'radiogroup', 'aria-label': label });
  const draw = (list = options) => {
    options = list;
    el.replaceChildren(...Object.entries(options).map(([id, o]) =>
      h('button', { type: 'button', role: 'radio', 'aria-checked': String(id === value), disabled: o.off && id !== value, onclick: () => { value = id; draw(); pick(id); } }, h('b', o.name), h('small', o.off || o.text))));
  };
  draw();
  el.draw = draw;
  return el;
};

/** La scelta del programma, con quelli che esistono per quella versione. */
function softwarePicker(draft) {
  const hint = h('p.hint');
  const el = choices(SOFTWARE, draft.software, (id) => { draft.software = id; }, 'Programma del server');
  let seq = 0;
  const check = async () => {
    const mine = ++seq;
    const found = await invoke('softwares_available', { version: draft.version }).catch(() => ({}));
    if (mine !== seq) return;
    el.draw(Object.fromEntries(Object.entries(SOFTWARE).map(([id, s]) => [id, found[id] === false ? { ...s, off: `Non c’è per la ${draft.version}` } : s])));
    const bad = found[draft.software] === false;
    hint.classList.toggle('bad', bad);
    hint.textContent = bad ? `${SOFTWARE[draft.software].name} non esiste per la ${draft.version}: scegli un’altra versione o un altro programma.` : '';
  };
  check();
  return { el, hint, check };
}

export function newServer() {
  const used = servers.list.map((s) => s.biome);
  const draft = {
    name: '',
    biome: BIOME_IDS.find((b) => !used.includes(b)) || BIOME_IDS[0],
    seed: 1 + Math.floor(Math.random() * 9999),
    software: 'paper',
    version: latestRelease(),
    ramMb: 0,
  };
  let kind = 'plain';
  let island = state.profiles.find((p) => p.id === state.active && !p.hidden) || state.profiles[0];
  let world = null;
  let saved = false;
  let offered = [];
  const preview = () => scene.show({ biome: draft.biome, seed: draft.seed });

  const name = h('input', { type: 'text', maxLength: 32, placeholder: 'Gli Esploratori', spellcheck: false, autocomplete: 'off' });
  const extra = h('div.stack');
  const advanced = h('button.link', { type: 'button', onclick: () => { advancedOn = !advancedOn; drawKind(); } });
  let advancedOn = false;
  let software = null;
  const picker = versionPicker(draft.version, (id) => { draft.version = id; software?.check(); drawWorld(); });

  function drawKind() {
    advanced.hidden = !['plain', 'plugins'].includes(kind);
    advanced.textContent = advancedOn ? 'Fai scegliere a NovaCraft' : 'Scelgo io il programma: Vanilla, Paper, Purpur, Fabric, Forge…';
    software = null;
    if (kind === 'island') {
      const list = h('div.picks', state.profiles.filter((p) => !p.hidden && !p.invite).map((p) =>
        h('button', { type: 'button', role: 'radio', 'aria-checked': String(p.id === island?.id), onclick: () => { island = p; drawKind(); drawWorld(); } },
          thumbInto(h('img', { alt: '' }), p.biome, p.seed), h('b', p.name), h('small', `${p.version}${isModded(p) ? `, ${loaderName(p.loader)}` : ''}`))));
      return void fill(extra, field('Quale isola?', list, h('p.hint', island && isModded(island) ? 'Copio le mod sul server e lascio fuori quelle che servono solo a chi gioca, come gli shader. La tua isola resta com’è.' : 'Uso la stessa versione di Minecraft.')));
    }
    if (kind === 'modpack') return void fill(extra, h('p.hint', 'Adesso scegli il nome; poi ti faccio vedere i modpack e ne scegli uno.'));
    if (advancedOn) software = softwarePicker(draft);
    else draft.software = 'paper';
    fill(extra, software && field('Programma', software.el, software.hint), field('Versione di Minecraft', picker.el));
  }

  const worldBox = h('div.stack');
  const worldMode = segmented([['new', 'Nuovo'], ['copy', 'Copia di uno mio']], 'new', (v) => { world = v === 'copy' ? offered[0] || null : null; drawWorld(v); }, 'Mondo');
  let worldChoice = 'new';
  function drawWorld(mode = worldChoice) {
    worldChoice = mode;
    if (mode === 'new') return void fill(worldBox);
    const version = kind === 'island' ? island?.version : draft.version;
    if (!offered.length) return void fill(worldBox, h('p.hint', 'Non ho trovato mondi nelle tue isole.'));
    const select = h('select', { 'aria-label': 'Mondo da copiare', onchange: (e) => { world = offered[+e.target.value]; drawWorld(); } },
      offered.map((w, i) => h('option', { value: String(i), selected: w === world }, `${w.name} (${w.islandName}${w.version ? `, ${w.version}` : ''})`)));
    const other = world?.version && world.version !== version;
    fill(worldBox, select, h('p.hint', other ? `È della ${world.version}: sul server verrà convertito alla ${version}. L’originale non si tocca.` : 'L’originale resta nella tua isola, non si tocca.'));
  }
  invoke('server_worlds').then((list) => { offered = list; if (worldChoice === 'copy') { world = list[0] || null; drawWorld(); } }, console.error);

  const footer = h('div.row');
  const busy = h('p.hint');
  const make = button('Crea server', { kind: 'go', onclick: create });
  fill(footer, button('Annulla', { onclick: closeSheet }), make);
  const kinds = choices(KINDS, kind, (k) => { kind = k; make.lastChild.textContent = k === 'modpack' ? 'Scegli il modpack' : 'Crea server'; drawKind(); drawWorld(); }, 'Che server vuoi?');

  async function create() {
    const full = { ...draft, name: name.value.trim() || 'Il mio server' };
    // "Normale" resta il gioco di sempre: niente comandi in più.
    full.options = kind === 'plain' ? { homes: false } : {};
    if (kind === 'modpack') {
      saved = true;
      closeSheet();
      emit('go', { name: 'server-modpacks', draft: full });
      return;
    }
    make.disabled = true;
    make.lastChild.textContent = 'Un attimo…';
    try {
      const origin = kind === 'island' ? { kind: 'island', island: island.id } : { kind: 'new' };
      const made = await invoke('server_create', { draft: full, origin, world: worldChoice === 'copy' && world ? { island: world.island, folder: world.folder } : null });
      saved = true;
      await reloadServers();
      closeSheet();
      toast(`${made.name} è pronto: premi Accendi.`);
    } catch (e) {
      make.disabled = false;
      make.lastChild.textContent = 'Crea server';
      failed('Server non creato')(e);
    }
  }

  openSheet('Nuovo server', {
    body: [field('Nome', name), h('div.field', h('span.label', 'Che server vuoi?'), kinds, advanced), extra, h('div.field', h('span.label', 'Mondo'), worldMode, worldBox), lookPicker(draft, preview), busy],
    footer: [footer],
    close: () => {
      picker.off();
      if (!saved) emit('servers');
    },
  }, 'server');
  drawKind();
  preview();
  name.focus();
}

/** Un modpack scelto dalla ricerca diventa un server (e l'isola per entrarci). */
export async function serverFromModpack(draft, hit) {
  emit('go', 'server');
  const text = h('p.hint', 'Un attimo…');
  const bar = h('i');
  openSheet(draft.name, {
    body: [h('p', `Preparo ${hit.title}: scarico le mod e separo quelle del server da quelle di chi gioca.`), h('div.thin', bar), text],
    footer: [button('Annulla', { onclick: () => invoke('cancel') })],
    close: () => off(),
  }, 'server');
  const off = on('progress', () => {
    const { done, total } = state.progress;
    bar.style.transform = `scaleX(${total ? done / total : 0})`;
    text.textContent = progressText();
  });
  try {
    const made = await invoke('server_create', { draft, origin: { kind: 'modpack', project: hit.project_id, path: null }, world: null });
    await Promise.all([reloadServers(), reloadStore()]);
    toast(`${made.name} è pronto: premi Accendi.`);
  } catch (e) {
    if (e !== 'annullato') failed('Server non creato')(e);
  }
  closeSheet();
}

export function editServer(server) {
  const draft = { ...server };
  const live = isLive(server);
  let saved = false;
  const preview = () => scene.show({ biome: draft.biome, seed: draft.seed });
  const name = h('input', { type: 'text', maxLength: 32, value: draft.name, spellcheck: false, autocomplete: 'off' });
  const software = softwarePicker(draft);
  const picker = versionPicker(draft.version, (id) => { draft.version = id; software.check(); });

  async function save() {
    try {
      const { biome, seed, ramMb } = draft;
      const patch = { name: name.value.trim() || server.name, biome, seed, ramMb };
      if (!live) Object.assign(patch, { software: draft.software, version: draft.version });
      const changed = !live && (draft.version !== server.version || draft.software !== server.software);
      if (changed && server.lastOn) {
        const ok = await confirm('Cambiare versione o programma?', 'Prima faccio una copia del mondo. Un mondo aperto con una versione più nuova non può tornare indietro, e mod o plugin potrebbero mancare.', 'Copia e cambia');
        if (!ok) return;
        await invoke('server_backup', { id: server.id });
      }
      await updateServer(server.id, patch);
      saved = true;
      closeSheet();
      if (live) toast('Fatto. La memoria cambia alla prossima accensione.');
    } catch (e) {
      failed('Server non salvato')(e);
    }
  }

  async function remove() {
    if (!(await confirm(`Eliminare ${server.name}?`, 'Il server va nel cestino di NovaCraft col suo mondo: hai 30 giorni per ripensarci.', 'Elimina server', { danger: true }))) return;
    try {
      const removed = await invoke('server_remove', { id: server.id });
      saved = true;
      closeSheet();
      await reloadServers();
      toast(`${server.name} non c’è più.`, { action: { label: 'Annulla', run: () => invoke('server_restore', { removed }).then(reloadServers).catch(failed('Server non ripristinato')) } });
    } catch (e) {
      failed('Server non eliminato')(e);
    }
  }

  openSheet('Modifica server', {
    body: [
      field('Nome', name),
      lookPicker(draft, preview),
      live ? h('p.hint', 'Versione e programma si cambiano a server spento.') : [field('Versione di Minecraft', picker.el), field('Programma', software.el, software.hint)],
      ramField(draft, 'In automatico ne lascio abbastanza anche al gioco.'),
      h('div.row.wrap',
        button('Apri cartella', { icon: 'folder', kind: 'small', onclick: () => invoke('open_folder', { id: server.id, folder: '' }).catch(failed('Cartella non aperta')) }),
        !live && button('Elimina server', { icon: 'trash', kind: 'small', onclick: remove })),
    ],
    footer: [button('Annulla', { onclick: closeSheet }), button('Salva', { kind: 'go', onclick: save })],
    close: () => {
      picker.off();
      if (!saved) emit('servers');
    },
  }, 'server');
  preview();
}

