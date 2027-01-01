// Creare o modificare un'isola, vedendola cambiare dal vivo.

import { invoke } from '../api.js';
import { isModded, LOADERS, loaderName, works } from '../loaders.js';
import { scene, thumbInto } from '../scene.js';
import { emit, islands, latestRelease, profileOf, reloadStore, state, updateProfile } from '../state.js';
import { button, confirm, failed, h, ico, onEnter, plural, segmented, toast } from '../ui/dom.js';
import { BIOME_IDS, BIOMES } from '../world/islands.js';
import { landOf } from '../world/lands.js';
import { closeSheet, field, openSheet } from './sheet.js';
import { versionPicker } from './versions.js';

const gb = (mb) => `${(mb / 1024).toLocaleString('it-IT', { maximumFractionDigits: 1 })} GB`;

/**
 * L'aspetto di un'isola (o di un server): ambiente e forma. `own` = il terreno viene da un
 * mondo vero: la forma non si può cambiare, l'ambiente decide solo cielo e colori.
 */
export function lookPicker(draft, preview, own = false) {
  const biomes = h('div.biomes', { role: 'radiogroup', 'aria-label': 'Aspetto dell’isola' });
  const draw = () =>
    biomes.replaceChildren(
      ...BIOME_IDS.map((id) =>
        h('button', { type: 'button', role: 'radio', 'aria-checked': String(id === draft.biome), onclick: () => { draft.biome = id; draw(); preview(); } },
          thumbInto(h('img', { alt: '' }), id, id === draft.biome ? draft.seed : 7),
          h('span', BIOMES[id].name)))
    );
  draw();
  const shuffle = button('Cambia forma', { icon: 'refresh', kind: 'small', onclick: () => { draft.seed = 1 + Math.floor(Math.random() * 99999); draw(); preview(); } });
  return h('div.field', h('div.row.between', h('span.label', own ? 'Cielo e colori' : 'Aspetto'), !own && shuffle), biomes, own && h('p.hint', 'La forma è quella del tuo mondo: la cambi con Costruisci, o dalla Mappa.'));
}

/** Quanta memoria usare: automatica o scelta a mano. */
export function ramField(draft, note) {
  const max = Math.max(4096, Math.floor(((state.systemRamMb || 16384) * 0.75) / 512) * 512);
  const ramText = h('output');
  const ram = h('input', { type: 'range', min: 1024, max, step: 512, 'aria-label': 'Memoria' });
  const ramBox = h('div.ram', ram, ramText);
  const draw = () => {
    ramBox.hidden = !draft.ramMb;
    if (draft.ramMb) {
      ram.value = draft.ramMb;
      ramText.textContent = gb(draft.ramMb);
      ram.style.setProperty('--at', `${((draft.ramMb - 1024) / (max - 1024)) * 100}%`);
    }
  };
  ram.addEventListener('input', () => { draft.ramMb = +ram.value; draw(); });
  const mode = segmented([['auto', 'Automatica'], ['manual', 'La scelgo io']], draft.ramMb ? 'manual' : 'auto', (v) => { draft.ramMb = v === 'auto' ? 0 : 4096; draw(); }, 'Memoria');
  draw();
  return field('Memoria', mode, [ramBox, h('p.hint', `Questo computer ha ${gb(state.systemRamMb || 16384)}. ${note}`)]);
}

export function openIsland(profile) {
  const isNew = !profile;
  const unused = BIOME_IDS.find((b) => !islands().some((p) => p.biome === b));
  const draft = profile
    ? { ...profile }
    : { name: '', biome: unused || BIOME_IDS[Math.floor(Math.random() * BIOME_IDS.length)], seed: 1 + Math.floor(Math.random() * 9999), version: latestRelease(), loader: 'vanilla', ramMb: 0 };
  const preview = () => scene.show({ ...draft });

  const look = lookPicker(draft, preview, !isNew && !!landOf(profile)?.world);

  // Nome
  const name = onEnter(h('input', { id: 'isle-name', type: 'text', maxLength: 32, value: draft.name, placeholder: 'Survival, PvP, Costruzioni…', spellcheck: false, autocomplete: 'off' }), () => save());
  name.addEventListener('input', () => (draft.name = name.value));

  // Mod
  const loaderHint = h('p.hint');
  const loaders = h('div.loaders', { role: 'radiogroup', 'aria-label': 'Tipo di mod' });
  let exists = {}; // quali tipi di mod ci sono per la versione scelta
  let owned = []; // le mod già su quest'isola
  let check = 0;

  function drawLoaders() {
    loaders.replaceChildren(...Object.entries(LOADERS).map(([id, l]) => {
      const missing = exists[id] === false;
      return h('button', { type: 'button', role: 'radio', 'aria-checked': String(id === draft.loader), disabled: missing && id !== draft.loader, onclick: () => { draft.loader = id; drawLoaders(); } },
        h('b', l.name), h('small', missing ? `Non c’è per la ${draft.version}` : l.text));
    }));
    const name = loaderName(draft.loader);
    const wrong = isModded(draft) ? owned.filter((m) => m.enabled && !works(m, draft.loader, draft.version)) : [];
    const moving = movingMods();
    const pinned = !isNew && draft.loaderVersion && draft.loader === profile.loader && draft.version === profile.version;
    loaderHint.classList.toggle('bad', !!(exists[draft.loader] === false || (wrong.length && !moving)));
    if (exists[draft.loader] === false) loaderHint.textContent = `${name} non esiste per la ${draft.version}: scegli un’altra versione o un altro tipo di mod.`;
    else if (moving) loaderHint.textContent = `${moving === 1 ? 'La tua mod la porto io' : `Le tue ${moving} mod le porto io`} alla ${draft.version}, per ${name}. Quelle che lì non esistono le spengo: non si perdono.`;
    else if (wrong.length) loaderHint.textContent = `Su quest’isola ${wrong.length === 1 ? 'c’è una mod che con' : `ci sono ${wrong.length} mod che con`} ${name} non ${wrong.length === 1 ? 'funziona' : 'funzionano'}: ${wrong.slice(0, 3).map((m) => m.name).join(', ')}${wrong.length > 3 ? '…' : ''}`;
    else if (pinned) loaderHint.replaceChildren(`Uso ${name} ${draft.loaderVersion}, quella scelta dal modpack. `, h('button.link', { type: 'button', onclick: () => { draft.loaderVersion = ''; drawLoaders(); } }, 'Passa all’ultima'));
    else loaderHint.textContent = isModded(draft) ? 'Si installa da solo, e le mod te le mostro già adatte.' : 'Puoi cambiare idea quando vuoi.';
  }
  /** Quante mod accese devono seguire l'isola, se si salva adesso. */
  function movingMods() {
    if (isNew || !isModded(draft) || (draft.version === profile.version && draft.loader === profile.loader)) return 0;
    return owned.filter((m) => m.enabled).length;
  }
  async function checkLoaders() {
    const seq = ++check;
    exists = {};
    drawLoaders();
    const found = await invoke('loaders_available', { version: draft.version }).catch(() => ({}));
    if (seq !== check) return;
    exists = found;
    drawLoaders();
  }
  checkLoaders();
  if (!isNew) invoke('content_list', { id: profile.id, kind: 'mod' }).then((list) => { owned = list; drawLoaders(); }, console.error);

  // Versione
  const picker = versionPicker(draft.version, (id) => { draft.version = id; checkLoaders(); });

  const patch = () => ({ name: draft.name.trim() || BIOMES[draft.biome].name, biome: draft.biome, seed: draft.seed, version: draft.version, loader: draft.loader, loaderVersion: draft.loaderVersion || '', ramMb: draft.ramMb });

  let done = false;
  let saving = false;
  async function save() {
    if (saving) return;
    saving = true;
    try {
      if (isNew) {
        const made = await invoke('create_profile', { draft: patch() });
        state.profiles.push(made);
        state.active = made.id;
        emit('profiles');
        emit('active');
        toast(`${made.name} è pronta: premi il pulsante per installarla.`);
      } else {
        const moving = movingMods();
        await updateProfile(profile.id, patch());
        if (moving) moveMods(profile.id);
      }
      done = true;
      shut();
    } catch (e) {
      failed('Isola non salvata')(e);
    }
    saving = false;
  }
  /** Si è cambiato qualcosa che chiudendo andrebbe perso? */
  const touched = () => !isNew && Object.entries(patch()).some(([k, v]) => v !== (k === 'loaderVersion' ? profile[k] || '' : profile[k]));

  async function remove() {
    done = true; // qualunque cosa si decida, non è una modifica da salvare
    const ok = await confirm(`Togliere ${profile.name}?`, 'Sparisce dall’elenco, ma i suoi mondi e le sue mod restano sul computer: la ritrovi in Impostazioni, fra le isole tolte.', 'Togli isola', { danger: true });
    if (!ok) return;
    try {
      const gone = await invoke('remove_profile', { id: profile.id });
      shut();
      await reloadStore();
      toast(`${gone.name} non c’è più.`, { action: { label: 'Annulla', run: () => invoke('restore_profile', { id: gone.id }).then(reloadStore).catch(failed('Isola non ripristinata')) } });
    } catch (e) {
      failed('Isola non eliminata')(e);
    }
  }

  const busy = state.game.status !== 'idle';
  const extra = !isNew && h('div.row.wrap',
    button('Apri cartella', { icon: 'folder', kind: 'small', onclick: () => invoke('open_folder', { id: profile.id, folder: '' }).catch(failed('Cartella non aperta')) }),
    button('Ripara', { icon: 'refresh', kind: 'small', disabled: busy, title: 'Ricontrolla tutti i file di Minecraft e riscarica quelli rovinati', onclick: async () => {
      closeSheet();
      try {
        await invoke('repair', { id: profile.id });
        toast('Tutto a posto: ogni file è stato controllato.');
      } catch (e) {
        if (e !== 'annullato') failed('Riparazione non riuscita')(e);
      }
    } }),
    profile.id !== 'default' && button('Togli isola', { icon: 'trash', kind: 'small', onclick: remove }));

  const shut = openSheet(isNew ? 'Nuova isola' : 'Modifica isola', {
    body: [
      isNew && h('button.tip', { type: 'button', onclick: () => { closeSheet(); emit('go', 'modpacks'); } }, h('span', h('b', 'Vuoi un modpack?'), ' Scegline uno e ti preparo l’isola con tutto dentro.'), ico('right')),
      field('Nome', name),
      look,
      field('Versione di Minecraft', picker.el),
      field('Mod', loaders, loaderHint),
      ramField(draft, 'In automatico scelgo io in base alle mod.'),
      extra,
    ],
    footer: [button('Annulla', { onclick: closeSheet }), button(isNew ? 'Crea isola' : 'Salva', { kind: 'go', onclick: save })],
    close: () => {
      picker.off();
      // Uscire per sbaglio non deve buttare via le scelte fatte.
      if (!done && touched()) toast(`Le modifiche a ${profile.name} non sono salvate.`, { time: 12000, action: { label: 'Salvale', run: save } });
    },
  });
  preview();
  if (isNew) name.focus();
}

/** L'isola ha cambiato Minecraft o tipo di mod: le mod la seguono, e si racconta com'è andata. */
async function moveMods(id) {
  try {
    const { changed, off } = await invoke('content_follow', { id });
    const p = profileOf(id);
    const bits = [changed > 0 && `${plural(changed, 'mod portata', 'mod portate')} alla ${p.version}.`, off.length > 0 && `${off.length === 1 ? 'Una lì non esiste ancora, e l’ho spenta' : `${off.length} lì non esistono ancora, e le ho spente`}: ${off.slice(0, 5).join(', ')}${off.length > 5 ? '…' : ''}.`];
    if (bits.some(Boolean)) toast(`${p.name}: ${bits.filter(Boolean).join(' ')}`, { time: 15000, action: off.length ? { label: 'Guarda', run: () => emit('go', 'mods-installed') } : undefined });
  } catch (e) {
    if (e === 'annullato') toast('Le mod sono rimaste com’erano: aggiornale da Mod, prima di giocare.');
    else failed('Non riesco a portare le mod sulla versione nuova')(e);
  }
  emit('installed');
}
