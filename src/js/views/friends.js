// Gli amici di un server: chi può entrare, e il link per invitarne altri.

import { invoke } from '../api.js';
import { isLive, put, servers } from '../server.js';
import { ago, button, confirm, failed, fill, h, toast } from '../ui/dom.js';
import { on } from '../state.js';
import { skinOf } from './player.js';
import { closeSheet, openSheet } from './sheet.js';

export function openFriends(id) {
  const list = h('div.people');
  const link = h('code', '…');
  const get = () => servers.list.find((s) => s.id === id);
  const showLink = () => invoke('server_link', { id }).then((l) => { link.textContent = l.replace('https://', ''); link.dataset.full = l; }, failed('Link non disponibile'));

  function draw() {
    const s = get();
    if (!s) return closeSheet();
    const inside = isLive(s) ? servers.live.players : [];
    const friends = s.friends.filter((f) => f.allowed).sort((a, b) => b.lastSeen - a.lastSeen);
    fill(list, friends.length ? friends.map((f) => {
      const img = h('img', { alt: '' });
      skinOf(f.name).then(({ face }) => (img.src = face));
      const here = inside.includes(f.name);
      // I nomi che ha usato qui restano suoi, anche quelli di prima.
      const before = (s.names || []).filter((n) => n.key === f.key && n.name !== f.name).map((n) => n.name);
      const twice = friends.some((o) => o !== f && o.name === f.name && o.lastSeen >= f.lastSeen);
      return h('div.person', img, h('div', h('b', f.name), h('small', [here && !twice ? 'È dentro adesso' : `È venuto ${ago(f.lastSeen)}`, twice && 'altro computer', before.length && `suo anche ${before.join(', ')}`].filter(Boolean).join(', '))),
        keeper(s, f),
        here && button('Aiutante', { kind: 'small', title: 'Gli fai usare i comandi del server', onclick: () => helper(f) }),
        button('', { icon: 'trash', kind: 'bare', title: `Togli ${f.name}`, onclick: () => remove(f) }));
    }) : h('p.hint', 'Ancora nessuno. Manda il link: quando qualcuno bussa ti chiedo se farlo entrare.'));
  }

  /** Chi può tenere acceso il server al posto nostro. */
  function keeper(s, f) {
    const on = s.relay?.keepers.some((k) => k.key === f.key);
    return button(on ? 'Può ospitarlo' : 'Affida', { icon: on ? 'check' : undefined, kind: 'small', title: on ? 'Tiene una copia del server e può accenderlo. Clicca per togliergliela' : 'Così può accenderlo lui quando tu non ci sei', onclick: () => entrust(s, f, !on) });
  }
  async function entrust(s, f, on) {
    const ok = on
      ? await confirm(`Affidare il server a ${f.name}?`, h('div.stack',
        h('p', `${f.name} terrà una copia del mondo, sempre aggiornata. Quando vai via glielo passi con un clic, e se non ci sei può accenderlo lui.`),
        h('p', 'Avrà tutti i comandi, come te. Glielo chiedo la prossima volta che entra.'),
        !s.relay && h('p', 'Il link diventa uno nuovo, che vale chiunque lo ospiti: chi entra lo riceve da solo.')), 'Mi fido')
      : await confirm(`Toglierlo a ${f.name}?`, 'Non potrà più accenderlo. Il link cambia, quindi agli altri dovrai mandare quello nuovo.', 'Toglilo', { danger: true });
    if (!ok) return;
    try {
      put(await invoke('server_keeper', { id, key: f.key, on }));
      showLink();
      draw();
      toast(on ? `La prossima volta che ${f.name} entra, gli chiedo se è d’accordo.` : `${f.name} non può più ospitarlo.`);
    } catch (e) {
      failed('Non riuscito')(e);
    }
  }

  async function helper(f) {
    if (!(await confirm(`${f.name} aiutante?`, 'Potrà usare tutti i comandi: cambiare modalità, teletrasportare, cacciare qualcuno. Per toglierglielo scrivi “deop” e il suo nome nella console.', 'Sì, mi fido'))) return;
    await invoke('server_command', { text: `op ${f.name}` }).then(() => toast(`${f.name} ora può usare i comandi.`), failed('Non riuscito'));
  }
  async function remove(f) {
    if (!(await confirm(`Togliere ${f.name}?`, 'Se è dentro esce subito. Se riprova, dovrà bussare di nuovo. Il suo nome resta riservato: nessuno può prendersi il suo personaggio.', 'Togli', { danger: true }))) return;
    await invoke('server_forget_friend', { id, key: f.key }).then((s) => { put(s); draw(); }, failed('Non riuscito'));
  }
  async function renew() {
    if (!(await confirm('Rifare il link?', 'Quello vecchio smette di funzionare per tutti: agli amici dovrai mandare quello nuovo.', 'Rifai il link'))) return;
    await invoke('server_new_link', { id }).then((s) => { put(s); showLink(); toast('Link nuovo pronto.'); }, failed('Non riuscito'));
  }

  const off = on('live', draw);
  openSheet('Amici', {
    body: [
      h('div.field', h('span.label', 'Link di invito'), h('div.line', link, button('Copia', { icon: 'copy', kind: 'go', onclick: () => navigator.clipboard.writeText(link.dataset.full).then(() => toast('Link copiato: mandalo a chi vuoi.'), failed('Link non copiato')) })),
        h('p.hint', 'Funziona quando il server è acceso.'), h('button.link', { type: 'button', onclick: renew }, 'È finito in mani sbagliate? Rifallo')),
      h('div.field', h('span.label', 'Chi può entrare'), list,
        h('p.hint', 'Affida il server a chi ti fidi: potrà tenerlo acceso anche quando tu vai a dormire.')),
    ],
    footer: [button('Chiudi', { onclick: closeSheet })],
    close: off,
  }, 'server');
  showLink();
  draw();
}
