// Lo stato dei server e degli inviti, e come cambia.

import { invoke, listen, openWeb } from './api.js';
import { scene } from './scene.js';
import { emit, on, reloadStore, state } from './state.js';
import { ago, button, confirm, dialog, failed, h, toast } from './ui/dom.js';
import { askName, isStranger } from './views/hello.js';
import { skinOf } from './views/player.js';

export const servers = {
  list: [],
  active: '',
  eula: false,
  live: { status: 'off', id: '', players: [], knocks: [], problems: [], pregen: -1 },
  progress: { phase: 'check', done: 0, total: 0, speed: 0 },
  options: {}, // per ogni programma, gli interruttori possibili
  relays: {}, // per i server che possono passare di mano: chi li ha adesso
  me: '', // la chiave di questo launcher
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
/** Il server in cui sto entrando da qui: il gioco si sta ancora preparando. */
export const entering = { id: '' };
export const isLive = (s) => !!s && servers.live.status !== 'off' && servers.live.id === s.id;

function apply(boot) {
  Object.assign(servers, { list: boot.store.servers, active: boot.store.active, eula: boot.store.eula, live: boot.live, progress: boot.progress, options: boot.options, relays: boot.relays || {}, me: boot.me || '' });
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
    if (live.status === 'on' && before.status !== 'on' && live.fixes?.length) toast(`Il server non si accendeva, e l’ho aggiustato: ${new Intl.ListFormat('it').format(live.fixes)}.`, { time: 20000 });
    if (before.passing && live.status === 'off') toast(`Fatto: adesso il server lo tiene acceso ${before.passing}.`);
    if (before.status !== 'off' && live.status === 'off') {
      reloadServers().catch(console.error); // copie, amici e aggiunte possono essere cambiati
      if (live.error) toast(`Il server si è spento da solo. ${live.error}`, { error: true, action: { label: 'Segnala', run: () => reportServer(live.id, live.error) } });
    }
    emit('live');
  });
  await listen('relay', (relays) => {
    servers.relays = relays;
    emit('live');
  });
  await listen('servers-changed', () => reloadServers().catch(console.error));
  await listen('relay-failed', (e) => toast(`Il server che ti hanno passato non si accende. ${e}`, { error: true }));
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

/** Il server può passare di mano, ed è di qualcun altro in questo momento? */
export const relayOf = (s) => (s?.relay ? { status: '', who: '', near: [], done: 0, total: 0, ...servers.relays[s.id] } : null);

/** Entra in un server che adesso tiene acceso un amico. */
export const joinRelay = (server) => invoke('server_link', { id: server.id }).then((link) => openInvite(link, true)).catch(failed('Non riesco a entrare'));

/** Perché non si può accendere la propria copia, e che cosa si può fare. */
function explainRelay(server, said) {
  const [, what, who, fresh] = said.split(':');
  if (what === 'acceso') {
    const close = dialog(`Lo tiene già acceso ${who}`, h('p', 'Il mondo è uno solo, quindi lo può ospitare una persona alla volta. Puoi entrare anche tu.'), [
      button('Chiudi', { onclick: () => close() }),
      button('Entra', { icon: 'play', kind: 'go', onclick: () => { close(); joinRelay(server); } }),
    ]);
    return;
  }
  const mine = +fresh ? `La tua copia è di ${ago(+fresh)} alle ${new Date(+fresh).toLocaleTimeString('it-IT', { hour: '2-digit', minute: '2-digit' })}` : 'Tu non hai ancora una copia';
  const close = dialog(`L’ultima partita ce l’ha ${who}`,
    h('div.stack',
      h('p', `${mine}, ma dopo ci hanno giocato ancora. Se ${who} apre NovaCraft anche solo un minuto, ricevo tutto da solo e poi puoi accenderlo.`),
      h('p', 'Se parti adesso riparti dalla tua copia: quello che hanno fatto dopo non ci sarà. Non si perde, resta fra le copie sul suo computer.')),
    [
      +fresh && button('Parti dalla mia', { onclick: () => { close(); startServer(server, true); } }),
      button('Aspetto', { kind: 'go', onclick: () => close() }),
    ]);
}

/** Passa il server acceso a un amico, con tutti dentro. */
export async function passServer(server, near) {
  const ok = await confirm(`Passare il server a ${near.name}?`, h('div.stack',
    h('p', `Chi è dentro resta sulla schermata di caricamento per un minuto e si ritrova nello stesso posto, sul computer di ${near.name}. Il link non cambia.`),
    h('p', 'Tu puoi restare a giocare, o chiudere tutto e andare a letto.')), `Passalo a ${near.name}`);
  if (!ok) return;
  try {
    await invoke('server_pass', { id: server.id, key: near.key });
  } catch (e) {
    failed(`Non riesco a passarlo a ${near.name}`)(e);
  }
}

export async function startServer(server, anyway = false) {
  if (!servers.eula) {
    if (!(await acceptRules())) return;
    await invoke('server_accept_rules');
    servers.eula = true;
  }
  try {
    await invoke('server_start', { id: server.id, anyway });
  } catch (e) {
    if (String(e).startsWith('staffetta:')) return explainRelay(server, String(e));
    if (e !== 'annullato') failed('Il server non si è acceso')(e);
  }
}

export async function stopServer() {
  const others = servers.live.players.filter((p) => p !== state.settings.username);
  const server = servers.list.find((s) => s.id === servers.live.id);
  const heir = others.length && relayOf(server)?.near[0];
  if (heir) {
    // C'è chi può continuare al posto nostro: spegnere non è l'unica scelta.
    const choice = await new Promise((done) => {
      let picked = '';
      const pick = (what) => () => { picked = what; close(); };
      const close = dialog('Vai via?', h('p', `Dentro ${others.length === 1 ? `c’è ${others[0]}` : `ci sono ${others.join(', ')}`}. ${heir.name} può tenerlo acceso al posto tuo, senza che nessuno esca.`), [
        button('Annulla', { onclick: pick('') }),
        button('Spegni', { onclick: pick('off') }),
        button(`Passalo a ${heir.name}`, { kind: 'go', onclick: pick('pass') }),
      ]);
      document.querySelector('dialog:last-of-type').addEventListener('close', () => done(picked));
    });
    if (choice === 'pass') return void (await invoke('server_pass', { id: server.id, key: heir.key }).catch(failed(`Non riesco a passarlo a ${heir.name}`)));
    if (!choice) return;
  } else if (others.length) {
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
    // Chi arriva per la prima volta da un invito si chiamerebbe Steve, come tutti gli altri.
    if (isStranger()) await askName({ invited: true });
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

/** Chi ospita ci affida il server: si chiede una volta sola, e solo a una persona. */
async function offerRelay() {
  const { card, code } = visit;
  const key = `novacraft-affidato:${card.link || code}`;
  if (!card.keeper || localStorage.getItem(key)) return;
  const ok = await confirm(`${card.host} ti affida ${card.name}`, h('div.stack',
    h('p', `Quando ${card.host} non c’è, o va a letto, potrai accenderlo tu: stesso mondo, stesso link. Tengo io una copia aggiornata sul tuo computer.`),
    h('p', 'Accetta solo se è una persona che conosci: insieme al mondo arrivano le sue mod, e le mod sono programmi.')), 'Accetto');
  if (!ok) return localStorage.setItem(key, 'no');
  if (!servers.eula) {
    if (!(await acceptRules())) return;
    await invoke('server_accept_rules');
    servers.eula = true;
  }
  try {
    await invoke('relay_accept', { text: card.link || code });
    await reloadServers();
    toast(`${card.name} è fra i tuoi server: la copia arriva mentre giochi.`);
  } catch (e) {
    failed('Non riesco a prenderlo in custodia')(e);
  }
}

/** Il permesso c'è: prepara l'isola e parte. */
export async function enterVisit() {
  await offerRelay().catch(console.error);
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
