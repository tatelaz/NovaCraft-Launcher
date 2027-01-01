// Mod, shader, texture e modpack: da scoprire e già installati.

import { image, invoke, openWeb } from '../api.js';
import { isModded, loaderList, loaderName, works } from '../loaders.js';
import { hasPlugins, isLive } from '../server.js';
import { active, emit, on, profileOf, reloadStore, state, updateProfile } from '../state.js';
import { button, bytes, count, explain, failed, fill, h, ico, plural, segmented, toast, toggle } from '../ui/dom.js';
import { BIOME_IDS, hashString } from '../world/islands.js';
import { head } from './head.js';

const KINDS = [['mod', 'Mod'], ['shader', 'Shader'], ['resourcepack', 'Texture'], ['modpack', 'Modpack']];
const FOLDER = { mod: 'mods', plugin: 'plugins', shader: 'shaderpacks', resourcepack: 'resourcepacks' };

/** Icona di un contenuto; se manca, la sua iniziale. */
const letter = (name) => h('span.icon.none', name[0]?.toUpperCase() || '?');
const picture = (src, name) => (src ? h('img.icon', { src, alt: '', loading: 'lazy', onerror: (e) => e.target.replaceWith(letter(name)) }) : letter(name));

/**
 * Raccolte pronte, per chi non sa da dove cominciare. Dove una mod non esiste
 * per tutti i tipi, dopo c'è la sua sostituta.
 */
const KITS = [
  { icon: 'bolt', name: 'Più fluido', text: 'Più fotogrammi e meno scatti, senza cambiare l’aspetto del gioco.', items: [['mod', 'sodium', 'embeddium', 'vintagefix'], ['mod', 'lithium', 'canary'], ['mod', 'ferrite-core'], ['mod', 'entityculling'], ['mod', 'immediatelyfast']] },
  { icon: 'spark', name: 'Più bello', text: 'Luci, ombre e acqua realistiche. Serve una scheda video discreta.', items: [['shader', 'complementary-reimagined'], ['mod', 'lambdynamiclights', 'sodium-dynamic-lights'], ['mod', 'continuity']] },
  { icon: 'compass', name: 'Più comodo', text: 'Mappa, ricette a portata di mano e inventario più veloce.', items: [['mod', 'xaeros-minimap'], ['mod', 'jei'], ['mod', 'appleskin'], ['mod', 'mouse-tweaks'], ['mod', 'modmenu']] },
];
/** Con Forge e NeoForge non servono: la prima c'è già di serie, la seconda è nata per Fabric. */
const FABRIC_ONLY = ['modmenu', 'continuity'];

let kind = 'mod'; // resta ricordato passando da una schermata all'altra
let tab = 'find';

/**
 * La stessa schermata serve per le isole e per i server: `server` è il server di
 * cui scegliere mod o plugin, `draft` un server che nascerà dal modpack scelto.
 */
export function mods(page, target, { server = null, draft = null } = {}) {
  const here = () => (server ? { id: server.id, name: server.name, version: server.version, loader: hasPlugins(server) ? 'paper' : server.software } : active());
  const own = server && hasPlugins(server) ? 'plugin' : 'mod';
  if (server) [kind, tab] = [own, tab];
  if (draft) [kind, tab] = ['modpack', 'find'];
  if (!server && kind === 'plugin') kind = 'mod';
  if (target === 'installed') [kind, tab] = [kind === 'modpack' ? 'mod' : kind, 'have'];
  if (target === 'modpacks') [kind, tab] = ['modpack', 'find'];

  const search = h('input', { type: 'search', placeholder: 'Cerca per nome o per cosa fa', 'aria-label': 'Cerca su Modrinth', spellcheck: false });
  const sort = h('select', { 'aria-label': 'Ordina per' }, [['relevance', 'I più adatti'], ['downloads', 'I più scaricati'], ['newest', 'Novità'], ['updated', 'Aggiornati da poco']].map(([v, t]) => h('option', { value: v }, t)));
  const kinds = segmented(server || draft ? [] : KINDS, kind, (k) => { kind = k; if (k === 'modpack') tab = 'find'; refresh(); }, 'Tipo di contenuto');
  const tabs = segmented([['find', 'Scopri'], ['have', 'Installati']], tab, (t) => { tab = t; refresh(); }, 'Cosa mostrare');
  if (server || draft) kinds.hidden = true;
  const top = head('Mod', kinds);
  if (server || draft) top.name.before(button('', { icon: 'back', title: 'Torna al server', onclick: () => emit('go', 'server') }));
  const bar = h('div.filters');
  const body = h('div.scroll');
  page.append(h('section.view', top.el, bar, body));

  let seq = 0;
  let installed = new Set();

  function refresh() {
    if (kind === 'modpack') tab = 'find';
    tabs.set(tab);
    tabs.hidden = kind === 'modpack';
    top.pick.hidden = kind === 'modpack' || !!server; // un modpack crea un'isola sua
    top.name.textContent = draft ? 'Scegli un modpack' : server ? `${own === 'plugin' ? 'Plugin' : 'Mod'} di ${server.name}` : KINDS.find(([k]) => k === kind)[1];
    if (tab === 'find') {
      fill(bar, tabs, h('label.search', ico('search'), search), sort);
      find();
    } else {
      have();
    }
  }

  // ---------- Scopri ----------

  async function find() {
    const mine = ++seq;
    const p = here();
    const where = `la ${p.version}${['mod', 'plugin'].includes(kind) && isModded(p) ? ` e ${loaderName(p.loader)}` : ''}`;
    const query = search.value.trim();
    const shelf = h('div.shelf');
    const more = h('div.more');
    fill(body, kind === 'mod' && !query && !server && kits(), shelf, more);
    let offset = 0;

    async function page() {
      fill(more, h('p.wait', 'Cerco su Modrinth…'));
      try {
        const [res, ids] = await Promise.all([
          invoke('content_search', { kind, query, loader: p.loader, version: kind === 'modpack' ? null : p.version, sort: sort.value, offset, server: !!server }),
          offset || kind === 'modpack' ? null : invoke('content_installed_ids', { id: p.id, kind }).catch(() => []),
        ]);
        if (mine !== seq) return;
        if (ids) installed = new Set(ids);
        shelf.append(...res.hits.map(row));
        offset += res.hits.length;
        fill(more, !offset ? h('p.empty', query ? `Niente per “${query}”${kind === 'modpack' ? '' : ` che vada bene per ${where}`}.` : `Per ${where} non ho trovato niente.`) : offset < res.total_hits && res.hits.length > 0 && button('Mostra altri', { onclick: page }));
      } catch (e) {
        if (mine === seq) fill(more, h('p.empty', explain(e)), button('Riprova', { icon: 'refresh', onclick: page }));
      }
    }
    page();
  }

  const add = (label, done) => (done ? h('span.done', ico('check'), 'Installato') : button(label, { icon: 'plus', kind: 'small' }));

  function row(hit) {
    const slot = h('div.act');
    const isPack = kind === 'modpack';
    // Dove il tipo di mod non è ancora deciso, si dice per quali esiste.
    const kinds_ = (isPack || (kind === 'mod' && !isModded(here()))) && loaderList(hit.categories);
    const draw = (done) => {
      fill(slot, add(draft ? 'Crea server' : isPack ? 'Crea isola' : 'Aggiungi', done));
      slot.querySelector('button')?.addEventListener('click', () => (draft ? emit('server-modpack', { draft, hit }) : isPack ? makePack(hit) : install(hit, slot, draw)));
    };
    draw(installed.has(hit.project_id));
    return h('article.item',
      picture(hit.icon_url, hit.title),
      h('div.text',
        h('button.name', { type: 'button', title: 'Apri la pagina su Modrinth', onclick: () => openWeb(`https://modrinth.com/project/${hit.slug || hit.project_id}`) }, hit.title),
        h('p', hit.description),
        h('small', `di ${hit.author || 'autore sconosciuto'}, ${count(hit.downloads)} download${kinds_ ? `, per ${kinds_}` : ''}`)),
      slot);
  }

  /**
   * La prima mod che arriva su un'isola ne decide il tipo. L'isola è quella di quando si è
   * premuto Aggiungi: mentre si scaricava se ne può essere scelta un'altra.
   */
  async function ensureLoader(id, loader) {
    const p = profileOf(id);
    if (!p || !loader || isModded(p)) return '';
    await updateProfile(id, { loader });
    return `Ho acceso le mod su quest’isola, con ${loaderName(loader)}.`;
  }

  async function install(hit, slot, draw) {
    const type = kind;
    const { id } = here();
    fill(slot, h('span.wait', 'Installo…'));
    try {
      const r = await invoke('content_install', { id, kind: type, project: hit.project_id });
      if (here().id === id) installed.add(hit.project_id);
      draw(true);
      const extra = r.installed.length - (r.already_installed ? 0 : 1);
      const bits = [`${hit.title} è ${type === 'plugin' ? 'pronto' : 'pronta'}${['mod', 'plugin'].includes(type) ? '' : ' da usare'}.`];
      if (extra > 0) bits.push(`Ho aggiunto anche ${plural(extra, 'file che le serve', 'file che le servono')}.`);
      bits.push(await ensureLoader(id, r.loader));
      if (r.unpinned) {
        await reloadStore();
        bits.push(`Da ora l’isola usa l’ultima versione di ${loaderName(r.loader)}, che può servire alle mod nuove.`);
      }
      if (server) bits.push(isLive(server) ? 'Vale dalla prossima accensione.' : '', own === 'mod' ? 'Agli amici arriva da sola, se serve anche a loro.' : '');
      if (type === 'shader') bits.push('In gioco si attiva da Opzioni, Grafica, Pacchetti shader.');
      if (type === 'resourcepack') bits.push('In gioco si attiva da Opzioni, Pacchetti di risorse.');
      toast([...bits, ...r.warnings].filter(Boolean).join(' '));
    } catch (e) {
      draw(false);
      failed(`${hit.title} non installato`)(e);
    }
  }

  async function makePack(hit) {
    if (state.game.status !== 'idle') return void toast('Aspetta che finisca quello che sto preparando.');
    emit('go', 'home');
    try {
      const p = await invoke('modpack_install', { name: hit.title, biome: BIOME_IDS[hashString(hit.project_id) % BIOME_IDS.length], project: hit.project_id, path: null });
      await reloadStore();
      toast(`${p.name} è pronta: premi il pulsante per installare il gioco e partire.`);
    } catch (e) {
      if (e !== 'annullato') failed(`${hit.title} non installato`)(e);
    }
  }

  function kits() {
    return h('div.kits', KITS.map((kit) => {
      const btn = button('Aggiungi tutto', { icon: 'plus' });
      btn.addEventListener('click', async () => {
        const { id, name } = active(); // anche se intanto si guarda un'altra isola
        const isle = () => profileOf(id) || active();
        btn.disabled = true;
        let ok = 0;
        const missing = [];
        const notes = new Set();
        for (const [i, [type, ...choices]] of kit.items.entries()) {
          btn.lastChild.textContent = `${i + 1} di ${kit.items.length}…`;
          if (FABRIC_ONLY.includes(choices[0]) && ['forge', 'neoforge'].includes(isle().loader)) continue;
          let done = false;
          for (const project of choices) {
            try {
              const r = await invoke('content_install', { id, kind: type, project });
              await ensureLoader(id, r.loader);
              if (r.unpinned) await reloadStore();
              if (type === 'shader') r.warnings.forEach((w) => notes.add(w));
              done = true;
              break;
            } catch (e) {
              console.warn(project, e);
            }
          }
          if (done) ok++;
          else missing.push(choices[0]);
        }
        btn.disabled = false;
        btn.lastChild.textContent = ok ? 'Fatto' : 'Aggiungi tutto';
        if (!ok) return void toast(`Nessuna di queste mod esiste per la ${isle().version}${isModded(isle()) ? ` con ${loaderName(isle().loader)}` : ''}, oppure manca internet.`, { error: true });
        toast(`${kit.name}: ${plural(ok, 'aggiunta', 'aggiunte')} a ${name}.${missing.length ? ` ${missing.length === 1 ? 'Una non esiste' : `${missing.length} non esistono`} per la ${isle().version} con ${loaderName(isle().loader)}.` : ''} ${[...notes].join(' ')}`.trim());
      });
      return h('article.kit', ico(kit.icon, 4), h('div', h('h2', kit.name), h('p', kit.text)), btn);
    }));
  }

  // ---------- Installati ----------

  async function have() {
    const mine = ++seq;
    const p = here();
    const label = h('p.count');
    const updateAll = button('', { icon: 'download', kind: 'go' });
    updateAll.hidden = true;
    fill(bar, tabs, label, h('span.space'), updateAll, button('Apri cartella', { icon: 'folder', onclick: () => invoke('open_folder', { id: p.id, folder: FOLDER[kind] }).catch(failed('Cartella non aperta')) }));
    const items = await invoke('content_list', { id: p.id, kind }).catch((e) => (failed('Elenco non disponibile')(e), []));
    if (mine !== seq) return;

    const what = { mod: ['mod', 'mod'], plugin: ['plugin', 'plugin'], shader: ['shader', 'shader'], resourcepack: ['pacchetto', 'pacchetti'] }[kind];
    const on_ = items.filter((i) => i.enabled).length;
    const male = kind !== 'mod'; // il plugin, lo shader, il pacchetto
    const end = (n) => (male ? (n === 1 ? 'o' : 'i') : n === 1 ? 'a' : 'e');
    label.textContent = items.length ? `${plural(items.length, ...what)}${on_ < items.length ? `, ${on_} acces${end(on_)}` : ''}` : '';
    if (!items.length) {
      return void fill(body, h('div.blank', h('h2', 'Qui è ancora tutto vuoto'), h('p', 'Cerca qualcosa di bello, oppure trascina qui un file che hai già scaricato.'), button('Scopri', { icon: 'search', kind: 'go', onclick: () => { tab = 'find'; refresh(); } })));
    }

    const rows = new Map();
    fill(body, h('div.shelf.one', items.map((m) => {
      const slot = h('span.new');
      const wrong = kind === 'mod' && isModded(p) && !works(m, p.loader, p.version);
      const el = h('article.item', { class: m.enabled ? '' : 'off' },
        ['mod', 'plugin'].includes(kind) && toggle(m.enabled, async (state_) => {
          try {
            m.file = await invoke('content_toggle', { id: p.id, kind, file: m.file });
            m.enabled = state_;
            el.classList.toggle('off', !state_);
          } catch (e) {
            failed(`Non riesco a cambiarl${end(1)}`)(e);
            have();
          }
        }, `${m.name} attiva`),
        picture(m.icon && image('icon', p.id, kind, m.file), m.name),
        h('div.text', h('b.name', m.name), wrong ? h('p.bad', `È per ${loaderList(m.loaders)}: con ${loaderName(p.loader)} non funziona.`) : m.description && h('p', m.description), h('small', [m.version, m.size > 0 && bytes(m.size)].filter(Boolean).join(', '))),
        slot,
        button('', { icon: 'trash', title: `Elimina ${m.name}`, kind: 'bare', onclick: () => remove(m) }));
      rows.set(m.file, { slot, m });
      return el;
    })));

    async function remove(m) {
      try {
        const token = await invoke('content_remove', { id: p.id, kind, file: m.file });
        have();
        toast(`${m.name} eliminat${end(1)}.`, { action: { label: 'Annulla', run: () => invoke('undo_remove', { token }).then(have).catch(failed('Non riesco a ripristinarla')) } });
      } catch (e) {
        failed(`${m.name} non eliminat${end(1)}`)(e);
      }
    }

    if (!['mod', 'plugin'].includes(kind)) return;
    const updates = await invoke('content_updates', { id: p.id }).catch(() => []);
    if (mine !== seq || !updates.length) return;
    const run = async (files) => {
      updateAll.disabled = true;
      try {
        const { done, held } = await invoke('content_update', { id: p.id, files });
        if (p.loaderVersion) await reloadStore();
        const kept = held.length && `${held.length === 1 ? 'Una è rimasta' : `${held.length} sono rimaste`} com’era${held.length === 1 ? '' : 'no'}, altrimenti il gioco non partirebbe: ${held.join('; ')}.`;
        toast([done > 0 && `${plural(done, ...what)} aggiornat${end(done)}.`, kept].filter(Boolean).join(' '), kept ? { time: 12000 } : undefined);
      } catch (e) {
        failed('Aggiornamento non riuscito')(e);
      }
      if (mine === seq) have();
    };
    for (const u of updates) rows.get(u.file)?.slot.replaceChildren(button(`Aggiorna alla ${u.version}`, { kind: 'small', onclick: () => run([u.file]) }));
    updateAll.append(h('span', `Aggiorna ${updates.length === 1 ? (male ? 'un plugin' : 'una mod') : `${updates.length} ${what[1]}`}`));
    updateAll.hidden = false;
    updateAll.onclick = () => run(updates.map((u) => u.file));
  }

  let timer;
  search.addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(find, 350);
  });
  sort.addEventListener('change', find);
  const off = on('active', refresh);
  const offDrop = on('imported', refresh);
  refresh();
  return () => {
    seq++;
    top.off();
    off();
    offDrop();
  };
}
