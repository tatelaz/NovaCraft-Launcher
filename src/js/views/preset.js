// I preset di un server: interruttori spiegati in parole semplici.

import { invoke } from '../api.js';
import { thumbInto } from '../scene.js';
import { activeServer, isLive, reloadServers, servers, softwareName, updateServer } from '../server.js';
import { emit, on } from '../state.js';
import { ago, button, bytes, confirm, failed, fill, h, ico, segmented, toast, toggle } from '../ui/dom.js';

const BASE = { approve: true, undo: true, noCheats: false, smooth: true, pregen: true, autoStop: true, skins: true, backups: true };
const KITS = [
  { icon: 'spark', name: 'Tra amici', text: 'Tranquillo e protetto. Va bene quasi sempre.', options: { ...BASE, homes: true }, rules: { difficulty: 'normal', view: 10 } },
  { icon: 'bolt', name: 'PC leggero', text: 'Si vede meno lontano, ma gira bene anche mentre giochi tu.', options: { ...BASE, homes: true, voice: false }, rules: { difficulty: 'normal', view: 6 } },
  { icon: 'compass', name: 'Avventura dura', text: 'Difficile, niente teletrasporti e niente trucchi.', options: { ...BASE, homes: false, noCheats: true }, rules: { difficulty: 'hard', view: 10 } },
];
const GROUPS = [
  ['Sicurezza', [
    ['approve', 'Entra solo chi dico io', 'La prima volta ti chiedo il permesso. Dopo, nessuno può usare il nome di un altro.'],
    ['undo', 'Annulla i danni', 'Tiene un registro: se qualcuno rompe tutto, si torna indietro.'],
    ['noCheats', 'Contro chi bara', 'Blocca volo e velocità truccati.'],
  ]],
  ['Contro il lag', [
    ['smooth', 'Regolazioni anti-lag', 'Impostazioni e aggiunte che alleggeriscono il server.'],
    ['pregen', 'Terreno già pronto', 'Lo prepara prima, così esplorando non scatta.'],
    ['autoStop', 'Si spegne da solo', 'Dopo 15 minuti senza nessuno.'],
  ]],
  ['Comodità', [
    ['homes', 'Case e teletrasporti', 'I comandi /home, /sethome e /tpa.'],
    ['skins', 'Skin degli amici', 'Si vedono quelle vere, non Steve e Alex.'],
    ['voice', 'Chat vocale', 'Senti chi ti sta vicino. NovaCraft la installa anche agli amici sui server con le mod.'],
  ]],
];

export function serverPreset(page) {
  const s = activeServer();
  if (!s) return void emit('go', 'server');
  const body = h('div.scroll');
  page.append(h('section.view.look',
    h('header.head', button('', { icon: 'back', title: 'Torna al server', onclick: () => emit('go', 'server') }), h('h1', 'Preset'), h('div.chip.still', thumbInto(h('img', { alt: '' }), s.biome, s.seed), h('b', s.name))),
    body));

  const can = (key) => (servers.options[activeServer().software] || []).includes(key);
  async function change(patch) {
    try {
      await updateServer(s.id, patch);
      if (isLive(activeServer())) later();
    } catch (e) {
      failed('Modifica non salvata')(e);
      draw();
    }
  }
  let told = false;
  const later = () => {
    if (!told) toast('Salvato: vale dalla prossima accensione.');
    told = true;
  };
  const uses = (kit, x) => Object.entries(kit.options).every(([k, v]) => !can(k) || x.options[k] === v) && Object.entries(kit.rules).every(([k, v]) => x.rules[k] === v);

  function draw() {
    const x = activeServer();
    if (!x) return;
    const row = ([key, name, text]) => h('div.set', { class: can(key) ? '' : 'cannot' }, h('div', h('b', name), h('p', can(key) ? text : `Con ${softwareName(x)} non si può.`)), can(key) && toggle(x.options[key], (v) => change({ options: { [key]: v } }).then(marks), name));
    const kits = h('div.kits', KITS.map((k) => h('button.kit', { type: 'button', onclick: () => change({ options: k.options, rules: k.rules }).then(draw) }, ico(k.icon, 4), h('div', h('h2', k.name), h('p', k.text)))));
    const marks = () => [...kits.children].forEach((el, i) => {
      const on_ = uses(KITS[i], activeServer());
      el.classList.toggle('on', on_);
      el.setAttribute('aria-pressed', String(on_));
    });
    marks();
    const range = (key, min, max, text) => {
      const out = h('output', text(x.rules[key]));
      const input = h('input', { type: 'range', min, max, value: x.rules[key], 'aria-label': out.textContent });
      const paint = () => {
        out.textContent = text(+input.value);
        input.style.setProperty('--at', `${((input.value - min) / (max - min)) * 100}%`);
      };
      paint();
      input.addEventListener('input', paint);
      input.addEventListener('change', () => change({ rules: { [key]: +input.value } }).then(marks));
      return h('div.set.tall', h('div.row.between', h('b', key === 'view' ? 'Quanto lontano si vede' : 'Posti'), out), input);
    };
    const copies = h('div');
    fill(body, kits, h('div.cols',
      GROUPS.map(([title, rows]) => h('section.panel', h('h2', title), rows.map(row))),
      h('section.panel', h('h2', 'Regole del mondo'),
        h('div.set.tall', h('b', 'Modalità'), segmented([['survival', 'Sopravvivenza'], ['creative', 'Creativa'], ['adventure', 'Avventura']], x.rules.mode, (mode) => change({ rules: { mode } }), 'Modalità')),
        h('div.set.tall', h('b', 'Difficoltà'), segmented([['peaceful', 'Pacifica'], ['easy', 'Facile'], ['normal', 'Normale'], ['hard', 'Difficile']], x.rules.difficulty, (difficulty) => change({ rules: { difficulty } }).then(marks), 'Difficoltà')),
        h('div.set', h('div', h('b', 'Ci si può colpire'), h('p', 'I giocatori possono farsi male fra loro.')), toggle(x.rules.pvp, (pvp) => change({ rules: { pvp } }), 'Ci si può colpire')),
        range('view', 4, 20, (v) => `${v * 16} blocchi`),
        range('maxPlayers', 2, 40, (v) => `${v} giocatori`)),
      h('section.panel', h('h2', 'Copie del mondo'), row(['backups', 'Una ogni giorno', 'Quando il server si spegne, e se resta acceso a lungo. Tiene le ultime 7.']), copies)));
    drawCopies(copies);
  }

  async function drawCopies(el) {
    const x = activeServer();
    const list = await invoke('server_backups', { id: x.id }).catch(() => []);
    const now = button('Fai una copia adesso', { icon: 'copy', kind: 'small', onclick: async () => {
      now.disabled = true;
      now.lastChild.textContent = 'Copio…';
      await invoke('server_backup', { id: x.id }).then(() => toast('Copia del mondo fatta.'), failed('Copia non riuscita'));
      drawCopies(el);
    } });
    fill(el,
      list.map((b) => h('div.set', h('div', h('b', `${ago(b.time)}, ${new Date(b.time).toLocaleTimeString('it-IT', { hour: '2-digit', minute: '2-digit' })}`), h('p', bytes(b.size))),
        button('Torna qui', { icon: 'refresh', kind: 'small', disabled: isLive(x), title: isLive(x) ? 'Prima spegni il server' : undefined, onclick: async () => {
          if (!(await confirm('Tornare a questa copia?', 'Il mondo di adesso finisce nel cestino di NovaCraft e resta lì 30 giorni.', 'Torna a questa copia'))) return;
          await invoke('server_restore_backup', { id: x.id, file: b.file }).then(() => toast('Fatto: il mondo è tornato com’era.'), failed('Non riesco a tornare indietro'));
          reloadServers();
        } }))),
      h('div.set', now));
  }

  draw();
  let was = isLive(s);
  const off = on('live', () => {
    if (isLive(activeServer()) !== was) {
      was = !was;
      draw();
    }
  });
  return off;
}
