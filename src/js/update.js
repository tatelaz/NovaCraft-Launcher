// Aggiornamenti del launcher: si cercano da soli e si installano in un attimo.

import { invoke } from './api.js';
import { servers } from './server.js';
import { emit, state } from './state.js';
import { button, dialog, failed, h, toast } from './ui/dom.js';

const EVERY = 4 * 60 * 60 * 1000;
/** Oltre questo tempo dall'avvio non si interrompe più: si propone soltanto. */
const EARLY = 12000;

export const update = { ready: null };

/** Le novità, una per riga ("- " davanti è facoltativo). */
const notesList = (notes) => {
  const lines = notes.split(/\r?\n/).map((l) => l.replace(/^[-*]\s*/, '').trim()).filter(Boolean);
  return lines.length ? h('ul.news', lines.map((l) => h('li', l))) : h('p', 'Piccoli miglioramenti e correzioni.');
};

async function install() {
  // Il server vive dentro il launcher: aggiornandosi lo si chiuderebbe di colpo.
  if (servers.live.status !== 'off') return void toast('Prima spegni il server: per aggiornarmi devo chiudermi, e si fermerebbe anche lui.');
  document.body.append(h('div.updating', h('div', h('strong', 'Mi aggiorno'), h('p', `Arriva la ${update.ready.version}: riapro da solo fra qualche secondo.`))));
  // Il tempo di leggere cosa sta succedendo.
  await new Promise((r) => setTimeout(r, 1200));
  try {
    await invoke('update_install');
  } catch (e) {
    document.querySelector('.updating')?.remove();
    failed('Aggiornamento non riuscito')(e);
  }
}

/** Mostra cosa c'è di nuovo e propone di aggiornare. */
export function offerUpdate() {
  if (!update.ready) return;
  const close = dialog(`È pronta la ${update.ready.version}`, notesList(update.ready.notes), [
    button('Più tardi', { onclick: () => close() }),
    button('Aggiorna adesso', { icon: 'download', kind: 'go', onclick: () => { close(); install(); } }),
  ]);
}

/** Racconta le novità alla prima apertura dopo un aggiornamento. */
export function tellNews(notes) {
  const close = dialog(`Benvenuto nella ${state.version}`, notesList(notes), [button('Bello!', { kind: 'go', onclick: () => close() })]);
}

export async function checkUpdate({ early = false, loud = false } = {}) {
  try {
    const found = await invoke('update_check');
    update.ready = found;
    emit('update');
    if (!found) return loud && toast('Hai già l’ultima versione.');
    // Appena aperto, prima che l'utente faccia qualcosa: si aggiorna e basta.
    const untouched = performance.now() < EARLY && document.body.dataset.route === 'home' && !document.querySelector('dialog[open], body.with-sheet');
    if (early && found.auto && untouched && state.game.status === 'idle') install();
    else if (loud) offerUpdate();
  } catch (e) {
    // Senza internet (o prima della prima pubblicazione) non è un problema da mostrare.
    console.warn('Aggiornamenti:', e);
    if (loud) toast('Non riesco a controllare gli aggiornamenti: riprova più tardi.', { error: true });
  }
}

export function watchUpdates(early) {
  checkUpdate({ early });
  setInterval(() => !update.ready && checkUpdate(), EVERY);
}
