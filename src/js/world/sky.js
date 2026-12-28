// Il cielo: un piccolo dipinto a pixel (un quarto della risoluzione), con le
// fasce di colore mescolate a scacchiera come nei giochi di una volta.
// Si ridipinge solo quando serve; le nuvole avanzano di un pixel al secondo.

import { rng } from './islands.js';

const PX = 4;

/** Per ogni momento: colori dall'alto in basso, tono dell'interfaccia e tinta dei pannelli. */
export const SKIES = {
  dawn: { tone: 'light', hue: 25, stops: ['#8ea9de', '#b9bbe4', '#f2c6c0', '#ffdcb0', '#ffe9c9'], cloud: '#fff1e6', shade: '#f3c9c4', body: ['#fff3c4', '#ffe08a'], at: [0.13, 0.74] },
  day: { tone: 'light', hue: 235, stops: ['#5aa9e6', '#7fc0ef', '#a6d6f5', '#c9e8f8', '#e3f4fa'], cloud: '#ffffff', shade: '#d3e8f5', body: ['#fffbe0', '#fff0a3'], at: [0.87, 0.12] },
  sunset: { tone: 'dark', hue: 325, stops: ['#262457', '#46306f', '#7c3f7a', '#bd5a72', '#ee8a5e'], cloud: '#c9668a', shade: '#8b4680', body: ['#ffd98a', '#ff9e5c'], at: [0.42, 0.79], stars: 40 },
  night: { tone: 'dark', hue: 268, stops: ['#0a0f2b', '#101a42', '#1b2a5c', '#294078', '#3c5a92'], cloud: '#2c4078', shade: '#213263', body: ['#f4f1dc', '#d5d2bd'], at: [0.87, 0.12], stars: 210, moon: true },
  nether: { tone: 'dark', hue: 22, stops: ['#1d070c', '#360d14', '#561a1c', '#7b2a20', '#a5452a'], cloud: '#5e1f20', shade: '#451518', embers: 60 },
  end: { tone: 'dark', hue: 305, stops: ['#0a0612', '#150c25', '#22143a', '#30204f', '#432e66'], cloud: '#2d1c48', shade: '#231538', stars: 190 },
};

const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5].map((v) => (v + 0.5) / 16);

const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));

/** Che momento della giornata è adesso? */
export function currentPhase(setting, biomeSky) {
  if (biomeSky) return biomeSky;
  if (setting && setting !== 'auto') return setting;
  const hour = new Date().getHours() + new Date().getMinutes() / 60;
  if (hour >= 5.5 && hour < 8) return 'dawn';
  if (hour >= 8 && hour < 17.5) return 'day';
  if (hour >= 17.5 && hour < 20) return 'sunset';
  return 'night';
}

export class Sky {
  constructor(canvas) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d', { alpha: false });
    this.base = document.createElement('canvas');
    this.drift = 0;
  }

  resize(w, h) {
    this.w = Math.ceil(w / PX);
    this.h = Math.ceil(h / PX);
    this.canvas.width = this.base.width = this.w;
    this.canvas.height = this.base.height = this.h;
    this.#paintBase();
    this.draw();
  }

  setPhase(phase) {
    if (this.phase === phase) return;
    this.phase = phase;
    if (this.w) {
      this.#paintBase();
      this.draw();
    }
  }

  #paintBase() {
    const { w, h } = this;
    const sky = SKIES[this.phase];
    if (!sky || !w) return;
    const ctx = this.base.getContext('2d', { alpha: false });
    const img = ctx.createImageData(w, h);
    // Tante fasce sottili fra un colore e l'altro, unite dalla scacchiera.
    const BANDS = 15;
    const stops = sky.stops.map(rgb);
    const band = Array.from({ length: BANDS + 1 }, (_, i) => {
      const t = (i / BANDS) * (stops.length - 1);
      const k = Math.min(stops.length - 2, Math.floor(t));
      return stops[k].map((c, a) => c + (stops[k + 1][a] - c) * (t - k));
    });
    for (let y = 0; y < h; y++) {
      const f = (y / h) * BANDS;
      const i = Math.floor(f);
      // La scacchiera solo vicino al confine: le fasce restano calme sotto i testi.
      const mix = Math.max(0, Math.min(1, (f - i - 0.5) * 2));
      for (let x = 0; x < w; x++) {
        const c = band[mix > BAYER[(x & 3) + (y & 3) * 4] ? i + 1 : i];
        const o = (x + y * w) * 4;
        img.data[o] = c[0];
        img.data[o + 1] = c[1];
        img.data[o + 2] = c[2];
        img.data[o + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);

    const r = rng(99);
    for (let i = 0; i < (sky.stars || 0); i++) {
      const y = Math.pow(r(), 1.5) * h * 0.8;
      ctx.globalAlpha = (0.35 + r() * 0.65) * (1 - y / h);
      ctx.fillStyle = r() < 0.2 ? '#ffe9b8' : '#ffffff';
      const x = Math.floor(r() * w);
      // Dove stanno i testi il cielo resta quasi vuoto, così si leggono bene.
      if (y < 15 || (x < w * 0.46 && y < h * 0.62 && r() < 0.97)) continue;
      ctx.fillRect(x, Math.floor(y), 1, 1);
      if (r() < 0.07) {
        ctx.globalAlpha *= 0.45;
        ctx.fillRect(x - 1, Math.floor(y), 3, 1);
        ctx.fillRect(x, Math.floor(y) - 1, 1, 3);
      }
    }
    ctx.fillStyle = '#ff8b45';
    for (let i = 0; i < (sky.embers || 0); i++) {
      ctx.globalAlpha = 0.25 + r() * 0.6;
      const x = Math.floor(r() * w);
      const y = Math.floor(r() * h);
      if (x > w * 0.46 || y > h * 0.62 || r() < 0.12) ctx.fillRect(x, y, 1, 1);
    }
    ctx.globalAlpha = 1;

    // Sole o luna, quadrati come si deve.
    if (sky.body) {
      const s = 17;
      const x = Math.floor(w * sky.at[0]);
      const y = Math.floor(h * sky.at[1]);
      if (!sky.moon) {
        ctx.fillStyle = sky.body[0];
        ctx.globalAlpha = 0.16;
        ctx.fillRect(x - 5, y - 5, s + 10, s + 10);
        ctx.fillRect(x - 11, y - 11, s + 22, s + 22);
        ctx.globalAlpha = 1;
      }
      ctx.fillStyle = sky.body[0];
      ctx.fillRect(x, y, s, s);
      ctx.fillStyle = sky.body[1];
      if (sky.moon) {
        for (const [a, b, c, d] of [[3, 3, 4, 4], [10, 5, 3, 3], [5, 10, 5, 4], [12, 11, 2, 2]]) ctx.fillRect(x + a, y + b, c, d);
      } else {
        ctx.fillRect(x, y + s - 3, s, 3);
        ctx.fillRect(x + s - 3, y, 3, s);
      }
    }
  }

  /** Cielo + nuvole nella posizione attuale. */
  draw() {
    const { ctx, w, h } = this;
    const sky = SKIES[this.phase];
    if (!sky || !w) return;
    ctx.drawImage(this.base, 0, 0);
    const r = rng(41);
    const n = Math.ceil(w / 48);
    for (let i = 0; i < n; i++) {
      const far = i % 3 === 0;
      const cw = Math.floor((far ? 18 : 30) + r() * 26);
      const y = Math.floor(h * (0.62 + r() * 0.2)); // sotto ai testi, mai dietro
      const speed = far ? 0.5 : 1;
      const x = Math.floor(((r() * (w + 80) + this.drift * speed) % (w + 80)) - 70);
      ctx.globalAlpha = far ? 0.45 : 0.85;
      ctx.fillStyle = sky.shade;
      ctx.fillRect(x, y + 5, cw, 3);
      ctx.fillStyle = sky.cloud;
      ctx.fillRect(x, y + 2, cw, 4);
      ctx.fillRect(x + 4, y - 1, Math.floor(cw * 0.55), 4);
      ctx.fillRect(x + Math.floor(cw * 0.3), y - 3, Math.floor(cw * 0.28), 3);
    }
    ctx.globalAlpha = 1;
  }

  /** Un passo avanti delle nuvole. */
  step() {
    this.drift += 1;
    this.draw();
  }
}
