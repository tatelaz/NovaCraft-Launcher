// Finto backend, usato solo aprendo la pagina in un browser durante lo sviluppo.
// Non finisce mai nel programma vero.

const now = Date.now();
const DAY = 864e5;
const q = new URLSearchParams(location.search);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const handlers = {};
const emit = (n, d) => (handlers[n] || []).forEach((f) => f(d));

const store = {
  settings: { username: q.get('nuovo') ? 'Steve' : 'CR7', recentNames: q.get('nuovo') ? [] : ['CR7', 'ricky', 'Steve'], sky: q.get('sky') || 'auto', motion: q.get('motion') !== '0', freeOnPlay: true, autoUpdate: true, autoReport: q.get('segnala') === '1', autoFix: true, sameOptions: true, autoCopies: true },
  active: q.get('isola') || 'default',
  profiles: [
    { id: 'default', name: 'Casa', biome: q.get('b') || 'plains', seed: 7, version: '26.3', loader: 'fabric', ramMb: 0, dir: '', playSecs: 45200, lastPlayed: now - DAY },
    { id: 'i1', name: 'Survival con gli amici', biome: 'cherry', seed: 21, version: '1.21.4', loader: 'fabric', ramMb: 6144, dir: 'instances/i1', playSecs: 8200, lastPlayed: now - 4 * DAY },
    { id: 'i2', name: 'PvP', biome: 'nether', seed: 5, version: '1.8.9', loader: 'vanilla', ramMb: 0, dir: 'instances/i2', playSecs: 0, lastPlayed: null },
    { id: 'i3', name: 'Creativa', biome: 'end', seed: 12, version: '1.20.1', loader: 'vanilla', ramMb: 0, dir: 'instances/i3', playSecs: 1300, lastPlayed: now - 30 * DAY },
  ],
};
// Pezzi di mondi veri, preparati con `NOVACRAFT_CAMPIONE=<cartella> cargo test --lib samples_for_the_page -- --ignored`
const SAMPLE = `/@fs/${__SAMPLES__}`;
const lands = {};
let lost = [{ profile: { id: 'vecchia', name: 'Skyblock', biome: 'lagoon', seed: 4, version: '1.19.2', loader: 'vanilla' }, when: now - 12 * DAY, size: 1.3e9, worlds: 1 }, { profile: { id: 'boh', name: 'Isola ritrovata', biome: 'snow', seed: 8, version: '1.20.1', loader: 'forge' }, when: 0, size: 6.4e8, worlds: 0 }];
let copies = [0, 1, 2, 5].map((d, i) => ({ id: String(i), time: now - d * DAY - 3e6, why: ['auto', 'mano', 'auto', 'prima'][i], size: 41e6 }));
let game = q.get('aggiusta') ? { status: q.get('aggiusta') === '2' ? 'preparing' : 'mending', profileId: 'default', since: 0, fixes: ['ho messo Iris 1.6.4 al posto di Iris 1.6.11'] } : { status: 'idle', profileId: '', since: 0 };
let progress = { phase: 'check', done: 0, total: 0, speed: 0 };
let cancelled = false;
let exit = q.get('exit')
  ? { profileId: 'default', secs: 4310, crashed: q.get('exit') === 'crash', code: 1, cause: 'missing-mod', fixes: q.get('fixes') ? ['ho aggiunto Balm, che serviva a Waystones', 'ho dato 6 GB di memoria al posto di 4 GB: era finita'] : [], detail: "Mod 'Sodium Extra' (sodium-extra) 0.6.0 requires any version of sodium, which is missing!", log: 'java.lang.RuntimeException: …\n\tat net.fabricmc.loader.impl.launch.knot.Knot.launch(Knot.java:74)\n\tat net.fabricmc.loader.impl.launch.knot.KnotClient.main(KnotClient.java:23)', crashReport: null, newShots: 2 }
  : null;
const installed = new Set(['26.3', '1.21.4', '1.20.1']);
let mods = [
  ['fabric-api-0.162.0+26.3.jar', 'Fabric API', '0.162.0+26.3', 'Core API module providing key hooks and intercompatibility features.', 1.77e6],
  ['iris-fabric-1.11.7.jar', 'Iris', '1.11.7', 'A modern shaders mod for Minecraft intended to be compatible with existing OptiFine shader packs', 2.85e6],
  ['sodium-fabric-0.9.3.jar', 'Sodium', '0.9.3', 'Sodium is a powerful rendering engine for Minecraft which improves frame rates and reduces micro-stutter.', 1.91e6],
  ['modmenu-15.0.jar.disabled', 'Mod Menu', '15.0.0', 'Adds a mod menu to view the list of mods you have installed.', 0.9e6],
].map(([file, name, version, description, size]) => ({ file, name, version, description, size, icon: false, enabled: !file.endsWith('.disabled'), loaders: [file.includes('iris') && q.get('mista') ? 'neoforge' : 'fabric'] }));

const versions = async () => {
  const j = await (await fetch('https://piston-meta.mojang.com/mc/game/version_manifest_v2.json')).json();
  return j.versions.map((v) => ({ id: v.id, kind: v.type, time: v.releaseTime, installed: installed.has(v.id) }));
};
const setGame = (g) => emit('game', (game = g));

// ---------- Lato server ----------

const OPTIONS = { approve: true, undo: true, noCheats: false, smooth: true, pregen: true, autoStop: true, homes: true, voice: false, skins: true, backups: true };
const RULES = { mode: 'survival', difficulty: 'normal', hardcore: false, pvp: true, view: 10, maxPlayers: 10 };
const makeServer = (s) => ({ id: `server_${Date.now()}`, biome: 'plains', seed: 21, software: 'paper', version: '26.3', ramMb: 0, friends: [], island: '', lastOn: null, ...s, options: { ...OPTIONS, ...s.options }, rules: { ...RULES, ...s.rules } });
const FRIENDS = [['Ricky', 0], ['Sofi', 1], ['Teo', 3]].map(([name, d]) => ({ key: `k-${name}`, name, allowed: true, lastSeen: now - d * DAY }));
const RELAY = { key: 'x', turn: 4, step: 2, keepers: [{ key: 'io', name: 'CR7' }, { key: 'k-Ricky', name: 'Ricky' }], fresh: now - 9 * 6e4, copy: 1, placed: 1 };
const relays = { s1: { status: q.get('staffetta') === 'via' ? 'live' : q.get('staffetta') === 'arriva' ? 'pulling' : '', who: 'Ricky', done: 31e6, total: 88e6, near: isOnNow() ? [{ key: 'k-Ricky', name: 'Ricky', power: 80, synced: true }] : [] } };
function isOnNow() { return q.get('acceso'); }
let serverStore = {
  eula: q.get('eula') !== '0',
  active: 's1',
  servers: q.get('server') === '0' ? [] : [makeServer({ id: 's1', name: 'Gli Esploratori', friends: FRIENDS, lastOn: now, relay: q.get('staffetta') ? RELAY : null }), makeServer({ id: 's2', name: 'Solo PvP', biome: 'nether', seed: 5, software: 'vanilla', version: '1.21.4' }), makeServer({ id: 's3', name: 'Cobblemon', biome: 'mushroom', seed: 9, software: 'neoforge', version: '1.21.1' })],
};
const isOn = q.get('acceso');
let live = { status: isOn ? 'on' : 'off', id: 's1', since: now - 42 * 6e4, players: isOn ? ['CR7', 'Ricky', 'Sofi', 'Teo'].slice(isOn === '2' ? 1 : 0) : [], knocks: [], link: isOn ? 'ready' : '', lag: 0, pregen: -1, problems: [], error: null, passing: '' };
const setLive = (p) => emit('server', (live = { ...live, ...p }));
if (q.get('bussa')) setTimeout(() => setLive({ knocks: [q.get('bussa') === '2' ? { key: 'k9', name: 'Ricky', moved: true } : { key: 'k9', name: 'Luca', moved: false }] }), 900);
const INVITE = { biome: 'plains', seed: 21, version: '26.3', host: 'CR7', name: 'Gli Esploratori' };
const CARD = { ...INVITE, loader: 'fabric', loaderVersion: '', mods: Array.from({ length: 12 }, (_, i) => ({ file: `m${i}.jar`, url: 'x' })), pack: null, players: ['CR7', 'Ricky', 'Sofi', 'Teo'], maxPlayers: 10 };
const findServer = (id) => serverStore.servers.find((s) => s.id === id);

const run = {
  server_boot: () => ({ store: structuredClone(serverStore), live, progress: { phase: 'check', done: 0, total: 0, speed: 0 }, options: { paper: Object.keys(OPTIONS), purpur: Object.keys(OPTIONS), fabric: Object.keys(OPTIONS), quilt: Object.keys(OPTIONS), vanilla: ['approve', 'smooth', 'autoStop', 'skins', 'backups'], forge: ['approve', 'smooth', 'pregen', 'autoStop', 'voice', 'backups'], neoforge: ['approve', 'smooth', 'pregen', 'autoStop', 'voice', 'skins', 'backups'] }, relays, me: 'io', visit: { status: '', code: '', card: null, why: '', strangers: [] }, opened: q.get('invito') ? 'x' : null }),
  server_accept_rules: () => void (serverStore.eula = true),
  softwares_available: async ({ version }) => (await wait(300), { paper: true, vanilla: true, purpur: !version.startsWith('1.8'), fabric: !version.startsWith('1.8'), quilt: !version.startsWith('1.8'), forge: true, neoforge: /^(1\.2|2)/.test(version) }),
  server_create: async ({ draft }) => {
    await wait(600);
    const s = makeServer(draft);
    serverStore.servers.push(s);
    serverStore.active = s.id;
    return s;
  },
  server_update: ({ id, patch }) => {
    const s = findServer(id);
    for (const [k, v] of Object.entries(patch)) s[k] = typeof v === 'object' && v ? { ...s[k], ...v } : v;
    return structuredClone(s);
  },
  server_select: ({ id }) => void (serverStore.active = id),
  server_remove: ({ id }) => {
    const server = findServer(id);
    serverStore.servers = serverStore.servers.filter((s) => s !== server);
    return { server, token: 't' };
  },
  server_restore: ({ removed }) => void serverStore.servers.push(removed.server),
  server_start: async ({ id }) => {
    setLive({ status: 'preparing', id, players: [], error: null });
    for (let i = 0; i <= 10; i++) {
      emit('server-progress', { phase: 'download', done: i * 6e6, total: 6e7, speed: 2e7 });
      await wait(150);
    }
    setLive({ status: 'starting' });
    setTimeout(() => setLive({ status: 'on', since: Date.now(), link: 'ready', pregen: 12 }), 1500);
  },
  server_stop: () => {
    setLive({ status: 'stopping' });
    setTimeout(() => setLive({ status: 'off', players: [], knocks: [], link: '' }), 900);
  },
  server_enter: async () => (await wait(500), setLive({ players: ['CR7', ...live.players.filter((p) => p !== 'CR7')] }), store.profiles[0]),
  server_keeper: ({ id, key, on }) => {
    const s = findServer(id);
    s.relay ||= structuredClone({ ...RELAY, keepers: [RELAY.keepers[0]] });
    s.relay.keepers = s.relay.keepers.filter((k) => k.key !== key);
    if (on) s.relay.keepers.push({ key, name: s.friends.find((f) => f.key === key).name });
    if (s.relay.keepers.length < 2) s.relay = null;
    return structuredClone(s);
  },
  server_pass: async () => {
    setLive({ passing: 'Ricky' });
    await wait(1500);
    setLive({ status: 'stopping' });
    setTimeout(() => {
      relays.s1 = { status: 'live', who: 'Ricky', near: [], done: 0, total: 0 };
      setLive({ status: 'off', players: [], knocks: [], link: '', passing: '' });
      emit('relay', { ...relays });
    }, 1500);
  },
  relay_accept: () => findServer('s1'),
  server_command: () => {},
  server_log: ({ since }) => ({ next: 4, lines: ['[NovaCraft] Accendo Gli Esploratori (Paper 26.3), 2560 MB di memoria', '[12:00:01 INFO]: Done (5.1s)! For help, type "help"', '[12:04:10 INFO]: Ricky joined the game', '[12:06:33 WARN]: Can\'t keep up! Is the server overloaded?'].map((text) => ({ err: false, text })).slice(since) }),
  server_link: () => 'https://tatelaz.github.io/NovaCraft-Launcher/#AQk3f9Zb1xT8mQ2vLrW0nYcHsD5uEoKjPaGiRtFwXqNzB7lMhVdCyU6',
  server_new_link: ({ id }) => findServer(id),
  server_answer: ({ yes }) => setLive({ knocks: [], players: yes ? [...live.players, 'Luca'] : live.players }),
  server_forget_friend: ({ id, key }) => {
    const s = findServer(id);
    s.friends = s.friends.filter((f) => f.key !== key);
    return structuredClone(s);
  },
  server_backups: () => [{ file: 'a.zip', time: now - DAY / 3, size: 41e6 }, { file: 'b.zip', time: now - DAY * 1.4, size: 39e6 }],
  server_backup: async () => void (await wait(900)),
  server_restore_backup: () => {},
  server_worlds: () => [{ island: 'default', islandName: 'Casa', folder: 'a', name: 'Nuovo mondo', version: '26.3' }, { island: 'i3', islandName: 'Creativa', folder: 'c', name: 'Un cuore solo', version: '1.20.1' }],
  visit_read: () => INVITE,
  visit_open: async () => {
    emit('visit', { status: 'connecting', code: 'x', card: null, why: '', strangers: [] });
    await wait(1200);
    if (q.get('invito') === 'no') return void emit('visit', { status: 'failed', why: 'off' });
    emit('visit', { status: 'waiting' });
    if (q.get('invito') === 'aspetta') return;
    await wait(1600);
    emit('visit', { status: 'ready', card: { ...CARD, keeper: q.get('invito') === 'affida', link: 'x' }, strangers: q.get('invito') === 'mod' ? ['mod-strana.jar'] : [] });
  },
  visit_leave: () => {},
  visit_enter: async () => (await wait(900), store.profiles[0]),
  boot: () => ({ store: structuredClone(store), game, progress, news: q.get('news'), exit: ((e) => ((exit = null), e))(exit), systemRamMb: 16232, dataDir: 'C:\\Users\\Tu\\AppData\\Roaming\\NovaCraft', version: '1.0.0' }),
  window_ready: () => {},
  take_exit: () => ((e) => ((exit = null), e))(exit),
  import_legacy: () => store,
  store_get: () => structuredClone(store),
  save_settings: ({ patch }) => (q.get('rotto') ? Promise.reject('disco pieno') : (store.settings = { ...store.settings, ...patch })),
  create_profile: ({ draft }) => {
    const p = { ...draft, id: `i${Date.now()}`, playSecs: 0, lastPlayed: null };
    store.profiles.push(p);
    store.active = p.id;
    return p;
  },
  update_profile: ({ id, patch }) => Object.assign(store.profiles.find((p) => p.id === id), patch),
  select_profile: ({ id }) => void (store.active = id),
  remove_profile: ({ id }) => {
    const p = store.profiles.find((x) => x.id === id);
    store.profiles = store.profiles.filter((x) => x !== p);
    if (store.active === id) store.active = 'default';
    lost.push({ profile: p, when: Date.now(), size: 84e6, worlds: 2 });
    return p;
  },
  restore_profile: ({ id }) => {
    const l = lost.find((x) => x.profile.id === id);
    lost = lost.filter((x) => x !== l);
    store.profiles.push(l.profile);
    return l.profile;
  },
  lost_islands: () => lost,
  forget_island: ({ id }) => ((lost = lost.filter((x) => x.profile.id !== id)), 'token'),
  profile_summary: ({ id }) => {
    const p = store.profiles.find((x) => x.id === id);
    return { installed: installed.has(p.version), mods: p.loader === 'vanilla' ? 0 : 4, sleeping: null, autoRamMb: 4096, world: ['default', 'i1'].includes(id) ? { folder: 'Nuovo mondo', name: 'Nuovo mondo', icon: false, version: '26.3', lastPlayed: now - DAY } : null };
  },
  versions,
  loaders_available: async ({ version }) => (await wait(300), { fabric: !version.startsWith('1.8'), quilt: !version.startsWith('1.8'), forge: true, neoforge: /^(1\.2|2)/.test(version) }),
  play: async ({ id }) => {
    cancelled = false;
    setGame({ status: 'preparing', profileId: id, since: 0 });
    const p = store.profiles.find((x) => x.id === id);
    if (!installed.has(p.version)) {
      const total = 412e6;
      for (let d = 0; d <= total; d += 6.1e6) {
        if (cancelled) {
          setGame({ status: 'idle', profileId: '', since: 0 });
          throw 'annullato';
        }
        emit('progress', (progress = { phase: 'download', done: d, total, speed: 31e6 }));
        await wait(110);
      }
      installed.add(p.version);
    }
    await wait(500);
    setGame({ status: 'running', profileId: id, since: Date.now() });
  },
  repair: async ({ id }) => {
    setGame({ status: 'preparing', profileId: id, since: 0 });
    await wait(1500);
    setGame({ status: 'idle', profileId: '', since: 0 });
  },
  cancel: () => void (cancelled = true),
  stop_game: () => {
    exit = { profileId: game.profileId, secs: 65, crashed: false, newShots: 0 };
    setGame({ status: 'idle', profileId: '', since: 0 });
    emit('exited');
  },
  game_log: ({ since }) => ({
    next: 6,
    lines: ['[NovaCraft] Avvio di Minecraft 26.3 (Fabric), 4096 MB di memoria, giocatore CR7', '[main/INFO]: Loading Minecraft 26.3 with Fabric Loader 0.20.1', '[main/INFO]: Loading 58 mods', '[Render thread/WARN]: Missing sound for event: minecraft:item.goat_horn.play', '[Render thread/ERROR]: Failed to load texture', '[Render thread/INFO]: Sound engine started'].map((text) => ({ err: false, text })).slice(since),
  }),
  content_search: async ({ kind, query, loader, version, sort, offset }) => {
    const f = [[`project_type:${kind}`]];
    if (kind === 'mod' || kind === 'modpack') f.push((loader === 'vanilla' || kind === 'modpack' ? ['fabric', 'neoforge', 'forge', 'quilt'] : [loader]).map((l) => `categories:${l}`));
    if (version) f.push([`versions:${version}`]);
    return (await fetch(`https://api.modrinth.com/v2/search?query=${encodeURIComponent(query)}&facets=${encodeURIComponent(JSON.stringify(f))}&index=${sort}&limit=24&offset=${offset}`)).json();
  },
  content_install: async ({ project }) => (await wait(900), { installed: [`${project}.jar`, 'cloth-config.jar'], already_installed: false, loader: 'fabric', warnings: [] }),
  content_installed_ids: () => ['AANobbMI', 'P7dR8mSH', 'YL57xq9U'],
  content_list: ({ kind }) => (kind === 'mod' ? structuredClone(mods) : kind === 'shader' ? [{ file: 'Pegasus (v 0.8.1).zip', name: 'Pegasus (v 0.8.1)', version: '', description: '', icon: false, enabled: true, size: 14e6 }] : []),
  content_toggle: ({ file }) => {
    const m = mods.find((x) => x.file === file);
    m.enabled = !m.enabled;
    return (m.file = m.enabled ? file.replace('.disabled', '') : `${file}.disabled`);
  },
  content_remove: ({ file }) => {
    run.trash = mods.find((m) => m.file === file);
    mods = mods.filter((m) => m.file !== file);
    return 'token';
  },
  undo_remove: () => void (run.trash && mods.push(run.trash)),
  content_updates: async () => (await wait(600), [{ file: 'sodium-fabric-0.9.3.jar', version: '0.9.4' }]),
  content_update: async () => (await wait(900), { done: 1, held: [] }),
  content_follow: async ({ id }) => {
    setGame({ status: 'preparing', profileId: id, since: 0 });
    for (let d = 0; d <= 12; d++) {
      emit('progress', (progress = { phase: 'mods', done: d, total: 12, speed: 0 }));
      await wait(140);
    }
    setGame({ status: 'idle', profileId: '', since: 0 });
    return { changed: 10, kept: 1, off: ['Iris', 'Mod Menu'] };
  },
  modpack_install: async ({ name, biome }) => {
    setGame({ status: 'preparing', profileId: 'modpack', since: 0 });
    for (let d = 0; d < 10; d++) {
      emit('progress', (progress = { phase: 'download', done: d * 2e7, total: 2e8, speed: 3e7 }));
      await wait(200);
    }
    setGame({ status: 'idle', profileId: '', since: 0 });
    return run.create_profile({ draft: { name, biome, seed: 3, version: '1.21.4', loader: 'fabric', ramMb: 0 } });
  },
  world_list: () => [
    { folder: 'a', name: 'Nuovo mondo', mode: 0, hardcore: false, lastPlayed: now - DAY, version: '26.3', icon: false, size: 41e6, readable: true },
    { folder: 'b', name: 'Castello', mode: 1, hardcore: false, lastPlayed: now - 9 * DAY, version: '26.3', icon: false, size: 18e6, readable: true },
    { folder: 'c', name: 'Un cuore solo', mode: 0, hardcore: true, lastPlayed: now - 50 * DAY, version: '1.20.1', icon: false, size: 6e6 },
  ],
  world_remove: () => ['a', 'b'],
  world_zip: async () => (await wait(900), 'Nuovo mondo.zip'),
  world_offers: async () => (await wait(400), q.get('mondi') === '0' ? [] : [
    { from: 'minecraft', fromName: 'Minecraft ufficiale', folder: 'x', name: 'Il mio primo mondo', version: '1.21.4', lastPlayed: now - 3 * DAY },
    { from: 'minecraft', fromName: 'Minecraft ufficiale', folder: 'y', name: 'Server di prova', version: '27.1', lastPlayed: now - 40 * DAY },
    { from: 'i1', fromName: 'Survival con gli amici', folder: 'z', name: 'Base nel deserto', version: '1.21.4', lastPlayed: now - 5 * DAY },
  ]),
  world_bring: async () => void (await wait(900)),
  world_backup: async ({ before }) => (await wait(700), void (copies = [{ id: `n${Date.now()}`, time: Date.now(), why: before ? 'prima' : 'mano', size: 41e6 }, ...copies])),
  world_copies: () => copies,
  world_restore: async () => (await wait(500), 'token'),
  world_restore_undo: () => {},
  land_get: ({ id }) => structuredClone(lands[id] || null),
  land_save: ({ id, land }) => {
    lands[id] = structuredClone(land);
    const p = store.profiles.find((x) => x.id === id);
    p.land = land ? (p.land || 0) + 1 : 0;
    return { ...p };
  },
  land_cut: async ({ folder, size }) => (await fetch(`${SAMPLE}/cut-${folder}-${size}.json`)).json(),
  world_atlas: async () => (await fetch(`${SAMPLE}/atlas.json`)).json(),
  shot_list: () => ['26', '27', '28', '29', '30'].map((d, i) => ({ file: `2026-11-${d}_17.49.30.png`, time: now - i * DAY })),
  shot_remove: () => 'token',
  import_files: () => [],
  open_folder: () => {},
  skin_get: async ({ name }) => {
    const r = await fetch(`https://mc-heads.net/skin/${name}`);
    const b = await r.blob();
    return { url: await new Promise((ok) => { const f = new FileReader(); f.onload = () => ok(f.result); f.readAsDataURL(b); }), custom: name === 'ricky' };
  },
  skin_set: () => {},
  skin_remove: () => {},
  java_status: () => ({ managed: [8, 21, 25], system: [21] }),
  storage: async () => (await wait(400), { game: 1.7e9, java: 4.2e8, islands: 9.1e7, servers: 3.6e8, trash: 2.1e9, unused: [{ id: 'a1.0.11', size: 9e6 }, { id: 'b1.0', size: 11e6 }, { id: 'rd-132211', size: 5e6 }] }),
  remove_versions: () => 25e6,
  empty_trash: async () => (await wait(400), 2.1e9),
  update_check: () => (q.get('update') ? { version: '1.1.0', notes: '- Nuova isola vulcanica\n- Avvio più veloce\n- Corretti i server', auto: q.get('update') === 'auto' } : null),
  update_install: () => {},
  report_preview: ({ draft: d }) => ({ tipo: d.kind, messaggio: d.text, contatto: d.contact, versione: '1.0.0', ...(d.details ? { sistema: 'Windows 11 (26300), 16 GB', gioco: 'fabric 26.3', causa: d.cause, registro: d.log } : {}) }),
  report_send: async () => (await wait(500), q.get('rete') !== 'no'),
  last_fall: () => q.get('caduta'),
};

export async function invoke(cmd, args = {}) {
  if (!run[cmd]) throw new Error(`Comando sconosciuto: ${cmd}`);
  return run[cmd](args);
}
export const listen = async (name, fn) => void (handlers[name] ||= []).push(fn);
export const image = (kind, id, file, at) => {
  if (kind === 'tile') return `${SAMPLE}/tile-${at}.bin`;
  const n = [...String(file)].reduce((a, c) => a + c.charCodeAt(0), 0);
  return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 9"><rect width="16" height="9" fill="hsl(${200 + (n % 40)} 60% 70%)"/><rect y="6" width="16" height="3" fill="hsl(${90 + (n % 50)} 40% 45%)"/><rect x="${n % 9}" y="3" width="4" height="4" fill="hsl(${n % 60} 45% 50%)"/></svg>`)}`;
};
