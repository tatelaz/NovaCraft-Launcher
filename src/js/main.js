// NovaCraft Launcher: da qui parte tutto.

import '@fontsource/jersey-10';
import '@fontsource-variable/rubik';

import { invoke, isMac, onFileDrop, windowAction } from './api.js';
import { isModded, loaderName } from './loaders.js';
import { report, startListening, syncScene } from './play.js';
import { scene } from './scene.js';
import { activeServer, closeOldDoors, isLive, listenServers, openInvite, reloadServers, servers, stopServer } from './server.js';
import { active, applyStore, emit, latestRelease, loadVersions, on, reloadStore, state, updateProfile } from './state.js';
import { button, dialog, failed, fill, h, plural, toast } from './ui/dom.js';
import { LOGO } from './ui/icons.js';
import { offerUpdate, tellNews, update, watchUpdates } from './update.js';
import { hashString, BIOME_IDS } from './world/islands.js';
import { askName, isStranger } from './views/hello.js';
import { home } from './views/home.js';
import { mods } from './views/mods.js';
import { faceOf, loadSkin, openPlayer, useSkin } from './views/player.js';
import { photos } from './views/photos.js';
import { serverPreset } from './views/preset.js';
import { serverHome } from './views/server.js';
import { serverFromModpack } from './views/serverform.js';
import { gameConsole, settings } from './views/settings.js';
import { closeAllSheets, closeSheet, sheetOpen } from './views/sheet.js';
import { visitPage } from './views/visit.js';
import { watchTroubles } from './views/feedback.js';
import { worldMap } from './views/map.js';
import { refreshIsland } from './views/worldisle.js';
import { worlds } from './views/worlds.js';

const page = document.getElementById('page');
const ROUTES = {
  home,
  mods,
  'mods-installed': (p) => mods(p, 'installed'),
  modpacks: (p) => mods(p, 'modpacks'),
  worlds,
  map: worldMap,
  photos,
  settings,
  console: (p) => gameConsole(p),
  server: serverHome,
  'server-preset': serverPreset,
  'server-mods': (p) => mods(p, '', { server: activeServer() }),
  'server-modpacks': (p, { draft }) => mods(p, 'modpacks', { draft }),
  'server-console': (p) => gameConsole(p, true),
  visit: visitPage,
};
/** Le schermate con l'isola in vista. */
const WITH_ISLAND = ['home', 'server', 'visit'];
/** Schermate e voci del menu a cui appartengono. */
const TAB = { 'mods-installed': 'mods', modpacks: 'mods', map: 'worlds', console: 'settings', 'server-preset': 'server', 'server-mods': 'server', 'server-modpacks': 'server', 'server-console': 'server', visit: 'home' };
let route = null;
let leave = null;
let look = () => null;

/**
 * Di chi sono l'isola e il cielo di una pagina: del server nelle sue, dell'isola
 * scelta nelle altre. Le impostazioni non parlano di nessuna: resta quella di prima.
 */
function lookOf(name, to) {
  if (name === 'server-modpacks') return () => to.draft || activeServer();
  if (name.startsWith('server-')) return activeServer;
  // La pagina del server e quella dell'invito mostrano da sole la loro.
  return ['server', 'visit', 'settings', 'console'].includes(name) ? () => null : active;
}

function showLook() {
  const it = !sheetOpen() && look(); // nei pannelli comanda l'anteprima
  if (it) scene.show(it);
}

function go(to) {
  const name = to.name || to;
  if (name === route && ['home', 'server'].includes(name)) return;
  closeAllSheets();
  leave?.();
  page.replaceChildren();
  route = name;
  document.body.dataset.route = name;
  scene.setHome(WITH_ISLAND.includes(name));
  look = lookOf(name, to);
  showLook();
  leave = ROUTES[name](page, to);
  for (const b of document.querySelectorAll('#bar [data-go]')) {
    if (b.dataset.go === (TAB[name] || name)) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  }
}

function drawBar() {
  const tab = (id, label) => h('button', { type: 'button', 'data-go': id, onclick: () => { closeAllSheets(); go(id); } }, label);
  const head = h('img', { alt: '' });
  const name = h('b');
  const me = h('button.me', { type: 'button', title: 'Nome e skin', onclick: () => (sheetOpen() && scene.view === 'player' ? closeSheet() : openPlayer()) }, head, name);
  const sync = () => {
    name.textContent = state.settings.username;
    faceOf(state.settings.username).then((u) => (head.src = u));
  };
  on('settings', sync);
  on('skin', sync);
  sync();
  const fresh = button('Aggiorna', { icon: 'download', kind: 'go', title: 'È pronta una nuova versione del launcher', onclick: offerUpdate });
  fresh.classList.add('small');
  const syncUpdate = () => (fresh.hidden = !update.ready);
  on('update', syncUpdate);
  syncUpdate();

  fill(document.getElementById('bar'),
    h('span.brand', { html: LOGO, title: 'NovaCraft' }),
    h('nav', { 'aria-label': 'Sezioni' }, tab('home', 'Gioca'), tab('server', 'Server'), tab('mods', 'Mod'), tab('worlds', 'Mondi'), tab('photos', 'Foto')),
    h('span.space', { 'data-tauri-drag-region': true }),
    fresh,
    me,
    button('', { icon: 'gear', title: 'Impostazioni', kind: 'bare', onclick: () => go('settings') }),
    !isMac && h('div.win',
      button('', { icon: 'min', title: 'Riduci a icona', kind: 'bare', onclick: () => windowAction('minimize') }),
      button('', { icon: 'max', title: 'Ingrandisci', kind: 'bare', onclick: () => windowAction('toggleMaximize') }),
      button('', { icon: 'close', title: 'Chiudi', kind: 'bare', onclick: closeWindow })));
  document.querySelector('#bar > .btn.bare').dataset.go = 'settings';
}

/**
 * Chiudere la finestra a volte è una scelta: col server acceso gli amici sono dentro, e
 * mentre si scarica ci si fermerebbe a metà.
 */
function closeWindow() {
  if (servers.live.status === 'off') {
    if (state.game.status !== 'preparing') return windowAction('close');
    const pack = state.game.profileId === 'modpack' || state.game.profileId === 'server-new';
    const shut = dialog('Sto ancora preparando', h('p', pack ? 'Se chiudi adesso il modpack resta a metà, e la prossima volta si ricomincia da capo.' : 'Se chiudi adesso mi fermo. Quello che è già arrivato resta: la prossima volta riparto da lì.'), [
      button('Chiudi lo stesso', { onclick: () => windowAction('close') }),
      button('Aspetto', { kind: 'go', onclick: () => shut() }),
    ]);
    return;
  }
  const name = servers.list.find((s) => s.id === servers.live.id)?.name || 'Il server';
  const close = dialog(`${name} è acceso`,
    h('p', 'Puoi chiudere la finestra e lasciarlo andare: trovi NovaCraft fra le icone vicino all’orologio. Oppure lo spengo ed esco.'),
    [
      button('Spegni ed esci', { onclick: async () => {
        close();
        const off = on('live', () => {
          if (servers.live.status !== 'off') return;
          off();
          windowAction('close');
        });
        await stopServer();
        if (servers.live.status === 'on') off(); // ci ha ripensato
      } }),
      button('Lascialo acceso', { kind: 'go', onclick: () => { close(); windowAction('close'); } }),
    ]);
}

/** Profili creati con le versioni precedenti, che stavano nella memoria della pagina. */
async function importLegacy() {
  const read = (key) => {
    try {
      return JSON.parse(localStorage.getItem(key));
    } catch {
      return null;
    }
  };
  if (localStorage.getItem('novacraft-importato')) return false;
  const old = read('novacraft-settings');
  const instances = read('novacraft-instances');
  if (old || instances) applyStore(await invoke('import_legacy', { settings: old || {}, instances: instances || [] }));
  if (old?.customSkin) await invoke('skin_set', { name: state.settings.username, data: old.customSkin }).catch(console.error);
  localStorage.setItem('novacraft-importato', '1');
  return !!(old || instances);
}

/** Chi arriva dal vecchio launcher vede subito che non ha perso niente. */
async function welcome() {
  const sum = { worlds: 0, mods: 0, shots: 0 };
  for (const p of state.profiles) {
    const [worldList, modList, shots] = await Promise.all([
      invoke('world_list', { id: p.id }),
      invoke('content_list', { id: p.id, kind: 'mod' }),
      invoke('shot_list', { id: p.id }),
    ]);
    sum.worlds += worldList.length;
    sum.shots += shots.length;
    sum.mods += modList.length;
    // Mod presenti ma spente: succede a chi giocava senza un caricatore.
    const { sleeping } = isModded(p) ? {} : await invoke('profile_summary', { id: p.id });
    if (sleeping) sum.sleeping = { id: p.id, name: p.name, loader: sleeping };
  }
  const found = [
    plural(state.profiles.length, 'profilo', 'profili'),
    sum.worlds && plural(sum.worlds, 'mondo', 'mondi'),
    sum.mods && plural(sum.mods, 'mod', 'mod'),
    sum.shots && plural(sum.shots, 'foto', 'foto'),
  ].filter(Boolean);
  const last = found.pop();
  const close = dialog('Il tuo NovaCraft, tutto nuovo',
    h('div.stack',
      h('p', 'Ho portato qui tutto quello che avevi nel vecchio launcher:'),
      h('p.haul', found.length ? `${found.join(', ')} e ${last}` : last),
      h('p', 'Ogni profilo adesso è un’isola, con le sue mod e i suoi mondi. Premi Modifica per darle il nome e l’aspetto che vuoi.')),
    [
      sum.sleeping && button('Accendi le mod', { onclick: () => { close(); updateProfile(sum.sleeping.id, { loader: sum.sleeping.loader }).then(() => { emit('installed'); toast(`Mod accese su ${sum.sleeping.name}.`); }, failed('Mod non accese')); } }),
      button('Andiamo!', { kind: 'go', onclick: () => { close(); scene.greet(); } }),
    ]);
}

/** Un'isola senza versione prende l'ultima stabile. */
async function fillVersions() {
  const latest = latestRelease();
  if (!latest) return;
  for (const p of state.profiles.filter((x) => !x.version)) await updateProfile(p.id, { version: latest });
}

const refreshVersions = () => loadVersions(true).then(fillVersions).catch(console.error);

/** Nelle pagine di un server i file trascinati sono per lui, non per l'isola. */
function dropTarget() {
  const server = route === 'server' || route.startsWith('server-') ? activeServer() : null;
  return server && route !== 'server-modpacks' ? { ...server, server: true } : active();
}

async function handleDrop(paths) {
  const p = dropTarget();
  const done = await invoke('import_files', { id: p.id, paths }).catch((e) => (failed('File non importati')(e), []));
  const NAMES = { mod: ['mod', 'mod'], plugin: ['plugin', 'plugin'], shader: ['shader', 'shader'], resourcepack: ['texture', 'texture'], world: ['mondo', 'mondi'] };
  const good = {};
  for (const f of done) {
    if (f.error) toast(`${f.name}: ${f.error}.`, { error: true });
    else if (f.kind === 'skin') await useSkin(f.image).then((said) => toast(said), failed(`${f.name} non è una skin`));
    else if (f.kind === 'modpack') {
      go('home');
      const name = f.name.replace(/\.mrpack$/i, '');
      invoke('modpack_install', { name, biome: BIOME_IDS[hashString(name) % BIOME_IDS.length], project: null, path: f.path })
        .then(reloadStore)
        .then(() => toast(`${name} è pronta: premi il pulsante per partire.`), (e) => e !== 'annullato' && failed(`${name} non installato`)(e));
    } else good[f.kind] = (good[f.kind] || 0) + 1;
  }
  const list = Object.entries(good).map(([k, n]) => plural(n, ...NAMES[k]));
  if (!list.length) return;
  let note = '';
  const loader = done.find((f) => !f.error && f.loader)?.loader;
  if (p.server) note = isLive(p) ? ' Vale dalla prossima accensione.' : '';
  else if (loader && !isModded(p)) {
    await updateProfile(p.id, { loader });
    note = ` Ho acceso le mod su quest’isola, con ${loaderName(loader)}.`;
  }
  if (good.mod && p.loaderVersion && !p.server) await reloadStore();
  toast(`Aggiunto a ${p.name}: ${list.join(' e ')}.${note}`);
  emit('imported');
  emit('installed');
}

async function start() {
  if (isMac) document.documentElement.classList.add('mac');
  const boot = await invoke('boot');
  applyStore(boot.store);
  Object.assign(state, { game: boot.game, progress: boot.progress, systemRamMb: boot.systemRamMb, dataDir: boot.dataDir, version: boot.version });
  const moved = await importLegacy().catch(console.error);

  scene.init(document.getElementById('sky'), document.getElementById('world'));
  if (import.meta.env.DEV) window.scene = scene; // per guardarci dentro dal browser
  scene.setMotion(state.settings.motion);
  scene.show(active(), { instant: true });
  scene.setSky(state.settings.sky);
  scene.onPhase = () => emit('phase');
  scene.onPlayerClick = openPlayer;
  on('active', showLook);
  on('sheet', showLook);
  on('active', syncScene);
  on('played', (id) => refreshIsland(id).catch(console.error));
  on('settings', (patch) => {
    if ('sky' in patch) scene.setSky(patch.sky);
    if ('motion' in patch) scene.setMotion(patch.motion);
  });
  on('go', go);

  const serverBoot = await reloadServers().catch(console.error);
  await startListening();
  await listenServers();
  on('live', closeOldDoors);
  on('server-modpack', ({ draft, hit }) => serverFromModpack(draft, hit));
  syncScene();
  drawBar();
  // Chi riapre la finestra col server acceso torna per quello.
  go(servers.live.status !== 'off' ? 'server' : 'home');
  requestAnimationFrame(() => requestAnimationFrame(() => invoke('window_ready')));

  loadSkin().then(() => scene.greet());
  const stranger = !boot.exit && !moved && isStranger();
  if (boot.exit) report(boot.exit);
  else if (moved) welcome().catch(console.error);
  else if (boot.news !== null && boot.news !== undefined) tellNews(boot.news);
  else if (stranger && !serverBoot?.opened) askName();
  if (serverBoot?.opened) openInvite(serverBoot.opened);
  for (const k of servers.live.knocks) emit('knock', k); // chi bussava mentre la finestra non c'era
  watchTroubles().catch(console.error);
  watchUpdates(!boot.exit && !moved && servers.live.status === 'off');
  // Prima l'elenco salvato (immediato), poi quello aggiornato da Mojang.
  loadVersions(false).then(fillVersions).catch(console.error).then(refreshVersions);
  // Aperto senza internet: appena torna si recupera, senza dover riavviare.
  addEventListener('online', refreshVersions);
  on('retry-versions', refreshVersions);

  const drop = document.getElementById('drop');
  onFileDrop({ over: () => (drop.hidden = false), leave: () => (drop.hidden = true), drop: handleDrop }).catch(console.error);
}

document.addEventListener('contextmenu', (e) => {
  if (!e.target.closest('input, .console, pre') && !import.meta.env.DEV) e.preventDefault();
});

start().catch((e) => {
  console.error(e);
  invoke('window_ready').catch(() => {});
  toast(`NovaCraft non si è avviato bene: ${e?.message || e}`, { error: true });
});
