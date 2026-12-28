// Lo stato dei server e degli inviti, e come cambia.

import { invoke, listen, openWeb } from './api.js';
import { scene } from './scene.js';
import { emit, on, reloadStore, state } from './state.js';
import { button, confirm, dialog, failed, h, toast } from './ui/dom.js';
import { skinOf } from './views/player.js';

export const servers = {
  list: [],
  active: '',
  eula: false,
  live: { status: 'off', id: '', players: [], knocks: [], problems: [], pregen: -1 },
  progress: { phase: 'check', done: 0, total: 0, speed: 0 },
  options: {}, // per ogni programma, gli interruttori possibili
};
export const visit = { status: '', code: '', card: null, why: '', strangers: [], invite: null, eager: false };

export const SOFTWARE = {
  paper: { name: 'Paper', text: 'Veloce, accetta i plugin' },
  vanilla: { name: 'Vanilla', text: 'Quello ufficiale' },
  purpur: { name: 'Purpur', text: 'Paper con più opzioni' },
  fabric: { name: 'Fabric', text: 'Mod leggere' },
  neoforge: { name: 'NeoForge', text: 'Mod grosse di oggi' },
  forge: { name: 'Forge', text: 'Mod classiche' },
  quilt: { name: 'Quilt', text: 'Anche mod Fabric' },
};
/** I preset, quando qualcosa non si è potuto aggiungere. */
const PROBLEMS = { undo: 'Annulla i danni', noCheats: 'Contro chi bara', smooth: 'qualche regolazione anti-lag', pregen: 'Terreno già pronto', homes: 'Case e teletrasporti', voice: 'Chat vocale', skins: 'Skin degli amici' };
export const softwareName = (s) => SOFTWARE[s?.software]?.name || '';
export const hasPlugins = (s) => ['paper', 'purpur'].includes(s?.software);
export const hasAddons = (s) => s && s.software !== 'vanilla';

export const activeServer = () => servers.list.find((s) => s.id === servers.active) || servers.list[0];
export const isLive = (s) => !!s && servers.live.status !== 'off' && servers.live.id === s.id;

function apply(boot) {
  Object.assign(servers, { list: boot.store.servers, active: boot.store.active, eula: boot.store.eula, live: boot.live, progress: boot.progress, options: boot.options });
  Object.assign(visit, boot.visit);
}

export async function reloadServers() {
  const boot = await invoke('server_boot');
  apply(boot);
  emit('servers');
  return boot;
}

export function put(server) {
  servers.list = servers.list.map((s) => (s.id === server.id ? server : s));
  emit('servers');
  return server;
}

export const updateServer = async (id, patch) => put(await invoke('server_update', { id, patch }));

export async function selectServer(id) {
  servers.active = id;
  emit('servers');
  await invoke('server_select', { id });
}

/** Chi è dentro, con la sua skin: sono le persone che si vedono sull'isola. */
let crowd = 0;
export async function showPeople(on, players, host) {
  const mine = ++crowd;
  const others = players.filter((n) => n !== host).slice(0, 8);
  const skins = await Promise.all(others.map((n) => skinOf(n)));
  if (mine === crowd) scene.setServer({ on, host, guests: others.map((name, i) => ({ name, ...skins[i] })) });
}
export function hidePeople() {
  crowd++;
  scene.setServer();
}

export async function listenServers() {
  on('knock', askKnock);
  await listen('server', (live) => {
    const before = servers.live;
    servers.live = live;
    const joined = live.players.filter((p) => !before.players?.includes(p) && p !== state.settings.username);
    if (live.status === 'on' && joined.length) toast(`${joined.join(' e ')} ${joined.length === 1 ? 'è entrato' : 'sono entrati'} nel server.`);
    for (const k of live.knocks) if (!before.knocks?.some((b) => b.key === k.key)) askKnock(k);
    if (before.status !== live.status && live.status === 'on' && live.problems.length) {
      const s = servers.list.find((x) => x.id === live.id);
      toast(`Per la ${s?.version} con ${softwareName(s)} non ${live.problems.length === 1 ? 'esiste ancora' : 'esistono ancora'}: ${live.problems.map((p) => PROBLEMS[p] || p).join(', ')}. Tutto il resto funziona.`);
    }
    if (before.status !== 'off' && live.status === 'off') {
      reloadServers().catch(console.error); // copie, amici e aggiunte possono essere cambiati
      if (live.error) toast(`Il server si è spento da solo. ${live.error}`, { error: true, action: { label: 'Segnala', run: () => reportServer(live.id, live.error) } });
    }
    emit('live');
  });
  await listen('server-progress', (p) => {
    servers.progress = p;
    emit('server-progress');
  });
  await listen('visit', (v) => {
    Object.assign(visit, v);
    emit('visit');
  });
  await listen('invite', async () => {
    const { opened } = await invoke('server_boot');
    if (opened) openInvite(opened);
  });
}

// ---------- Qualcuno bussa ----------

const doors = new Map();

function askKnock({ key, name, moved }) {
  const img = h('img', { alt: '' });
  skinOf(name).then(({ face }) => (img.src = face));
  const answer = (yes) => () => {
    invoke('server_answer', { key, yes });
    close();
  };
  // Il nome è di un amico ma il computer è nuovo: avrà il suo personaggio, quindi va chiesto bene.
  const title = moved ? `${name} da un altro computer?` : `${name} vuole entrare`;
  const el = h('div.knock', { role: 'alertdialog', 'aria-label': title },
    h('div.who', img, h('div', h('b', title), h('p', moved ? 'Prima chiediglielo: chi entra trova il suo personaggio con tutte le sue cose.' : 'È la prima volta: lo conosci?'))),
    h('div.row', button(moved ? 'Sì, è lui' : 'Fallo entrare', { icon: 'check', kind: 'go', onclick: answer(true) }), button('No', { onclick: answer(false) })));
  const close = () => {
    doors.delete(key);
    el.remove();
  };
  doors.set(key, close);
  document.getElementById('doors').append(el);
}

/** Toglie gli avvisi di chi non sta più aspettando. */
export function closeOldDoors() {
  for (const [key, close] of doors) if (!servers.live.knocks.some((k) => k.key === key)) close();
}

// ---------- Accendere ----------

/** Le regole di Minecraft per i server si accettano una volta, e le accetta una persona. */
function acceptRules() {
  return new Promise((done) => {
    let yes = false;
    const close = dialog('Prima di cominciare',
      h('div.stack',
        h('p', 'Per aprire un server Minecraft chiede di accettare le sue regole. In breve: niente copie pirata e niente vendite scorrette.'),
        h('button.link', { type: 'button', onclick: () => openWeb('https://www.minecraft.net/eula') }, 'Leggi le regole complete')),
      [button('Non ora', { onclick: () => close() }), button('Accetto', { kind: 'go', onclick: () => { yes = true; close(); } })]);
    document.querySelector('dialog:last-of-type').addEventListener('close', () => done(yes));
  });
}

export async function startServer(server) {
  if (!servers.eula) {
    if (!(await acceptRules())) return;
    await invoke('server_accept_rules');
    servers.eula = true;
  }
  try {
    await invoke('server_start', { id: server.id });
  } catch (e) {
    if (e !== 'annullato') failed('Il server non si è acceso')(e);
  }
}

export async function stopServer() {
  const others = servers.live.players.filter((p) => p !== state.settings.username);
  if (others.length) {
    const ok = await confirm('Spegnere il server?', `Dentro ${others.length === 1 ? `c’è ${others[0]}` : `ci sono ${others.join(', ')}`}: ${others.length === 1 ? 'verrà scollegato' : 'verranno scollegati'}. Il mondo si salva da solo.`, 'Spegni');
    if (!ok) return;
  }
  await invoke('server_stop').catch(failed('Il server non si spegne'));
}

// ---------- Inviti ----------

/**
 * Mostra la pagina di un invito, senza ancora disturbare chi ospita.
 * `eager`: ha appena premuto Entra sulla sua isola, quindi si bussa subito.
 * Un link aperto da fuori invece aspetta sempre il clic.
 */
export async function openInvite(text, eager = false) {
  try {
    const invite = await invoke('visit_read', { text });
    Object.assign(visit, { status: '', card: null, why: '', strangers: [], invite, code: text, eager });
    emit('go', 'visit');
  } catch (e) {
    failed('Invito non valido')(e);
  }
}

/** "Ho un invito": si incolla il link ricevuto. */
export function askInvite() {
  const input = h('input', { type: 'text', placeholder: 'Incolla qui il link che ti hanno mandato', 'aria-label': 'Link di invito', spellcheck: false, autocomplete: 'off' });
  const open = () => {
    if (!input.value.trim()) return input.focus();
    close();
    openInvite(input.value);
  };
  input.addEventListener('keydown', (e) => e.key === 'Enter' && open());
  const close = dialog('Entra da un amico', h('div.stack', h('p', 'Se il link non apre NovaCraft da solo, incollalo qui.'), input), [button('Annulla', { onclick: () => close() }), button('Apri', { kind: 'go', onclick: open })]);
  input.focus();
}

/** Il permesso c'è: prepara l'isola e parte. */
export async function enterVisit() {
  let trust = false;
  if (visit.strangers.length) {
    trust = await confirm('Ti fidi di chi ospita?',
      h('div.stack', h('p', `${visit.card.host} usa ${visit.strangers.length === 1 ? 'una mod che non sta' : `${visit.strangers.length} mod che non stanno`} su Modrinth, quindi me ${visit.strangers.length === 1 ? 'la' : 'le'} faccio passare dal suo computer. Una mod è un programma: accetta solo se è una persona che conosci.`), h('p.quote', visit.strangers.slice(0, 8).join(', '))),
      'Mi fido, entra');
    if (!trust) return;
  }
  try {
    const entering = invoke('visit_enter', { trust });
    // L'isola nasce subito: si va a vederla mentre si prepara.
    setTimeout(() => reloadStore().then(() => emit('go', 'home')).catch(console.error), 400);
    await entering;
    emit('installed');
  } catch (e) {
    if (e !== 'annullato') failed('Non riesco a entrare')(e);
  }
}
