// Il primo incontro: come ti chiami. Senza, tutti si chiamerebbero Steve, e su un server
// fra amici il secondo Steve resterebbe fuori dalla porta.

import { invoke } from '../api.js';
import { scene } from '../scene.js';
import { active, saveSettings, state } from '../state.js';
import { button, dialog, failed, h, onEnter, plural, toast } from '../ui/dom.js';
import { bringWorlds } from './bring.js';
import { cleanName, faceOf, loadSkin } from './player.js';

/** Nessuno ha ancora scelto un nome, né giocato. */
export const isStranger = () => state.settings.username === 'Steve' && !state.settings.recentNames.length;

/** Chiede il nome. Finisce quando la finestra si chiude, con o senza risposta. */
export function askName({ invited = false } = {}) {
  const face = h('img.face', { alt: '' });
  const go = button('Andiamo!', { kind: 'go', disabled: true, onclick: save });
  const name = onEnter(h('input', { type: 'text', maxLength: 16, placeholder: 'Il tuo nome', 'aria-label': 'Il tuo nome in gioco', spellcheck: false, autocomplete: 'off' }), () => name.value && save());
  let timer;
  const show = (who) => faceOf(who).then((url) => who === (name.value || 'Steve') && (face.src = url));
  name.addEventListener('input', () => {
    name.value = cleanName(name.value);
    go.disabled = !name.value;
    clearTimeout(timer);
    timer = setTimeout(() => show(name.value || 'Steve'), 450);
  });

  async function save() {
    go.disabled = true;
    try {
      await saveSettings({ username: name.value });
      close();
      await loadSkin();
      scene.greet();
      if (!invited) await offerWorlds();
    } catch (e) {
      go.disabled = false;
      failed('Nome non salvato')(e);
    }
  }

  const close = dialog('Ciao! Come ti chiami?', h('div.stack',
    h('p', invited ? 'Prima di entrare dal tuo amico: è il nome che vedrà, e che avrai in gioco. Se hai già un account Minecraft scrivi lo stesso, così ritrovi anche la tua skin.' : 'È il nome che avrai in gioco, e quello che vedono gli amici. Se hai già un account Minecraft scrivi lo stesso: ritrovi anche la tua skin.'),
    h('div.hello', face, name),
    h('p.hint', 'Lettere, numeri e trattino basso. Puoi cambiarlo quando vuoi, in alto a destra.')),
  [button('Più tardi', { onclick: () => close() }), go]);
  show('Steve');
  name.focus();
  return new Promise((done) => name.closest('dialog').addEventListener('close', done));
}

/** Chi gioca già col launcher ufficiale ha lì i suoi mondi: glielo si dice subito. */
async function offerWorlds() {
  const { id } = active();
  const found = (await invoke('world_offers', { id })).filter((w) => w.from === 'minecraft');
  if (found.length) toast(`Nel Minecraft ufficiale hai ${plural(found.length, 'mondo', 'mondi')}: vuoi portarli qui?`, { time: 20000, action: { label: 'Guarda', run: () => bringWorlds(active()) } });
}
