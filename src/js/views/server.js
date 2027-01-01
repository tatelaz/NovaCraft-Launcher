// La schermata Server: accendere, invitare, vedere chi c'è.

import { invoke } from '../api.js';
import { scene, thumbInto } from '../scene.js';
import { activeServer, askInvite, closeOldDoors, entering, hasAddons, hasPlugins, hidePeople, isLive, joinRelay, passServer, relayOf, selectServer, servers, showPeople, softwareName, startServer, stopServer } from '../server.js';
import { progressText } from '../play.js';
import { emit, on, reloadStore, state } from '../state.js';
import { ago, button, bytes, duration, failed, fill, h, ico, toast } from '../ui/dom.js';
import { openFriends } from './friends.js';
import { editServer, newServer } from './serverform.js';
import { sheetOpen } from './sheet.js';

export function serverHome(page) {
  const hero = h('div.hero');
  const dock = h('nav.dock', { 'aria-label': 'I tuoi server' });
  page.append(h('section.home', hero, dock));
  let clock = 0;
  let live = null; // pezzi da aggiornare durante il download

  const current = () => activeServer();

  function draw() {
    clearInterval(clock);
    live = null;
    const s = current();
    if (!s) return drawEmpty();
    if (!sheetOpen()) scene.show(s); // nei pannelli comanda l'anteprima
    const title = h('h1.isle', { class: s.name.length > 8 ? 'long' : '' }, s.name);
    const what = h('span');
    const on_ = isLive(s) && servers.live.status === 'on';
    const base = `${softwareName(s)} ${s.version}`;
    const tick = () => (what.textContent = on_ ? `Acceso da ${duration((Date.now() - servers.live.since) / 1000)}, ${base}` : base);
    tick();
    if (on_) clock = setInterval(tick, 20000);
    fill(hero, title,
      h('p.meta', on_ && h('span.led'), what, button('Modifica', { icon: 'pencil', kind: 'quiet', onclick: () => editServer(s) })),
      h('div.actions', actions(s)),
      note(s),
      on_ ? invite(s) : null,
      tools(s));
    drawPeople();
  }

  function drawEmpty() {
    hidePeople();
    if (!sheetOpen()) scene.show({ biome: 'cherry', seed: 21 });
    fill(hero,
      h('h1.isle.long', 'Un server per voi'),
      h('p.what', { style: { 'margin-top': '20px', 'max-width': '420px' } }, 'Lo crei in un minuto, mandi un link agli amici e siete dentro. È gratis e non devi toccare il router: gira sul tuo computer.'),
      h('div.actions', h('button.play', { type: 'button', onclick: () => newServer() }, ico('plus', 3), h('span', 'Crea server')), button('Ho un invito', { icon: 'link', onclick: askInvite })));
  }

  function actions(s) {
    const { live: l } = servers;
    if (servers.live.status !== 'off' && !isLive(s)) {
      const other = servers.list.find((x) => x.id === l.id);
      return [h('button.play', { type: 'button', disabled: true }, ico('play', 3), h('span', 'Accendi')), h('p.what', `È già acceso ${other?.name || 'un altro server'}: uno alla volta, così il gioco resta fluido.`)];
    }
    const relay = relayOf(s);
    if (l.passing && isLive(s)) {
      return [h('div.playing.wait', h('strong', `Va da ${l.passing}`), h('span', l.status === 'on' ? 'Gli passo il mondo, si gioca ancora' : 'Un attimo e riprende da lui'))];
    }
    if (relay?.status === 'live' && !isLive(s)) {
      return [h('button.play', { type: 'button', onclick: () => joinRelay(s) }, ico('play', 3), h('span', 'Entra')), h('p.what', `Adesso lo tiene acceso ${relay.who}.`)];
    }
    switch (l.status) {
      case 'preparing': {
        const bar = h('div.fill');
        const pct = h('strong.pct');
        const text = h('p.what');
        live = { bar, pct, text };
        queueMicrotask(drawProgress);
        return [h('div.progress', { role: 'progressbar', 'aria-label': 'Preparazione del server' }, bar, pct), button('Annulla', { icon: 'close', onclick: stopServer }), text];
      }
      case 'starting':
        return [h('div.playing.wait', h('strong', 'Si accende…'), h('span', 'Prepara il mondo')), button('Annulla', { icon: 'close', onclick: stopServer }), button('Console', { icon: 'terminal', onclick: () => emit('go', 'server-console') })];
      case 'stopping':
        return [h('div.playing.wait', h('strong', 'Si spegne…'), h('span', !l.link ? 'Finisce di prepararsi, poi si ferma' : relay ? 'Salva il mondo e lo passa agli amici' : 'Salva il mondo'))];
      case 'on': {
        return [
          ...enterPart(s),
          button('Spegni', { icon: 'stop', onclick: stopServer }),
          relay?.near.length > 0 && button(`Passa a ${relay.near[0].name}`, { icon: 'right', title: relay.near[0].synced ? 'Ha già il mondo aggiornato' : 'Sta ancora ricevendo il mondo', onclick: () => passServer(s, relay.near[0]) }),
        ];
      }
      default:
        return [h('button.play', { type: 'button', onclick: () => startServer(s) }, ico('play', 3), h('span', 'Accendi'))];
    }
  }

  /** Dentro, per strada, oppure occupato a giocare da un'altra parte. */
  function enterPart(s) {
    const { game } = state;
    const box = (title, text, wait) => h('div.playing', { class: wait ? 'wait' : '' }, h('strong', title), text);
    if (servers.live.players.includes(state.settings.username)) return [box('Sei dentro', h('span', 'Buon divertimento'))];
    if (entering.id === s.id && game.status !== 'running') {
      const text = h('span', progressText());
      live = { game: text };
      return [box('Preparo il gioco', text, true), button('Annulla', { icon: 'close', onclick: () => invoke('cancel') })];
    }
    if (game.status === 'running' && (game.profileId === s.island || entering.id === s.id)) return [box('Minecraft è aperto', h('span', 'Se resti fuori, chiudilo e premi Entra'), true)];
    const play = h('button.play', { type: 'button', disabled: game.status !== 'idle', onclick: () => enter(s) }, ico('play', 3), h('span', 'Entra'));
    return [play, game.status !== 'idle' && h('p.what', { style: { order: 1 } }, game.status === 'running' ? 'Stai giocando su un’altra isola: chiudi Minecraft, poi entra da qui.' : 'Sto preparando un’altra isola: un attimo solo.')];
  }

  function note(s) {
    const l = servers.live;
    const relay = relayOf(s);
    if (relay?.status === 'pulling') return h('p.what', `Arriva il mondo aggiornato: ${bytes(relay.done)} di ${bytes(relay.total)}.`);
    if (relay && !isLive(s) && relay.status !== 'live') {
      const friends = s.relay.keepers.filter((k) => k.key !== servers.me).map((k) => k.name);
      const fresh = s.relay.fresh ? `La tua copia è di ${ago(s.relay.fresh)}. ` : '';
      return h('p.what', `${fresh}Lo può accendere anche ${new Intl.ListFormat('it', { type: 'disjunction' }).format(friends)}, con lo stesso link.`);
    }
    if (relay && l.status === 'on' && relay.near.length > 1) return h('p.what', { }, 'Possono prenderlo: ', ...relay.near.map((k, i) => [i ? ', ' : '', h('button.link', { type: 'button', onclick: () => passServer(s, k) }, k.name)]).flat());
    if (!isLive(s)) return s.lastOn ? null : h('p.what', 'La prima volta scarico tutto io: ci vuole circa un minuto.');
    if (l.status !== 'on') return null;
    if (Date.now() - l.lag < 60000) return h('p.what', 'Sta rallentando. Se continua, prova il preset “PC leggero”.');
    if (l.pregen >= 0) return h('p.what', `Preparo il terreno intorno alla partenza: ${l.pregen}%. Si può già giocare.`);
    return null;
  }

  function invite(s) {
    const l = servers.live;
    if (l.link === 'error') return h('div.invite', h('b', 'Gli amici per ora non possono entrare'), h('p', 'Non riesco a collegarmi a internet. Controlla la rete, poi spegni e riaccendi il server.'));
    const code = h('code', 'Preparo il link…');
    const copy = button('Copia link', { icon: 'copy', kind: 'go', disabled: true });
    if (l.link === 'ready') {
      invoke('server_link', { id: s.id }).then((link) => {
        code.textContent = link.replace('https://', '');
        copy.disabled = false;
        copy.onclick = () => navigator.clipboard.writeText(link).then(() => toast('Link copiato: mandalo a chi vuoi.'), failed('Link non copiato'));
      }, failed('Link non disponibile'));
    }
    return h('div.invite', h('b', 'Invita gli amici'), h('p', 'Chi apre il link entra con un clic: versione e mod arrivano da sole.'), h('div.line', code, copy));
  }

  const tools = (s) => h('div.tools-row',
    button('Preset', { icon: 'spark', kind: 'small', onclick: () => emit('go', 'server-preset') }),
    hasAddons(s) && button(hasPlugins(s) ? 'Plugin' : 'Mod', { icon: 'plus', kind: 'small', onclick: () => emit('go', 'server-mods') }),
    button(s.friends.length ? `Amici (${s.friends.filter((f) => f.allowed).length})` : 'Amici', { icon: 'link', kind: 'small', onclick: () => openFriends(s.id) }),
    button('Console', { icon: 'terminal', kind: 'small', onclick: () => emit('go', 'server-console') }));

  async function enter(s) {
    if (entering.id) return;
    entering.id = s.id;
    draw();
    try {
      const p = await invoke('server_enter', { id: s.id });
      await reloadStore();
      servers.list = servers.list.map((x) => (x.id === s.id ? { ...x, island: p.id } : x));
    } catch (e) {
      if (e !== 'annullato') failed('Non riesco a entrare')(e);
    }
    entering.id = '';
    emit('servers');
  }

  function drawProgress() {
    if (!live?.bar) return;
    const { phase, done, total } = servers.progress;
    const f = phase === 'download' && total ? Math.min(0.99, done / total) : phase === 'check' ? 0 : 1;
    live.bar.style.transform = `scaleX(${f})`;
    live.pct.textContent = phase === 'download' && total ? `${Math.round(f * 100)}%` : '…';
    live.text.textContent = phase === 'check' ? 'Controllo che ci sia tutto…' : phase === 'loader' ? `Installo ${softwareName(current())}: ci vuole un minuto, ma solo la prima volta.` : phase === 'finish' ? 'Metto a posto le aggiunte dei preset…' : `${bytes(done)} di ${bytes(total)}`;
    scene.setBuild(phase === 'download' && total ? f : null);
  }

  function drawPeople() {
    const s = current();
    const l = servers.live;
    const on_ = isLive(s) && l.status === 'on';
    if (!s) return;
    showPeople(on_, on_ ? l.players : [], on_ && l.players.includes(state.settings.username) ? state.settings.username : '');
    closeOldDoors();
  }

  function drawDock() {
    if (!servers.list.length) return void dock.replaceChildren();
    fill(dock,
      servers.list.map((s) => {
        const n = servers.live.players.length;
        const away = relayOf(s);
        const text = away?.status === 'live' && !isLive(s) ? `acceso da ${away.who}` : isLive(s) && servers.live.status === 'on' ? (n ? `acceso, ${n} dentro` : 'acceso') : isLive(s) ? 'un attimo…' : 'spento';
        return h('button.isle-card', { type: 'button', 'aria-pressed': String(s.id === current()?.id), onclick: () => selectServer(s.id).catch(failed('Server non selezionato')) },
          thumbInto(h('img', { alt: '', width: 124, height: 104 }), s.biome, s.seed), h('b', s.name), h('small', text));
      }),
      h('button.isle-card.new', { type: 'button', onclick: () => newServer() }, ico('plus', 4), h('b', 'Nuovo server'), h('small', 'pronto in un minuto')),
      h('button.isle-card.new', { type: 'button', onclick: askInvite }, ico('link', 3), h('b', 'Ho un invito'), h('small', 'entra da un amico')));
    dock.querySelector('[aria-pressed=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
  dock.addEventListener('wheel', (e) => {
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) dock.scrollLeft += e.deltaY;
  }, { passive: true });

  let key = '';
  const all = () => (draw(), drawDock());
  const off = [
    on('servers', all),
    on('sheet', draw),
    on('phase', drawDock),
    on('game', draw),
    on('server-progress', drawProgress),
    on('progress', () => live?.game && (live.game.textContent = progressText())),
    on('live', () => {
      // Si ridisegna tutto solo se è cambiato qualcosa che si vede qui.
      const l = servers.live;
      const now = JSON.stringify([l.status, l.id, l.link, l.pregen, l.lag > Date.now() - 60000, l.players, l.passing, servers.relays]);
      closeOldDoors();
      if (now === key) return;
      key = now;
      if (l.status !== 'preparing') scene.setBuild(null);
      all();
    }),
  ];
  all();
  return () => {
    clearInterval(clock);
    off.forEach((f) => f());
    scene.setBuild(null);
    hidePeople();
  };
}

