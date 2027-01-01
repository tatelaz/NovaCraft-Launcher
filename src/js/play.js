// Giocare: avvio, avanzamento e cosa è successo quando il gioco si chiude.

import { invoke, isMac, listen, openWeb } from './api.js';
import { loaderName } from './loaders.js';
import { scene } from './scene.js';
import { active, emit, profileOf, reloadStore, state } from './state.js';
import { button, bytes, confirm, dialog, duration, explain, failed, h, plural, toast } from './ui/dom.js';
import { crashBox } from './views/feedback.js';

export async function startListening() {
  await listen('game', (game) => {
    state.game = game;
    if (game.status !== 'preparing') state.progress = { phase: 'check', done: 0, total: 0, speed: 0 };
    syncScene();
    emit('game');
  });
  await listen('progress', (p) => {
    // La barra non torna mai indietro, nemmeno quando si aggiunge Java al conto.
    const before = fraction();
    state.progress = p;
    state.floor = p.phase === 'check' ? 0 : Math.max(before, 0);
    syncScene();
    emit('progress');
  });
  await listen('exited', async () => {
    const exit = await invoke('take_exit');
    if (exit) {
      report(exit);
      emit('played', exit.profileId);
    }
    reloadStore().catch(console.error);
  });
}

/** Quanto manca, da 0 a 1. */
export function fraction() {
  const { phase, done, total } = state.progress;
  if (phase === 'mods') return total ? done / total : 0;
  if (phase === 'finish' || phase === 'loader') return 1;
  if (!total) return 0;
  return Math.max(state.floor || 0, Math.min(0.99, done / total));
}

/** L'isola si costruisce insieme al download, e si ferma tutto mentre si gioca. */
export function syncScene() {
  const { game } = state;
  scene.setQuiet(game.status === 'running');
  const downloading = game.status === 'preparing' && game.profileId === state.active && ['download', 'java'].includes(state.progress.phase);
  scene.setBuild(downloading ? fraction() : null);
}

/** Una riga che dice cosa sta succedendo. */
export function progressText() {
  const { phase, done, total, speed } = state.progress;
  if (phase === 'check') return 'Controllo che ci sia tutto…';
  if (phase === 'loader') return `Installo ${loaderName(state.profiles.find((p) => p.id === state.game.profileId)?.loader)}: ci vuole un attimo, ma solo la prima volta.`;
  if (phase === 'finish') return 'Ultimi ritocchi…';
  if (phase === 'mods') return `Porto le mod alla ${profileOf(state.game.profileId)?.version}: ${done} di ${total}.`;
  const parts = [`${bytes(done)} di ${bytes(total)}`];
  if (speed > 50000) {
    parts.push(`${bytes(speed)} al secondo`);
    const left = (total - done) / speed;
    if (left > 3) parts.push(left < 90 ? `ancora ${Math.ceil(left / 5) * 5} secondi` : `ancora ${Math.ceil(left / 60)} minuti`);
  }
  return parts.join(', ');
}

export async function play(world) {
  if (state.game.status !== 'idle') return;
  scene.hop();
  try {
    await invoke('play', { id: state.active, world: world || null });
    emit('installed');
  } catch (e) {
    if (e === 'annullato') return void toast('Download annullato. Quello che era già arrivato resta: la prossima volta riparto da lì.');
    failed('Non riesco ad avviare il gioco')(e);
  }
}

/**
 * Entra in un mondo. Se è di un'altra versione, aprirlo lo convertirebbe per
 * sempre: prima si avvisa e se ne fa una copia.
 */
export async function enterWorld(world) {
  const p = active();
  if (world.version !== p.version) {
    const from = world.version ? `della ${world.version}` : 'di una versione molto vecchia';
    const ok = await confirm(
      'Questo mondo è di un’altra versione',
      `${world.name} è ${from}, mentre ${p.name} usa la ${p.version}. Aprendolo Minecraft lo converte e non si torna indietro, quindi prima ne faccio una copia di sicurezza.`,
      'Copia e gioca'
    );
    if (!ok) return;
    try {
      await invoke('world_backup', { id: p.id, folder: world.folder, before: true });
    } catch (e) {
      // Senza copia non si rischia.
      return void failed('Copia non riuscita, quindi non ho aperto il mondo')(e);
    }
  }
  emit('go', 'home');
  await play(world.folder);
}

const CAUSES = {
  memory: ['È finita la memoria', 'Minecraft ha usato tutta la memoria che gli era stata data. Aumentala nelle opzioni dell’isola, oppure togli qualche mod.'],
  'missing-mod': ['Manca una mod', 'Una delle mod ne vuole un’altra che non c’è, o una versione diversa.'],
  'wrong-version': ['Due mod vogliono versioni diverse', 'Elimina la prima delle due e aggiungila di nuovo da Mod: NovaCraft sceglie una versione che va d’accordo con le altre.'],
  'bad-mods': ['Due mod non vanno d’accordo', 'Una mod non funziona con questa versione di Minecraft o con le altre. Prova a spegnere l’ultima che hai aggiunto.'],
  frozen: ['Il gioco si è bloccato', 'Minecraft ha smesso di rispondere e Windows lo ha chiuso. Capita quando il computer è sotto sforzo: se succede ancora, dai più memoria a quest’isola o togli gli shader.'],
  graphics: ['Mancano i driver video', 'Minecraft non riesce a usare la scheda video di questo computer. Vanno installati i suoi driver: dal sito di chi la produce (Intel, AMD o NVIDIA), oppure da Windows Update, fra gli aggiornamenti facoltativi. Poi riavvia il PC.'],
};

/** "ho fatto questo, ho fatto quello e ho fatto quell'altro" */
export const list = (items) => new Intl.ListFormat('it').format(items);

/** Racconta com'è andata la partita. */
export function report(exit) {
  const name = state.profiles.find((p) => p.id === exit.profileId)?.name || 'questa isola';
  if (!exit.crashed && exit.fixes?.length) {
    // Lo si racconta adesso: mentre partiva, questa finestra non c'era.
    toast(`${name} non partiva, e l’ho aggiustata: ${list(exit.fixes)}.`, { time: 25000 });
  }
  if (!exit.crashed) {
    if (exit.secs < 60 && !exit.newShots) return;
    const shots = exit.newShots ? ` Hai scattato ${plural(exit.newShots, 'foto', 'foto')}.` : '';
    toast(`Bentornato! Hai giocato ${duration(exit.secs)} su ${name}.${shots}`, {
      time: 10000,
      action: exit.newShots ? { label: 'Guarda', run: () => emit('go', 'photos') } : undefined,
    });
    scene.greet();
    return;
  }

  const [title, text] = CAUSES[exit.cause] || [
    exit.secs < 20 ? 'Il gioco non è partito' : 'Minecraft si è chiuso all’improvviso',
    'Non riconosco la causa. Se è successo dopo aver aggiunto una mod, prova a spegnerla; altrimenti prova Ripara nelle opzioni dell’isola.',
  ];
  let close;
  const go = (where) => () => {
    close();
    emit('go', where);
  };
  close = dialog(
    title,
    h('div.stack',
      h('p', text),
      exit.offline && h('p', h('b', 'Senza internet non posso aggiustarlo da solo.'), ' Ricollegati e premi di nuovo Gioca: ci penso io.'),
      exit.fixes?.length > 0 && h('p', `Ho provato ad aggiustarlo da solo (${list(exit.fixes)}), ma non è bastato: ho rimesso tutto com’era.`),
      exit.detail && h('p.quote', exit.detail),
      crashBox(exit),
      exit.log && h('details', h('summary', 'Dettagli tecnici'), h('pre.log', exit.log))),
    [
      button('Copia dettagli', { onclick: () => navigator.clipboard.writeText(`${exit.detail}\n\n${exit.log}`).then(() => toast('Copiato'), () => {}) }),
      exit.crashReport && button('Cartella dei report', { onclick: () => invoke('open_folder', { id: exit.profileId, folder: 'crash-reports' }).catch(failed('Cartella non aperta')) }),
      exit.cause === 'graphics' && !isMac && button('Apri Windows Update', { kind: 'go', onclick: () => openWeb('ms-settings:windowsupdate-optionalupdates') }),
      ['missing-mod', 'wrong-version', 'bad-mods'].includes(exit.cause) ? button('Vai alle mod', { kind: 'go', onclick: go('mods-installed') }) : button('Ho capito', { kind: 'go', onclick: () => close() }),
    ]
  );
}

export async function stopGame() {
  try {
    await invoke('stop_game');
  } catch (e) {
    toast(explain(e), { error: true });
  }
}
