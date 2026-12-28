// L'invito di un amico: chi è, che server è, e un solo pulsante.

import { invoke } from '../api.js';
import { scene } from '../scene.js';
import { enterVisit, hidePeople, showPeople, visit } from '../server.js';
import { active, emit, on } from '../state.js';
import { button, failed, fill, h, ico, plural } from '../ui/dom.js';
import { skinOf } from './player.js';

const WHY = {
  off: (i) => `Non trovo il server. Forse ${i.host} non l’ha ancora acceso: chiediglielo e riprova.`,
  refused: (i) => `${i.host} ha detto di no. Se pensi sia un errore, scrivigli e riprova fra qualche minuto.`,
  oldlink: (i) => `Questo link non vale più. Fattene mandare uno nuovo da ${i.host}.`,
  nametaken: () => 'Il tuo nome lo sta già usando un altro giocatore. Cambialo in alto a destra e riprova.',
};

export function visitPage(page) {
  const { invite } = visit;
  if (!invite) return void emit('go', 'home');
  scene.show({ biome: invite.biome, seed: invite.seed });
  const face = h('img', { alt: '' });
  skinOf(invite.host).then((s) => (face.src = s.face));
  const meta = h('p.meta');
  const actions = h('div.actions');
  const text = h('p.what', { style: { 'margin-top': '10px', 'max-width': '440px' }, role: 'status' });
  page.append(h('section.home', h('div.hero', h('p.invited', face, `${invite.host} ti invita su`), h('h1.isle.long', { style: { 'margin-top': '16px' } }, invite.name), meta, actions, text)));

  const knock = () => invoke('visit_open', { text: visit.code }).catch(failed('Non riesco a collegarmi'));
  const leave = () => {
    invoke('visit_leave');
    visit.invite = null;
    emit('go', 'home');
  };
  let entered = false;

  function draw() {
    const { status, card } = visit;
    const n = card?.players.length || 0;
    fill(meta, h('span.led', { class: card ? '' : 'dim' }), h('span', `Minecraft ${invite.version}${card?.mods.length ? ` con ${plural(card.mods.length, 'mod', 'mod')}` : ''}${n ? `, ${n} dentro` : ''}`));
    showPeople(!!card, card?.players || [], '');
    const enter = (label, run) => h('button.play', { type: 'button', onclick: run }, ico('play', 3), h('span', label));
    const no = button('Non ora', { onclick: leave });
    if (status === 'connecting') {
      fill(actions, h('div.playing.wait', h('strong', 'Cerco il server…'), h('span', 'Qualche secondo')), button('Annulla', { onclick: leave }));
      text.textContent = '';
    } else if (status === 'waiting') {
      fill(actions, h('div.playing.wait', h('strong', 'Toc toc…'), h('span', `${invite.host} deve dirti di sì`)), button('Annulla', { onclick: leave }));
      text.textContent = 'Glielo sto chiedendo. Succede solo la prima volta.';
    } else if (status === 'ready') {
      fill(actions, enter('Entra', enterVisit), no);
      text.textContent = 'Ti hanno aperto!';
      if (!entered) {
        entered = true;
        enterVisit(); // ha già premuto Entra: non glielo si chiede due volte
      }
    } else if (status === 'failed') {
      entered = false;
      fill(actions, enter('Riprova', knock), no);
      text.textContent = (WHY[visit.why] || WHY.off)(invite);
    } else {
      fill(actions, enter('Entra', knock), no);
      text.textContent = 'Preparo io la versione giusta e le mod. Finito, sei già nel server: non devi scrivere nessun indirizzo.';
    }
  }
  draw();
  const off = on('visit', draw);
  if (visit.eager) {
    visit.eager = false;
    knock();
  }
  return () => {
    off();
    hidePeople();
    scene.show(active());
  };
}
