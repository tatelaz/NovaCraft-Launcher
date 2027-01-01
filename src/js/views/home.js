// La schermata principale: l'isola, il pulsante per giocare e le altre isole.

import { image, invoke } from '../api.js';
import { enterWorld, fraction, list, play, progressText, stopGame } from '../play.js';
import { isModded, loaderName } from '../loaders.js';
import { thumbInto } from '../scene.js';
import { openInvite } from '../server.js';
import { active, emit, islands, on, select, state } from '../state.js';
import { ago, button, duration, failed, fill, h, ico, plural } from '../ui/dom.js';
import { openBuild } from './build.js';
import { openIsland } from './island.js';

export function home(page) {
  const title = h('h1.isle');
  const meta = h('p.meta');
  const actions = h('div.actions');
  const played = h('p.played');
  const dock = h('nav.dock', { 'aria-label': 'Le tue isole' });
  page.append(h('section.home', h('div.hero', title, meta, actions, played), dock));

  let summary = null;
  let live = null; // pezzi da aggiornare durante il download senza ricostruire tutto
  let clock = 0;

  async function refreshSummary() {
    const { id } = active();
    try {
      const s = await invoke('profile_summary', { id });
      if (id !== active().id) return;
      summary = s;
      drawHero();
    } catch (e) {
      console.error(e);
    }
  }

  function drawHero() {
    const p = active();
    title.textContent = p.name;
    title.classList.toggle('long', p.name.length > 14);
    const bits = [`Minecraft ${p.version || '…'}`];
    if (isModded(p)) bits.push(loaderName(p.loader), summary?.mods && plural(summary.mods, 'mod', 'mod'));
    if (p.invite) bits.push('sul server di un amico');
    fill(meta, h('span', bits.filter(Boolean).join(', ')), button('Modifica', { icon: 'pencil', kind: 'quiet', onclick: () => openIsland(p) }), button('Costruisci', { icon: 'hammer', kind: 'quiet', title: 'Costruisci sulla tua isola', onclick: () => openBuild(p).catch(failed('Non riesco ad aprire l’isola')) }));
    const time = duration(p.playSecs);
    played.textContent = p.lastPlayed ? `${time[0].toUpperCase()}${time.slice(1)} di gioco, l’ultima volta ${ago(p.lastPlayed)}` : 'Non ci hai ancora giocato';
    drawActions();
  }

  function drawActions() {
    const p = active();
    const { game } = state;
    live = null;
    clearInterval(clock);

    // Il gioco è caduto: lo sto aggiustando da solo, e lo dico.
    const fixes = game.profileId === p.id && game.fixes?.length ? h('p.what', `Finora ${list(game.fixes)}.`) : null;
    if (game.status === 'mending' && game.profileId === p.id) {
      return fill(actions,
        h('div.playing.wait', h('strong', 'Lo aggiusto io'), h('span', 'Minecraft si è chiuso: cerco il motivo')),
        button('Annulla', { icon: 'close', onclick: () => invoke('cancel') }),
        fixes);
    }
    const pack = game.profileId === 'modpack'; // sta nascendo un'isola nuova
    if (game.status === 'preparing' && (pack || game.profileId === p.id)) {
      const bar = h('div.fill');
      const pct = h('strong.pct');
      const text = h('p.what');
      live = { bar, pct, text };
      fill(actions,
        h('div.progress', { role: 'progressbar', 'aria-label': 'Preparazione del gioco' }, bar, pct),
        button('Annulla', { icon: 'close', onclick: () => invoke('cancel') }),
        pack && h('p.what', 'Preparo la nuova isola col modpack.'),
        text,
        fixes);
      return drawProgress();
    }
    if (game.status === 'running' && game.profileId === p.id) {
      const time = h('span.sub');
      const tick = () => (time.textContent = `da ${duration((Date.now() - game.since) / 1000)}`);
      tick();
      clock = setInterval(tick, 20000);
      return fill(actions,
        h('div.playing', h('strong', 'Stai giocando'), time),
        button('Console', { icon: 'terminal', onclick: () => emit('go', 'console') }),
        button('Chiudi il gioco', { icon: 'stop', onclick: stopGame }),
        fixes);
    }
    if (game.status !== 'idle') {
      return fill(actions,
        h('button.play', { type: 'button', disabled: true }, ico('play', 3), h('span', 'Gioca')),
        h('p.what', game.status === 'running' ? 'Minecraft è già aperto su un’altra isola.' : 'Sto preparando un’altra isola: un attimo solo.'));
    }

    if (p.invite) {
      // Un'isola nata per il server di un amico: si entra lì, non in un mondo.
      return fill(actions,
        h('button.play', { type: 'button', onclick: () => openInvite(p.invite, true) }, ico('play', 3), h('span', 'Entra')),
        button('Gioca da solo', { icon: 'play', onclick: () => play() }));
    }
    if (!p.version) {
      // La primissima volta, senza internet: dire perché non si può partire.
      return fill(actions,
        h('button.play', { type: 'button', disabled: true }, ico('play', 3), h('span', 'Gioca')),
        button('Riprova', { icon: 'refresh', onclick: () => emit('retry-versions') }),
        h('p.what', navigator.onLine ? 'Chiedo a Mojang qual è l’ultima versione di Minecraft…' : 'La prima volta serve internet, per scaricare Minecraft. Appena torna parto da solo.'));
    }
    const label = !summary || summary.installed ? 'Gioca' : 'Installa e gioca';
    const world = summary?.installed && summary.world;
    fill(actions,
      h('button.play', { type: 'button', onclick: () => play() }, ico('play', 3), h('span', label)),
      world && h('button.resume', { type: 'button', onclick: () => enterWorld(world), title: `Apri Minecraft direttamente in “${world.name}”` },
        world.icon ? h('img', { src: image('world', p.id, world.folder), alt: '' }) : thumbInto(h('img', { alt: '' }), p.biome, p.seed, p),
        h('span', h('small', 'Continua'), h('b', world.name))));
  }

  function drawProgress() {
    if (!live) return;
    const f = fraction();
    live.bar.style.transform = `scaleX(${f})`;
    live.pct.textContent = ['check', 'loader'].includes(state.progress.phase) ? '…' : `${Math.round(f * 100)}%`;
    live.text.textContent = progressText();
    actions.firstChild.setAttribute('aria-valuenow', Math.round(f * 100));
  }

  function drawDock() {
    fill(dock,
      islands().map((p) =>
        h('button.isle-card', { type: 'button', 'aria-pressed': String(p.id === state.active), onclick: () => select(p.id).catch(failed('Isola non selezionata')) },
          thumbInto(h('img', { alt: '', width: 124, height: 104 }), p.biome, p.seed, p),
          h('b', p.name),
          h('small', p.invite ? 'server di un amico' : `${p.version || 'da scegliere'}${isModded(p) ? `, ${loaderName(p.loader)}` : ''}`))),
      h('button.isle-card.new', { type: 'button', onclick: () => openIsland(null) }, ico('plus', 4), h('b', 'Nuova isola'), h('small', 'o un modpack')));
    dock.querySelector('[aria-pressed=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  // La rotella del mouse scorre le isole di lato.
  dock.addEventListener('wheel', (e) => {
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) dock.scrollLeft += e.deltaY;
  }, { passive: true });

  const off = [
    on('active', () => {
      summary = null;
      drawHero();
      for (const [i, c] of [...dock.children].entries()) if (islands()[i]) c.setAttribute('aria-pressed', String(islands()[i].id === state.active));
      refreshSummary();
    }),
    on('profiles', drawDock),
    on('phase', drawDock),
    on('game', drawActions),
    on('progress', drawProgress),
    on('installed', refreshSummary),
  ];
  drawHero();
  drawDock();
  refreshSummary();
  return () => {
    clearInterval(clock);
    off.forEach((f) => f());
  };
}
