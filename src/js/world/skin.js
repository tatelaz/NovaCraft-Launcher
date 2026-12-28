// Skin: controllo dei file, conversione dei formati vecchi e volto per le icone.

/** Una skin disegnata da noi, per quando non c'è internet e nessuna skin caricata. */
export function defaultSkin() {
  const c = document.createElement('canvas');
  c.width = c.height = 64;
  const g = c.getContext('2d');
  const box = (u, v, w, h, d, color) => {
    g.fillStyle = color;
    g.fillRect(u + d, v, w * 2, d);
    g.fillRect(u, v + d, (w + d) * 2, h);
  };
  box(0, 0, 8, 8, 8, '#d9a47c'); // testa
  g.fillStyle = '#4a2f5e'; // capelli
  g.fillRect(8, 0, 8, 8);
  g.fillRect(0, 8, 8, 4);
  g.fillRect(16, 8, 16, 5);
  g.fillRect(8, 8, 8, 2);
  g.fillRect(8, 10, 1, 1);
  g.fillRect(15, 10, 1, 1);
  g.fillStyle = '#fff';
  g.fillRect(9, 12, 2, 1);
  g.fillRect(13, 12, 2, 1);
  g.fillStyle = '#2f7de1';
  g.fillRect(10, 12, 1, 1);
  g.fillRect(13, 12, 1, 1);
  g.fillStyle = '#a8694c';
  g.fillRect(11, 14, 2, 1);
  box(16, 16, 8, 12, 4, '#3a6fd8'); // busto con stella
  g.fillStyle = '#ffd95e';
  for (const [x, y, w, h] of [[23, 22, 2, 6], [21, 24, 6, 2], [22, 23, 4, 4]]) g.fillRect(x, y, w, h);
  for (const [u, v] of [[40, 16], [32, 48]]) {
    box(u, v, 4, 12, 4, '#3a6fd8');
    g.fillStyle = '#d9a47c';
    g.fillRect(u, v + 12, 16, 4);
  }
  for (const [u, v] of [[0, 16], [16, 48]]) {
    box(u, v, 4, 12, 4, '#39406b');
    g.fillStyle = '#23263f';
    g.fillRect(u, v + 13, 16, 3);
  }
  return c;
}

export function loadImage(url) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Immagine non leggibile'));
    img.src = url;
  });
}

/** Porta qualsiasi skin a 64×64, convertendo quelle vecchie 64×32. */
export function toCanvas(img) {
  const w = img.naturalWidth || img.width;
  const h = img.naturalHeight || img.height;
  if (w < 64 || w % 64 !== 0 || !(w === h || w === h * 2)) {
    throw new Error(`Questa immagine è ${w}×${h}: una skin deve essere 64×64`);
  }
  const c = document.createElement('canvas');
  c.width = c.height = 64;
  const g = c.getContext('2d', { willReadFrequently: true });
  g.imageSmoothingEnabled = false;
  g.drawImage(img, 0, 0, 64, w === h ? 64 : 32);
  if (w !== h) mirrorLimbs(g);
  return c;
}

/** Le stesse copie specchiate che fa Minecraft: braccio e gamba sinistri dai destri. */
function mirrorLimbs(g) {
  const copies = [
    [4, 16, 16, 32, 4, 4], [8, 16, 16, 32, 4, 4], [0, 20, 24, 32, 4, 12], [4, 20, 16, 32, 4, 12],
    [8, 20, 8, 32, 4, 12], [12, 20, 16, 32, 4, 12], [44, 16, -8, 32, 4, 4], [48, 16, -8, 32, 4, 4],
    [40, 20, 0, 32, 4, 12], [44, 20, -8, 32, 4, 12], [48, 20, -16, 32, 4, 12], [52, 20, -8, 32, 4, 12],
  ];
  for (const [x, y, dx, dy, w, h] of copies) {
    const src = g.getImageData(x, y, w, h);
    const out = g.createImageData(w, h);
    for (let row = 0; row < h; row++) {
      for (let col = 0; col < w; col++) {
        const s = (row * w + col) * 4;
        out.data.set(src.data.subarray(s, s + 4), (row * w + (w - 1 - col)) * 4);
      }
    }
    g.putImageData(out, x + dx, y + dy);
  }
}

/**
 * Un JPEG (come le foto di WhatsApp) non conosce la trasparenza: riempie i vuoti
 * di bianco o di nero, e in gioco diventerebbero un guscio intorno al personaggio.
 * Il colore del riempimento si legge dove una skin non disegna mai niente.
 * Torna `true` se c'era qualcosa da ricostruire.
 */
export function restoreHoles(canvas) {
  const g = canvas.getContext('2d', { willReadFrequently: true });
  const image = g.getImageData(0, 0, 64, 64);
  const { data } = image;
  const pixels = (areas) => areas.flatMap(([x, y, w, h]) => Array.from({ length: w * h }, (_, i) => ((y + Math.floor(i / w)) * 64 + x + (i % w)) * 4));
  if (pixels([[0, 0, 64, 32]]).some((i) => data[i + 3] < 255)) return false;

  const unused = pixels([[0, 0, 8, 8], [24, 0, 16, 8], [56, 0, 8, 8], [56, 16, 8, 16]]);
  const fill = [0, 1, 2].map((c) => unused.map((i) => data[i + c]).sort((a, b) => a - b)[unused.length >> 1]);
  const luma = (r, gr, b) => 0.299 * r + 0.587 * gr + 0.114 * b;
  // Il JPEG sbava i colori molto più della luminosità: le due soglie sono diverse.
  const empty = (i) => Math.abs(luma(data[i], data[i + 1], data[i + 2]) - luma(...fill)) < 20
    && fill.every((v, c) => Math.abs(data[i + c] - v) < 60);
  // Se lì c'è un disegno vero, non è un riempimento.
  if (unused.filter(empty).length < unused.length * 0.9) return false;

  const clear = (list) => list.forEach((i) => data.fill(0, i, i + 4));
  // Il secondo strato: cappello, giacca, maniche e pantaloni.
  clear(pixels([[32, 0, 32, 16], [0, 32, 56, 16], [0, 48, 16, 16], [48, 48, 16, 16]]).filter(empty));
  // Le colonne che restano vuote quando le braccia sono sottili.
  const gap = pixels([[50, 16, 2, 4], [54, 20, 2, 12]]);
  if (gap.every(empty)) clear(gap);
  g.putImageData(image, 0, 0);
  return true;
}

/** Braccia sottili? Nelle skin "slim" quella colonna del braccio è vuota. */
export function isSlim(canvas) {
  return canvas.getContext('2d', { willReadFrequently: true }).getImageData(54, 20, 1, 12).data[3] === 0;
}

/** Il volto come immagine 8×8 (con capelli e accessori del secondo strato). */
export function face(canvas) {
  const c = document.createElement('canvas');
  c.width = c.height = 8;
  const g = c.getContext('2d');
  g.drawImage(canvas, 8, 8, 8, 8, 0, 0, 8, 8);
  g.drawImage(canvas, 40, 8, 8, 8, 0, 0, 8, 8);
  return c.toDataURL();
}
