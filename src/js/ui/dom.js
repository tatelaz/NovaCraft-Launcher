// Attrezzi per costruire la pagina senza framework.

import { icon } from './icons.js';

/** Crea un elemento: h('button.play', { onclick }, 'Gioca') */
export function h(spec, props, ...children) {
  const [tag, ...classes] = spec.split('.');
  const el = document.createElement(tag || 'div');
  if (classes.length) el.className = classes.join(' ');
  if (props && (typeof props !== 'object' || props instanceof Node || Array.isArray(props))) {
    children.unshift(props);
    props = null;
  }
  for (const [k, v] of Object.entries(props || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'class') el.className += ` ${v}`;
    else if (k === 'html') el.innerHTML = v; // solo per le nostre icone, mai per testi esterni
    else if (k === 'style' && typeof v === 'object') for (const [p, x] of Object.entries(v)) el.style.setProperty(p, x);
    else if (k in el && k !== 'list' && k !== 'form') el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  add(el, children);
  return el;
}

function add(el, children) {
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    if (Array.isArray(c)) add(el, c);
    else el.append(c instanceof Node ? c : String(c));
  }
}

export const ico = (name, scale) => h('span.i', { html: icon(name, scale) });

export function fill(el, ...children) {
  el.replaceChildren();
  add(el, children);
  return el;
}

/** Pulsante con icona e testo. */
export function button(label, { icon: name, onclick, kind = '', title, disabled, type = 'button' } = {}) {
  return h(`button.btn${kind ? `.${kind}` : ''}`, { type, onclick, title, disabled, 'aria-label': label ? undefined : title }, name && ico(name), label && h('span', label));
}

/** Scelta fra poche opzioni affiancate. */
export function segmented(options, value, onchange, label) {
  const el = h('div.seg', { role: 'radiogroup', 'aria-label': label });
  const set = (v) => {
    for (const b of el.children) b.setAttribute('aria-checked', String(b.dataset.v === v));
  };
  for (const [v, text] of options) {
    el.append(
      h('button', {
        type: 'button',
        role: 'radio',
        'data-v': v,
        onclick: () => {
          set(v);
          onchange(v);
        },
      }, text)
    );
  }
  set(value);
  el.set = set;
  return el;
}

/** Interruttore a blocco. */
export function toggle(checked, onchange, label) {
  return h('button.switch', {
    type: 'button',
    role: 'switch',
    'aria-checked': String(checked),
    'aria-label': label,
    onclick: (e) => {
      const on = e.currentTarget.getAttribute('aria-checked') !== 'true';
      e.currentTarget.setAttribute('aria-checked', String(on));
      onchange(on);
    },
  });
}

/**
 * I tre puntini: le cose che si fanno di rado, fuori dai piedi.
 * `items` = [testo, icona, cosa fa]; una voce falsa si salta.
 */
export function more(items, label = 'Altro') {
  const menu = h('div.menu', { role: 'menu', hidden: true });
  const open = button('', { icon: 'more', title: label, kind: 'small' });
  const outside = (e) => !el.contains(e.target) && show(false);
  const keys = (e) => {
    if (e.key !== 'Escape') return;
    e.stopPropagation();
    show(false);
    open.focus();
  };
  const show = (yes) => {
    menu.hidden = !yes;
    open.setAttribute('aria-expanded', String(yes));
    document[yes ? 'addEventListener' : 'removeEventListener']('pointerdown', outside, true);
    if (yes) menu.scrollIntoView({ block: 'nearest' });
  };
  fill(menu, items.filter(Boolean).map(([text, name, run]) => h('button', { type: 'button', role: 'menuitem', onclick: () => { show(false); run(); } }, ico(name), h('b', text))));
  open.setAttribute('aria-haspopup', 'menu');
  open.addEventListener('click', () => show(menu.hidden));
  const el = h('div.pick', { onkeydown: keys }, open, menu);
  show(false);
  return el;
}

/** In un campo di una riga, Invio fa quello che farebbe il pulsante. */
export const onEnter = (input, run) => {
  input.addEventListener('keydown', (e) => e.key === 'Enter' && run());
  return input;
};

// ---------- Avvisi ----------

const tray = () => document.getElementById('toasts');

/** Un messaggio in basso. Gli errori restano finché non li chiudi. */
export function toast(text, { error = false, action, time = 7000 } = {}) {
  const el = h('div.toast', { class: error ? 'bad' : '', role: error ? 'alert' : 'status' }, h('p', text));
  const close = () => {
    clearTimeout(timer);
    el.classList.add('gone');
    setTimeout(() => el.remove(), 180);
  };
  if (action) {
    el.append(
      button(action.label, {
        kind: 'small',
        onclick: () => {
          close();
          action.run();
        },
      })
    );
  }
  el.append(button('', { icon: 'close', title: 'Chiudi', kind: 'bare', onclick: close }));
  tray().append(el);
  while (tray().children.length > 3) tray().firstElementChild.remove();
  const timer = error ? 0 : setTimeout(close, time);
  return close;
}

// ---------- Finestre di dialogo ----------

/** Apre una finestra di dialogo; restituisce la funzione per chiuderla. */
export function dialog(title, body, buttons = []) {
  const el = h('dialog.dialog', { 'aria-label': title }, h('h2', title), body, h('div.row.end', buttons));
  document.body.append(el);
  el.addEventListener('close', () => el.remove());
  el.addEventListener('click', (e) => {
    if (e.target === el) el.close();
  });
  el.showModal();
  return () => el.close();
}

/** Chiede conferma prima di qualcosa di importante. */
export function confirm(title, text, yes, { danger = false } = {}) {
  return new Promise((resolve) => {
    let answer = false;
    const el = h('dialog.dialog', { 'aria-label': title }, h('h2', title), typeof text === 'string' ? h('p', text) : text);
    el.append(
      h('div.row.end',
        button('Annulla', { onclick: () => el.close() }),
        button(yes, { kind: danger ? 'danger' : 'go', onclick: () => { answer = true; el.close(); } }))
    );
    document.body.append(el);
    el.addEventListener('close', () => {
      el.remove();
      resolve(answer);
    });
    el.showModal();
  });
}

// ---------- Testi ----------

const nf = new Intl.NumberFormat('it-IT');
const nf1 = new Intl.NumberFormat('it-IT', { maximumFractionDigits: 1 });

export const plural = (n, one, many) => `${nf.format(n)} ${n === 1 ? one : many}`;

export function bytes(n) {
  if (n >= 1e9) return `${nf1.format(n / 1e9)} GB`;
  if (n >= 1e6) return `${nf.format(Math.round(n / 1e6))} MB`;
  return `${nf.format(Math.max(1, Math.round(n / 1e3)))} KB`;
}

export function count(n) {
  if (n >= 1e6) return `${nf1.format(n / 1e6)} mln`;
  if (n >= 1e4) return `${nf.format(Math.round(n / 1e3))} mila`;
  return nf.format(n);
}

/** 4210 -> "1 ora e 10 min" */
export function duration(secs) {
  const m = Math.round(secs / 60);
  if (m < 1) return 'meno di un minuto';
  if (m < 60) return `${m} min`;
  const hours = Math.floor(m / 60);
  const rest = m % 60;
  return `${plural(hours, 'ora', 'ore')}${rest && hours < 10 ? ` e ${rest} min` : ''}`;
}

export function ago(ms) {
  const day = (t) => new Date(t).setHours(0, 0, 0, 0);
  const days = Math.round((day(Date.now()) - day(ms)) / 864e5);
  if (days <= 0) return 'oggi';
  if (days === 1) return 'ieri';
  if (days < 7) return `${days} giorni fa`;
  const d = new Date(ms);
  const sameYear = d.getFullYear() === new Date().getFullYear();
  return `il ${d.toLocaleDateString('it-IT', { day: 'numeric', month: 'long', year: sameYear ? undefined : 'numeric' })}`;
}

/** Trasforma un errore tecnico in una frase comprensibile. */
export function explain(e) {
  const text = typeof e === 'string' ? e : e?.message || String(e);
  const low = text.toLowerCase();
  if (/errore di rete|error sending|dns|timed out|connessione|download fallito|download interrotto|lista versioni:|impossibile scaricare/.test(low)) {
    return 'Sembra che manchi internet, o che il sito non risponda. Controlla la rete e riprova.';
  }
  if (low.includes('danneggiato')) return 'Un file è arrivato rovinato. Riprova: lo riscarico da capo.';
  if (/os error 112|spazio|no space/.test(low)) return 'Il disco è pieno: libera un po’ di spazio e riprova.';
  return text;
}

let reporter = null;
/** Chi sa trasformare un errore in una segnalazione (views/feedback.js). */
export const setReporter = (fn) => (reporter = fn);

export const failed = (what) => (e) => {
  console.error(what, e);
  toast(`${what}. ${explain(e)}`, { error: true, action: reporter?.(what, e) || undefined });
};
