// Il guardaroba: nome e skin del giocatore, col personaggio da vicino.

import { invoke } from '../api.js';
import { scene } from '../scene.js';
import { emit, on, saveSettings, state } from '../state.js';
import { button, failed, h, toast } from '../ui/dom.js';
import { defaultSkin, face, isSlim, loadImage, restoreHoles, toCanvas } from '../world/skin.js';
import { field, openOver } from './sheet.js';

/** Minecraft accetta solo lettere, numeri e trattino basso. */
export const cleanName = (text) => text.replace(/[^A-Za-z0-9_]/g, '').slice(0, 16);

const faces = new Map();
let current = { custom: false };

async function fetchSkin(name) {
  const { url, custom } = await invoke('skin_get', { name });
  return { canvas: url ? toCanvas(await loadImage(url)) : defaultSkin(), custom };
}

const skins = new Map();
/** La skin di un giocatore qualsiasi, pronta per il motore 3D, col suo volto. */
export async function skinOf(name) {
  if (!skins.has(name)) {
    skins.set(name, fetchSkin(name).catch(() => ({ canvas: defaultSkin() })).then(({ canvas }) => ({ skin: canvas, slim: isSlim(canvas), face: face(canvas) })));
  }
  return skins.get(name);
}

/** Volto di un giocatore, per i pulsanti. */
export async function faceOf(name) {
  if (!faces.has(name)) faces.set(name, fetchSkin(name).then((s) => face(s.canvas)).catch(() => face(defaultSkin())));
  return faces.get(name);
}

let seq = 0;
/** Carica la skin del giocatore attuale e la mette addosso al personaggio. */
export async function loadSkin() {
  const mine = ++seq;
  const name = state.settings.username;
  let skin;
  try {
    skin = await fetchSkin(name);
  } catch (e) {
    console.error(e);
    skin = { canvas: defaultSkin(), custom: false };
  }
  if (mine !== seq) return;
  current = skin;
  faces.set(name, Promise.resolve(face(skin.canvas)));
  scene.setSkin(skin.canvas);
  emit('skin');
}

/** Usa un'immagine come skin (da file o trascinata) e torna la frase da dire. */
export async function useSkin(url) {
  const canvas = toCanvas(await loadImage(url));
  const repaired = restoreHoles(canvas);
  await invoke('skin_set', { name: state.settings.username, data: canvas.toDataURL('image/png') });
  faces.delete(state.settings.username);
  await loadSkin();
  scene.greet();
  return repaired
    ? 'Skin indossata! Il file non aveva le parti trasparenti: le ho ricostruite. Col PNG originale verrebbe più nitida.'
    : 'Ti sta benissimo! La vedrai anche in gioco dal prossimo avvio.';
}

export function openPlayer() {
  const input = h('input', { id: 'player-name', type: 'text', maxLength: 16, value: state.settings.username, spellcheck: false, autocomplete: 'off' });
  const recent = h('div.names');
  const file = h('input', { type: 'file', accept: 'image/png,image/jpeg,image/webp', hidden: true });
  const remove = button('Togli', { icon: 'trash', onclick: async () => {
    try {
      await invoke('skin_remove', { name: state.settings.username });
      faces.delete(state.settings.username);
      await loadSkin();
      sync();
    } catch (e) {
      failed('Skin non rimossa')(e);
    }
  } });
  const status = h('p.hint');

  function sync() {
    remove.hidden = !current.custom;
    status.textContent = current.custom
      ? 'Stai usando una skin caricata da te. La vedi anche in gioco quando giochi da solo.'
      : 'Questa è la skin dell’account con questo nome, e la vedi anche in gioco. Puoi caricarne una tua: basta un’immagine 64×64, meglio se PNG, anche trascinandola qui.';
    const others = state.settings.recentNames.filter((n) => n !== state.settings.username);
    recent.replaceChildren(...others.map((n) => {
      const img = h('img', { alt: '' });
      faceOf(n).then((u) => (img.src = u));
      return h('button', { type: 'button', onclick: () => rename(n) }, img, n);
    }));
    recent.parentElement && (recent.parentElement.hidden = !others.length);
  }

  let timer;
  async function rename(name) {
    input.value = name;
    if (!name || name === state.settings.username) return;
    await saveSettings({ username: name });
    await loadSkin();
    sync();
    scene.greet();
  }
  input.addEventListener('input', () => {
    const clean = cleanName(input.value);
    if (clean !== input.value) input.value = clean;
    clearTimeout(timer);
    timer = setTimeout(() => rename(clean).catch(failed('Nome non salvato')), 700);
  });
  file.addEventListener('change', async () => {
    const [f] = file.files;
    file.value = '';
    if (!f) return;
    const url = URL.createObjectURL(f);
    try {
      const said = await useSkin(url);
      sync();
      toast(said);
    } catch (e) {
      failed('Non posso usare questa skin')(e);
    } finally {
      URL.revokeObjectURL(url);
    }
  });

  const recentField = h('div.field', h('span.label', 'Usati di recente'), recent);
  // Si vede solo dove c'è l'isola; se ci siamo già, si resta su quella che c'è.
  const { route } = document.body.dataset;
  if (!['home', 'server', 'visit'].includes(route)) emit('go', route?.startsWith('server') ? 'server' : 'home');
  openOver('Il tuo personaggio', {
    body: [
      field('Nome', input, h('p.hint', 'Lettere, numeri e trattino basso, al massimo 16.')),
      recentField,
      h('div.field', h('span.label', 'Skin'), h('div.row', button('Carica una skin', { icon: 'upload', kind: 'go', onclick: () => file.click() }), remove), file, status),
      h('p.hint', 'Il gioco parte senza accesso Microsoft: puoi giocare da solo, in rete locale e nei server che lo permettono.'),
    ],
    close: () => {
      clearTimeout(timer);
      if (input.value && input.value !== state.settings.username) rename(input.value).catch(failed('Nome non salvato'));
      scene.setView('island');
      offSkin();
    },
  });
  const offSkin = on('skin', sync);
  scene.setView('player');
  scene.greet();
  sync();
}
