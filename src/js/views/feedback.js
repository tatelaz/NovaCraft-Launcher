// "Segnala un problema": due righe, un pulsante, e arriva a chi fa NovaCraft.
// Quello che parte lo prepara e lo ripulisce il backend (src-tauri/src/report.rs).

import { invoke } from '../api.js';
import { saveSettings, state } from '../state.js';
import { button, dialog, explain, failed, fill, h, segmented, setReporter, toast, toggle } from '../ui/dom.js';

/** Gli ultimi errori della pagina: aiutano a capire, e partono solo con una segnalazione. */
const troubles = [];
function note(...parts) {
  const text = parts.map((p) => p?.stack || p?.message || (typeof p === 'string' ? p : JSON.stringify(p))).join(' ');
  troubles.push(`${new Date().toTimeString().slice(0, 8)} ${text.slice(0, 600)}`);
  if (troubles.length > 15) troubles.shift();
}

const draft = (d) => ({
  kind: 'problema', text: '', contact: '', cause: '', profileId: state.active, crashReport: null, details: true, automatic: false, ...d,
  log: [d.log, troubles.length && `== Errori recenti del launcher ==\n${troubles.join('\n')}`].filter(Boolean).join('\n'),
});

async function send(d) {
  const arrived = await invoke('report_send', { draft: draft(d) });
  if (!d.automatic) toast(arrived ? 'Arrivata, grazie! Ci aiuta a sistemarlo.' : 'Non c’è internet: la tengo da parte e la mando appena torna.');
}

/** La finestra per scrivere un problema o un'idea. */
export function openFeedback({ kind = 'problema', text = '', cause = '', log = '', profileId } = {}) {
  let details = kind !== 'idea';
  const words = h('textarea', { rows: 5, maxLength: 4000, 'aria-label': 'Il tuo messaggio' });
  const contact = h('input', { type: 'text', maxLength: 120, 'aria-label': 'Come ti rispondo, facoltativo', placeholder: 'Facoltativo, per esempio il tuo nome su Discord', spellcheck: false, autocomplete: 'off' });
  words.value = text;
  const base = () => ({ kind, text: words.value, contact: contact.value, cause, log, details, ...(profileId ? { profileId } : {}) });

  const what = h('pre.log');
  const look = h('details', h('summary', 'Guarda cosa viene inviato'), what);
  const show = async () => {
    if (!look.open) return;
    const r = await invoke('report_preview', { draft: draft(base()) }).catch((e) => ({ messaggio: explain(e) }));
    const names = { tipo: 'Tipo', messaggio: 'Messaggio', contatto: 'Contatto', versione: 'NovaCraft', sistema: 'Computer', gioco: 'Isola', causa: 'Causa', registro: 'Dettagli tecnici' };
    what.textContent = Object.entries(names).filter(([k]) => r[k]).map(([k, name]) => `${name}: ${k === 'registro' ? '\n' : ''}${r[k]}`).join('\n');
  };
  look.addEventListener('toggle', show);
  const extra = h('div');
  const draw = () => {
    words.placeholder = kind === 'idea' ? 'Cosa ti piacerebbe trovare in NovaCraft?' : 'Cosa stavi facendo, e cosa è successo?';
    fill(extra, kind !== 'idea' && h('div.set', h('div', h('b', 'Allega i dettagli tecnici'), h('p', 'Versioni, elenco delle mod ed errori. Tolgo prima nomi, percorsi, chat e inviti.')), toggle(details, (on) => { details = on; show(); }, 'Allega i dettagli tecnici')));
    show();
  };
  draw();

  const go = button('Invia', { kind: 'go', onclick: async () => {
    if (!words.value.trim()) return words.focus();
    go.disabled = true;
    try {
      await send(base());
      close();
    } catch (e) {
      go.disabled = false;
      failed('Non inviata')(e);
    }
  } });
  const close = dialog('Scrivici', h('div.stack.feedback',
    segmented([['problema', 'Un problema'], ['idea', 'Un’idea']], kind, (k) => { kind = k; details = k !== 'idea'; draw(); }, 'Di cosa si tratta'),
    words,
    h('label.field', h('span.label', 'Come ti rispondo?'), contact),
    extra, look), [button('Annulla', { onclick: () => close() }), go]);
  words.focus();
}

/** Il riquadro dentro la finestra di un crash. Se chi gioca l'ha scelto, parte da solo. */
export function crashBox(exit) {
  const crash = { kind: 'crash', text: `Si è chiuso con codice ${exit.code ?? '?'} dopo ${exit.secs} secondi.`, cause: [exit.cause, exit.detail].filter(Boolean).join(': '), log: exit.log, profileId: exit.profileId, crashReport: exit.crashReport };
  const box = h('div.report-box');
  const always = () => h('div.row.between', h('span', 'Invia sempre da solo'), toggle(state.settings.autoReport, (autoReport) => saveSettings({ autoReport }).catch(failed('Impostazione non salvata')), 'Manda sempre da solo le segnalazioni dei crash'));
  const done = (text) => fill(box, h('b', text), always());
  const go = button('Invia', { kind: 'go', onclick: async () => {
    go.disabled = true;
    try {
      await send(crash);
      done('Segnalazione inviata, grazie!');
    } catch (e) {
      go.disabled = false;
      failed('Non inviata')(e);
    }
  } });
  if (state.settings.autoReport) {
    send({ ...crash, automatic: true }).then(() => done('Segnalazione inviata, grazie!'), (e) => { console.error(e); ask(); });
    done('La segnalo da solo…');
  } else ask();
  function ask() {
    fill(box, h('div.row.between', h('div', h('b', 'Ci aiuti a sistemarlo?'), h('p', 'Mando versioni, mod ed errore, senza nomi né chat.')), go), always());
  }
  return box;
}

/** Il server si è spento da solo: si racconta con le sue ultime righe. */
export async function reportServer(id, why) {
  const page = await invoke('server_log', { since: 0 }).catch(() => ({ lines: [] }));
  openFeedback({ text: `Il server si è spento da solo. ${why}`, cause: why, log: page.lines.slice(-150).map((l) => l.text).join('\n'), profileId: id });
}

/** Da chiamare una volta all'avvio. */
export async function watchTroubles() {
  addEventListener('error', (e) => note(e.error || e.message));
  addEventListener('unhandledrejection', (e) => note(e.reason));
  setReporter((what, e) => {
    note(what, e);
    // Se manca internet o l'errore spiega già cosa fare, segnalarlo non serve.
    const said = explain(e);
    if (/internet|disco è pieno/.test(said)) return null;
    return { label: 'Segnala', run: () => openFeedback({ text: `${what}. ${said}`, cause: what }) };
  });
  const fall = await invoke('last_fall').catch(() => null);
  if (!fall) return;
  const d = { kind: 'launcher', text: 'Il launcher ha avuto un problema.', cause: fall, profileId: '' };
  if (state.settings.autoReport) return void send({ ...d, automatic: true }).catch(console.error);
  toast('L’ultima volta un pezzo di NovaCraft si è rotto. Ci mandi l’errore?', { time: 15000, action: { label: 'Invia', run: () => send(d).catch(failed('Non inviata')) } });
}
