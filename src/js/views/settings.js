// Impostazioni e console di gioco.

import { invoke } from '../api.js';
import { emit, reloadStore, saveSettings, state } from '../state.js';
import { checkUpdate } from '../update.js';
import { openFeedback } from './feedback.js';
import { ago, button, bytes, confirm, dialog, failed, fill, h, plural, segmented, toast, toggle } from '../ui/dom.js';

const row = (title, text, control) => h('div.set', h('div', h('b', title), text && h('p', text)), control);

export function settings(page) {
  const s = state.settings;
  const change = (patch) => saveSettings(patch).catch((e) => {
    failed('Impostazione non salvata')(e);
    emit('go', 'settings'); // gli interruttori tornano a dire il vero
  });

  const space = h('div.space-box', h('p.wait', 'Misuro lo spazio…'));
  const java = h('span.value', '…');
  const open = (folder) => () => invoke('open_folder', { id: null, folder }).catch(failed('Cartella non aperta'));

  page.append(h('section.view', h('header.head', h('h1', 'Impostazioni')), h('div.scroll', h('div.settings',
    h('section.panel', h('h2', 'Aspetto'),
      row('Cielo', 'In automatico segue l’ora vera: di notte si accendono le lanterne.', segmented([['auto', 'Automatico'], ['dawn', 'Alba'], ['day', 'Giorno'], ['sunset', 'Tramonto'], ['night', 'Notte']], s.sky, (sky) => change({ sky }), 'Cielo')),
      row('Isola animata', 'Spegnila per consumare il minimo possibile. In ogni caso si ferma da sola quando non la guardi.', toggle(s.motion, (motion) => change({ motion }), 'Isola animata'))),
    h('section.panel', h('h2', 'Mentre giochi'),
      row('Lascia tutta la memoria al gioco', 'Quando Minecraft si apre questa finestra sparisce, e torna da sola quando lo chiudi.', toggle(s.freeOnPlay, (freeOnPlay) => change({ freeOnPlay }), 'Lascia tutta la memoria al gioco')),
      row('Se il gioco non parte, aggiustalo', 'Cerco io la mod che manca o quella che dà problemi, sistemo e riprovo finché va. Se non ci riesco rimetto tutto com’era.', toggle(s.autoFix, (autoFix) => change({ autoFix }), 'Se il gioco non parte, aggiustalo')),
      row('Impostazioni uguali su ogni isola', 'Lingua, comandi, volume e visuale: li cambi una volta in gioco e valgono ovunque.', toggle(s.sameOptions, (sameOptions) => change({ sameOptions }), 'Impostazioni uguali su ogni isola')),
      row('Copie automatiche dei mondi', 'Una dopo ogni partita. Salvo solo ciò che è cambiato, quindi occupano poco. Le trovi in Mondi.', toggle(s.autoCopies, (autoCopies) => change({ autoCopies }), 'Copie automatiche dei mondi')),
      row('Console', 'Quello che scrive Minecraft mentre gira: serve solo se qualcosa non va.', button('Apri console', { icon: 'terminal', onclick: () => emit('go', 'console') }))),
    h('section.panel', h('h2', 'Aiutaci a migliorare'),
      row('Qualcosa non va, o hai un’idea?', 'Scrivila qui: arriva a chi fa NovaCraft, senza account.', button('Scrivici', { icon: 'pencil', kind: 'go', onclick: () => openFeedback() })),
      row('Segnala i crash da solo', 'Se il gioco si chiude male, manda versioni, mod ed errore. Mai nomi, chat o inviti.', toggle(s.autoReport, (autoReport) => change({ autoReport }), 'Segnala i crash da solo'))),
    h('section.panel', h('h2', 'Spazio sul disco'), space),
    h('section.panel', h('h2', 'Informazioni'),
      row('Cartella di NovaCraft', state.dataDir, button('Apri', { icon: 'folder', onclick: open('') })),
      row('Java', 'Il programma che fa girare Minecraft: quello giusto si scarica da solo.', java),
      row('Aggiornamenti automatici', `Hai la ${state.version}. Quando ne esce una nuova, il launcher si aggiorna da solo in pochi secondi.`, h('div.row', button('Cerca ora', { icon: 'refresh', onclick: () => checkUpdate({ loud: true }) }), toggle(s.autoUpdate, (autoUpdate) => change({ autoUpdate }), 'Aggiornamenti automatici'))))))));

  invoke('java_status').then(({ managed, system }) => {
    const all = [...new Set([...managed, ...system])].sort((a, b) => a - b);
    java.textContent = all.length ? all.join(', ') : 'Nessuno, per ora';
  }, () => (java.textContent = ''));

  async function measure() {
    try {
      const [r, lost] = await Promise.all([invoke('storage'), invoke('lost_islands')]);
      const heavy = lost.reduce((t, l) => t + l.size, 0);
      const parts = [['Minecraft', r.game, 'a'], ['Java', r.java, 'b'], ['Mondi, mod e foto', r.islands, 'c'], ...(r.servers ? [['Server', r.servers, 'd']] : [])];
      const total = parts.reduce((t, p) => t + p[1], 0) || 1;
      const waste = r.unused.reduce((t, v) => t + v.size, 0);
      fill(space,
        h('div.meter', parts.map(([, n, c]) => h(`span.${c}`, { style: { 'flex-grow': n / total } }))),
        h('ul.legend', parts.map(([name, n, c]) => h('li', h(`i.${c}`), name, h('b', bytes(n))))),
        r.unused.length > 0 && row(`${plural(r.unused.length, 'versione che non usi', 'versioni che non usi')}`, 'Nessuna isola le usa. Se un giorno ti servono, si riscaricano.', button(`Libera ${bytes(waste)}`, { icon: 'trash', onclick: () => clean(r.unused, waste) })),
        lost.length > 0 && row(plural(lost.length, 'isola tolta', 'isole tolte'), `Non sono più nell’elenco, ma i loro file ci sono ancora: ${bytes(heavy)}. Puoi rimetterle o liberare lo spazio.`, button('Guarda', { icon: 'folder', onclick: () => openLost(lost, measure) })),
        r.trash > 1e6 && row('Cestino', `${bytes(r.trash)} di cose eliminate. Si svuota da solo dopo 30 giorni.`, button('Svuota', { icon: 'trash', onclick: () => empty(r.trash) })));
    } catch (e) {
      fill(space, h('p.empty', 'Non riesco a misurare lo spazio.'));
      console.error(e);
    }
  }
  async function empty(size) {
    if (!(await confirm('Svuotare il cestino?', `Cancello per sempre ${bytes(size)} di mod, mondi e foto eliminati. Dopo non si possono più recuperare.`, 'Svuota cestino', { danger: true }))) return;
    await invoke('empty_trash').then((freed) => toast(`Liberati ${bytes(freed)}.`), failed('Cestino non svuotato'));
    measure();
  }
  async function clean(unused, waste) {
    const ok = await confirm(`Liberare ${bytes(waste)}?`, `Elimino i file di gioco di: ${unused.map((v) => v.id).join(', ')}. Mondi, mod e foto non si toccano.`, 'Elimina versioni', { danger: true });
    if (!ok) return;
    try {
      const freed = await invoke('remove_versions', { ids: unused.map((v) => v.id) });
      toast(`Liberati ${bytes(freed)}.`);
      measure();
    } catch (e) {
      failed('Pulizia non riuscita')(e);
    }
  }
  measure();
}

/** Le isole tolte dall'elenco: rimetterle, o liberare lo spazio. */
function openLost(lost, changed) {
  const list = h('div.copies');
  const draw = () => fill(list, lost.length ? lost.map((l) => {
    const p = l.profile;
    const facts = [p.version && `Minecraft ${p.version}`, l.worlds > 0 && plural(l.worlds, 'mondo', 'mondi'), bytes(l.size), l.when > 0 && `tolta ${ago(l.when)}`];
    return h('div.copy', h('div', h('b', p.name), h('small', facts.filter(Boolean).join(', '))),
      h('div.row',
        button('Rimetti', { icon: 'undo', kind: 'small', onclick: () => back(l) }),
        button('', { icon: 'trash', kind: 'bare', title: `Elimina i file di ${p.name}`, onclick: () => drop(l) })));
  }) : h('p.empty', 'Non ce ne sono più.'));
  const gone = (l) => {
    lost = lost.filter((x) => x !== l);
    draw();
    changed();
  };
  async function back(l) {
    try {
      const p = await invoke('restore_profile', { id: l.profile.id });
      await reloadStore();
      gone(l);
      toast(`${p.name} è di nuovo fra le tue isole.`);
    } catch (e) {
      failed('Isola non rimessa')(e);
    }
  }
  async function drop(l) {
    const { name } = l.profile;
    if (!(await confirm(`Eliminare i file di ${name}?`, `${l.worlds ? `Dentro ${l.worlds === 1 ? 'c’è un mondo' : `ci sono ${l.worlds} mondi`}. ` : ''}Vanno nel cestino di NovaCraft: hai 30 giorni per ripensarci, poi lo spazio si libera da solo.`, 'Elimina', { danger: true }))) return;
    try {
      const token = await invoke('forget_island', { id: l.profile.id });
      gone(l);
      toast(`File di ${name} nel cestino.`, { time: 15000, action: { label: 'Annulla', run: () => invoke('undo_remove', { token }).then(changed).catch(failed('Non riesco ad annullare')) } });
    } catch (e) {
      failed('Non eliminata')(e);
    }
  }
  draw();
  const close = dialog('Isole tolte', list, [button('Chiudi', { kind: 'go', onclick: () => close() })]);
}

/** La console del gioco, oppure (con `server`) quella del server, dove si può anche scrivere. */
export function gameConsole(page, server = false) {
  const out = h('div.console', { tabIndex: 0, role: 'log', 'aria-label': server ? 'Console del server' : 'Console di Minecraft' });
  let onlyBad = false;
  let next = 0;
  let timer = 0;
  let alive = true;
  const bad = (l) => l.err || /\/(ERROR|FATAL)\]|Exception|^\s+at /.test(l.text);
  const warn = (l) => /\/WARN\]/.test(l.text);

  page.append(h('section.view', h('header.head',
    button('', { icon: 'back', title: server ? 'Torna al server' : 'Torna alle impostazioni', onclick: () => emit('go', server ? 'server' : 'settings') }),
    h('h1', 'Console'),
    h('div.tools',
      segmented([['all', 'Tutto'], ['bad', 'Solo errori']], 'all', (v) => { onlyBad = v === 'bad'; out.classList.toggle('only-bad', onlyBad); out.scrollTop = out.scrollHeight; }, 'Righe da mostrare'),
      button('Copia', { icon: 'copy', onclick: () => navigator.clipboard.writeText(out.innerText).then(() => toast('Console copiata'), failed('Non copiata')) }))), out, server && commandLine()));

  function commandLine() {
    const past = [];
    let at = 0;
    const input = h('input', { type: 'text', placeholder: 'Scrivi un comando, per esempio: time set day', 'aria-label': 'Comando per il server', spellcheck: false, autocomplete: 'off' });
    const run = async () => {
      const text = input.value.trim();
      if (!text) return;
      try {
        await invoke('server_command', { text });
        past.push(text);
        at = past.length;
        input.value = '';
        out.scrollTop = out.scrollHeight;
      } catch (e) {
        failed('Comando non inviato')(e);
      }
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') run();
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        e.preventDefault();
        at = Math.max(0, Math.min(past.length, at + (e.key === 'ArrowUp' ? -1 : 1)));
        input.value = past[at] || '';
      }
    });
    return h('div.command', input, button('Invia', { kind: 'go', onclick: run }));
  }

  async function pull() {
    try {
      const r = await invoke(server ? 'server_log' : 'game_log', { since: next });
      if (!alive) return;
      if (r.next < next) out.replaceChildren(); // è partita una partita nuova
      next = r.next;
      if (r.lines.length) {
        const follow = out.scrollHeight - out.scrollTop - out.clientHeight < 40;
        out.append(...r.lines.map((l) => h('p', { class: bad(l) ? 'bad' : warn(l) ? 'warn' : '' }, l.text)));
        while (out.childElementCount > 4000) out.firstElementChild.remove();
        if (follow) out.scrollTop = out.scrollHeight;
      }
      if (!out.childElementCount) out.append(h('p.empty', server ? 'Accendi il server e qui vedrai cosa sta facendo.' : 'Avvia Minecraft e qui vedrai cosa sta facendo.'));
      else if (r.lines.length) out.querySelector('.empty')?.remove();
    } catch (e) {
      console.error(e);
    }
    if (alive) timer = setTimeout(pull, 700);
  }
  pull();
  return () => {
    alive = false;
    clearTimeout(timer);
  };
}
