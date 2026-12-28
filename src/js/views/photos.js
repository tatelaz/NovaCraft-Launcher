// Le foto scattate in gioco con F2.

import { image, invoke } from '../api.js';
import { active, on } from '../state.js';
import { button, failed, fill, h, toast } from '../ui/dom.js';
import { head } from './head.js';

const when = (t) => new Date(t).toLocaleDateString('it-IT', { day: 'numeric', month: 'long', year: 'numeric' });

export function photos(page) {
  const top = head('Foto', button('Apri cartella', { icon: 'folder', onclick: () => invoke('open_folder', { id: active().id, folder: 'screenshots' }).catch(failed('Cartella non aperta')) }));
  const body = h('div.scroll');
  page.append(h('section.view', top.el, body));
  let seq = 0;
  let list = [];

  async function draw() {
    const mine = ++seq;
    const p = active();
    const found = await invoke('shot_list', { id: p.id }).catch((e) => (failed('Foto non disponibili')(e), []));
    if (mine !== seq) return;
    list = found;
    if (!list.length) return void fill(body, h('div.blank', h('h2', 'Ancora nessuna foto'), h('p', 'Mentre giochi premi F2: la foto finisce qui.')));
    fill(body, h('div.photos', list.map((s, i) =>
      h('button', { type: 'button', onclick: () => show(i), 'aria-label': `Foto del ${when(s.time)}` },
        h('img', { src: image('shot', p.id, s.file), alt: '', loading: 'lazy', decoding: 'async' }),
        h('span', when(s.time))))));
  }

  function show(i) {
    const p = active();
    const img = h('img', { alt: '' });
    const label = h('span.when');
    const el = h('dialog.viewer', { 'aria-label': 'Foto' });
    const go = (n) => {
      i = (n + list.length) % list.length;
      img.src = image('shot', p.id, list[i].file);
      label.textContent = when(list[i].time);
    };
    el.append(img, h('div.row',
      button('', { icon: 'left', title: 'Precedente', onclick: () => go(i - 1) }),
      button('', { icon: 'right', title: 'Successiva', onclick: () => go(i + 1) }),
      label, h('span.space'),
      button('Copia', { icon: 'copy', onclick: () => copy(img) }),
      button('Elimina', { icon: 'trash', onclick: async () => {
        try {
          const token = await invoke('shot_remove', { id: p.id, file: list[i].file });
          el.close();
          draw();
          toast('Foto eliminata.', { action: { label: 'Annulla', run: () => invoke('undo_remove', { token }).then(draw).catch(failed('Foto non ripristinata')) } });
        } catch (e) {
          failed('Foto non eliminata')(e);
        }
      } }),
      button('Chiudi', { icon: 'close', kind: 'go', onclick: () => el.close() })));
    el.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowLeft') go(i - 1);
      if (e.key === 'ArrowRight') go(i + 1);
    });
    el.addEventListener('click', (e) => e.target === el && el.close());
    el.addEventListener('close', () => el.remove());
    document.body.append(el);
    go(i);
    el.showModal();
  }

  async function copy(img) {
    try {
      const c = h('canvas', { width: img.naturalWidth, height: img.naturalHeight });
      const src = await createImageBitmap(await (await fetch(img.src)).blob());
      c.getContext('2d').drawImage(src, 0, 0);
      const blob = await new Promise((r) => c.toBlob(r, 'image/png'));
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
      toast('Foto copiata: incollala dove vuoi.');
    } catch (e) {
      failed('Foto non copiata')(e);
    }
  }

  const off = on('active', draw);
  draw();
  return () => {
    seq++;
    top.off();
    off();
  };
}
