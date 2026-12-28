// La scena dietro all'interfaccia: cielo, isola e personaggio.
//
// Regola d'oro: si disegna solo quando c'è qualcosa da vedere. Con la finestra
// in secondo piano, in un'altra schermata o mentre si gioca, qui non gira nulla.

import { Engine } from './world/engine.js';
import { BIOMES } from './world/islands.js';
import { PLAYER_SCALE } from './world/player.js';
import { currentPhase, SKIES, Sky } from './world/sky.js';
import { defaultSkin, isSlim } from './world/skin.js';

const FRAME_MS = 33; // 30 fotogrammi al secondo bastano, e consumano la metà
const MAX_RATIO = 1.5;

const root = document.documentElement;
const ease = (from, to, k) => (Math.abs(to - from) < 0.0008 ? to : from + (to - from) * k);

/** La tinta dell'isola come colore di luce (rosso, verde, blu da 0 a 1). */
function beamColor(hue) {
  const h = (hue * Math.PI) / 180;
  const [L, a, b] = [0.85, 0.16 * Math.cos(h), 0.16 * Math.sin(h)];
  const l = (L + 0.3963 * a + 0.2158 * b) ** 3;
  const m = (L - 0.1056 * a - 0.0639 * b) ** 3;
  const s = (L - 0.0894 * a - 1.2915 * b) ** 3;
  const rgb = [4.0767 * l - 3.3077 * m + 0.231 * s, -1.2684 * l + 2.6098 * m - 0.3413 * s, -0.0042 * l - 0.7034 * m + 1.7076 * s];
  return rgb.map((v) => Math.sqrt(Math.max(0, Math.min(1, v))));
}

class Scene {
  init(skyCanvas, worldCanvas) {
    this.sky = new Sky(skyCanvas);
    this.canvas = worldCanvas;
    this.home = true;
    this.motion = true;
    this.quiet = false; // gioco in corso: tutto fermo
    this.sheet = false;
    this.build = 1;
    this.buildTarget = 1;
    this.blend = 0;
    this.view = 'island';
    this.off = 0; // quanto l'inquadratura fa posto al pannello laterale
    this.spin = 0;
    this.lastCloud = 0;
    this.beam = 0; // fascio di luce: 1 = server acceso
    this.names = [];
    this.tags = document.createElement('div');
    this.tags.id = 'tags';
    worldCanvas.after(this.tags);
    try {
      this.engine = new Engine(worldCanvas);
      this.engine.onRestore = () => this.wake();
      this.setSkin(defaultSkin());
    } catch (e) {
      // Senza accelerazione grafica il launcher funziona lo stesso, solo senza isola.
      console.error('Isola 3D non disponibile:', e);
      root.classList.add('no-3d');
    }
    this.#pointer();
    const wake = () => this.wake();
    window.addEventListener('focus', wake);
    document.addEventListener('visibilitychange', wake);
    new ResizeObserver(() => this.resize()).observe(document.body);
    this.resize();
    setInterval(() => this.refreshPhase(), 60000);
  }

  // ---------- Ora del giorno e colori ----------

  setSky(setting) {
    this.skySetting = setting;
    this.refreshPhase();
  }

  refreshPhase() {
    if (!this.profile) return;
    const biome = BIOMES[this.profile.biome] || BIOMES.plains;
    const phase = currentPhase(this.skySetting, biome.sky);
    const { tone, hue } = SKIES[phase];
    root.dataset.tone = tone;
    root.style.setProperty('--sky', hue);
    root.style.setProperty('--hue', biome.hue);
    if (this.engine) this.engine.beamColor = beamColor(biome.hue);
    if (phase !== this.phase) {
      this.phase = phase;
      this.sky.setPhase(phase);
      this.engine?.setPhase(phase);
      this.onPhase?.(phase);
    }
    this.wake();
  }

  // ---------- Isola ----------

  /** Mostra l'isola di un profilo. Cambiandola, il giocatore salta e il mondo gli cambia sotto i piedi. */
  show(profile, { instant = false } = {}) {
    const same = this.profile && this.profile.biome === profile.biome && this.profile.seed === profile.seed;
    // Una copia: se l'originale cambiasse, il confronto qui sopra non se ne accorgerebbe.
    this.profile = { biome: profile.biome, seed: profile.seed };
    if (same || !this.engine) return this.refreshPhase();
    if (instant || !this.engine.baked || !this.home) return this.#land();
    this.swap = { t: performance.now(), done: false };
    this.wake();
  }

  /** Isola e cielo nuovi subito, senza salto: serve quando nessuno sta guardando l'isola. */
  #land() {
    this.swap = null;
    this.refreshPhase();
    this.engine.setIsland(this.profile.biome, this.profile.seed);
    this.wake();
  }

  /** Avanzamento della costruzione, da 0 a 1; `null` = isola completa. */
  setBuild(fraction) {
    this.buildTarget = fraction === null ? 1 : 0.06 + 0.94 * Math.max(0, Math.min(1, fraction));
    this.wake();
  }

  setSkin(canvas) {
    this.engine?.setSkin(canvas, isSlim(canvas));
    this.wake();
  }

  /** 'island' oppure 'player' (il personaggio da vicino). */
  setView(view) {
    this.view = view;
    document.body.classList.toggle('close-up', view === 'player');
    this.wake();
  }

  /** Un pannello laterale è aperto: l'isola si sposta per restare visibile. */
  setSheet(open) {
    this.sheet = open;
    this.wake();
  }

  setHome(home) {
    this.home = home;
    this.canvas.classList.toggle('away', !home);
    this.tags.hidden = !home;
    // Un salto a metà resterebbe in sospeso, e il cielo cambierebbe da solo più tardi.
    if (!home && this.swap && !this.swap.done) this.#land();
    this.wake();
  }

  setMotion(motion) {
    this.motion = motion && !matchMedia('(prefers-reduced-motion: reduce)').matches;
    this.wake();
  }

  setQuiet(quiet) {
    this.quiet = quiet;
    this.wake();
  }

  /**
   * Un server: acceso ha il fascio di luce, e chi c'è dentro sta sull'isola.
   * `guests` = [{ name, skin, slim }]; `host` = il nome di chi ospita, se è dentro.
   */
  setServer({ on = false, guests = [], host = '' } = {}) {
    if (!this.engine) return;
    this.beamTarget = on ? 1 : 0;
    this.host = host;
    this.engine.setGuests(guests);
    this.wake();
  }

  /** Le targhette coi nomi seguono i personaggi, come in gioco. */
  #drawTags() {
    const { engine } = this;
    const show = this.home && this.view === 'island' && this.build > 0.95 && !this.swap;
    const people = !show ? [] : [
      ...(this.host && engine.guests.length ? [{ name: this.host, at: engine.baked.spawn }] : []),
      ...engine.guestSpots(),
    ];
    while (this.tags.children.length > people.length) this.tags.lastChild.remove();
    people.forEach((p, i) => {
      const el = this.tags.children[i] || this.tags.appendChild(document.createElement('span'));
      if (el.textContent !== p.name) el.textContent = p.name;
      const [x, y] = engine.project([p.at[0], p.at[1] + 2.28 * PLAYER_SCALE, p.at[2]]);
      el.style.transform = `translate(-50%, -100%) translate(${(x * innerWidth).toFixed(1)}px, ${(y * innerHeight).toFixed(1)}px)`;
    });
  }

  greet() {
    this.waveUntil = performance.now() + 1900;
    this.wake();
  }

  hop() {
    this.hopAt = performance.now();
    this.wake();
  }

  // ---------- Disegno ----------

  resize() {
    const { innerWidth: w, innerHeight: h } = window;
    this.sky.resize(w, h);
    this.engine?.resize(w, h, Math.min(MAX_RATIO, devicePixelRatio));
    this.wake();
  }

  #layout() {
    const { innerWidth: w, innerHeight: h } = window;
    // L'isola sta nello spazio libero a destra dei testi e sopra la barra delle isole.
    const left = 0.4;
    const x = (left + 1) / 2 + 0.005;
    const top = 62 / h;
    const bottom = (this.off > 0.5 ? 40 : 168) / h;
    const room = 1 - top - bottom;
    this.engine.frame = {
      island: [x + 0.02 * this.off, top + room / 2, Math.min(0.6, (w * 0.62) / w), room * 0.99],
      player: [x, 0.53, 0.4, 0.5],
    };
  }

  /** Riaccende il disegno se serve (e almeno un fotogramma lo fa sempre). */
  wake() {
    if (!this.running) {
      this.running = true;
      requestAnimationFrame((t) => this.#frame(t));
    }
  }

  #frame(now) {
    this.running = false;
    const { engine } = this;
    if (document.hidden) return;

    const alive = this.motion && this.home && !this.quiet && document.hasFocus();
    let moving = false;

    if (this.motion && !this.quiet && document.hasFocus() && now - this.lastCloud > 900) {
      this.lastCloud = now;
      this.sky.step();
    }

    if (engine?.baked && this.home) {
      // Le animazioni seguono il tempo vero: stessa durata anche se i fotogrammi sono pochi.
      const frames = Math.min(8, Math.max(0.5, (now - (this.prev || now - FRAME_MS)) / FRAME_MS));
      this.prev = now;
      const step = (from, to, k) => (this.motion ? ease(from, to, 1 - Math.pow(1 - k, frames)) : to);

      if (this.swap) {
        const t = this.motion ? now - this.swap.t : 1e9;
        engine.hop = Math.max(0, t < 780 ? Math.sin((t / 780) * Math.PI) : 0);
        if (!this.swap.done) {
          this.build = Math.max(0.0, 1 - t / 260);
          if (t >= 260) {
            this.swap.done = true;
            engine.setIsland(this.profile.biome, this.profile.seed);
            this.refreshPhase();
          }
        } else {
          this.build = step(this.build, this.buildTarget, 0.075);
          if (t > 780 && this.build === this.buildTarget) this.swap = null;
        }
        moving = true;
      } else {
        this.build = step(this.build, this.buildTarget, 0.09);
        const t = now - (this.hopAt || -1e9);
        engine.hop = t < 520 && this.motion ? Math.sin((t / 520) * Math.PI) * 0.75 : 0;
        if (t < 520) moving = true;
      }
      this.blend = step(this.blend, this.view === 'player' ? 1 : 0, 0.11);
      this.off = step(this.off, this.sheet ? 1 : 0, 0.13);
      this.beam = step(this.beam, this.beamTarget || 0, 0.1);
      engine.beam = this.beam * Math.min(1, this.build);
      if (!this.dragging && Math.abs(this.spin) > 0.0004) {
        engine.yaw += this.spin;
        this.spin *= 0.92;
        moving = true;
      }
      engine.wave = now < (this.waveUntil || 0) ? 1 : 0;
      engine.build = this.build;
      engine.blend = this.blend;
      engine.still = !this.motion;
      if (this.lookTo) {
        engine.look = engine.look.map((v, i) => step(v, this.lookTo[i], 0.16));
        moving ||= engine.look.some((v, i) => v !== this.lookTo[i]);
      }
      moving ||= this.beam !== (this.beamTarget || 0) || this.build !== this.buildTarget || this.blend !== (this.view === 'player' ? 1 : 0) || this.off !== (this.sheet ? 1 : 0) || engine.wave > 0 || this.dragging;
      this.#layout();
      engine.render(now);
      this.#drawTags();
    }

    if (alive || (moving && this.home)) {
      this.running = true;
      // Il timer lascia dormire la scheda video fra un fotogramma e l'altro.
      setTimeout(() => requestAnimationFrame((t) => this.#frame(t)), FRAME_MS - 8);
    } else if (this.motion && !this.quiet && document.hasFocus()) {
      // Altre schermate: si muovono solo le nuvole, un passo al secondo.
      clearTimeout(this.slow);
      this.slow = setTimeout(() => this.wake(), 1000);
    }
  }

  // ---------- Mouse ----------

  /** Riquadro del personaggio sullo schermo. */
  playerBox() {
    const { engine } = this;
    if (!engine?.baked) return null;
    const [x, y, z] = engine.baked.spawn;
    const [cx, bottom] = engine.project([x, y, z]);
    const [, top] = engine.project([x, y + 2.05 * PLAYER_SCALE, z]);
    const tall = (bottom - top) * innerHeight;
    return { x: cx * innerWidth, top: top * innerHeight, bottom: bottom * innerHeight, half: tall * 0.3 };
  }

  #overPlayer(e) {
    const b = this.playerBox();
    return b && Math.abs(e.clientX - b.x) < b.half && e.clientY > b.top && e.clientY < b.bottom;
  }

  #pointer() {
    const { canvas } = this;
    let start = null;
    canvas.addEventListener('pointerdown', (e) => {
      if (!this.engine) return;
      start = { x: e.clientX, y: e.clientY, player: this.#overPlayer(e) };
      this.dragging = true;
      this.last = e.clientX;
      this.lastY = e.clientY;
      canvas.setPointerCapture(e.pointerId);
      this.wake();
    });
    canvas.addEventListener('pointermove', (e) => {
      if (!this.dragging) {
        canvas.classList.toggle('on-player', !!this.#overPlayer(e) && this.view === 'island');
        return;
      }
      this.spin = -(e.clientX - this.last) * 0.0075;
      this.engine.yaw += this.spin;
      this.engine.pitchOffset = Math.max(-0.22, Math.min(0.5, this.engine.pitchOffset + (e.clientY - this.lastY) * 0.004));
      this.last = e.clientX;
      this.lastY = e.clientY;
    });
    const end = (e) => {
      if (!this.dragging) return;
      this.dragging = false;
      const still = start && Math.hypot(e.clientX - start.x, e.clientY - start.y) < 5;
      if (still && start.player && this.view === 'island') this.onPlayerClick?.();
      start = null;
      this.wake();
    };
    canvas.addEventListener('pointerup', end);
    canvas.addEventListener('pointercancel', end);

    // Il personaggio segue il puntatore con lo sguardo.
    window.addEventListener('pointermove', (e) => {
      if (!this.home || !this.motion) return;
      const b = this.playerBox();
      if (!b) return;
      const turn = this.engine.yaw - Math.PI / 4;
      const x = Math.max(-1, Math.min(1, (e.clientX - b.x) / (innerWidth * 0.5)));
      const y = Math.max(-1, Math.min(1, (e.clientY - b.top) / (innerHeight * 0.6)));
      this.lookTo = [Math.max(-1.1, Math.min(1.1, x * 0.95 + turn * 0.4)), y * 0.8];
      this.wake();
    });
  }
}

export const scene = new Scene();

// ---------- Miniature ----------

const thumbs = new Map();
let painter = null;
let queue = Promise.resolve();

/** Una miniatura dell'isola (immagine), disegnata una volta e poi ricordata. */
export function thumbnail(biome, seed) {
  const phase = scene.phase || 'day';
  const own = BIOMES[biome]?.sky;
  const light = own || (phase === 'nether' || phase === 'end' ? 'day' : phase);
  const key = `${biome}:${seed}:${light}`;
  if (!thumbs.has(key)) {
    // Una alla volta, lasciando respirare l'interfaccia fra l'una e l'altra.
    const job = queue.then(() => new Promise((r) => setTimeout(r, 0))).then(() => paint(biome, seed, light));
    queue = job.catch(() => {});
    thumbs.set(key, job);
    job.catch(() => thumbs.delete(key));
  }
  return thumbs.get(key);
}

function paint(biome, seed, light) {
  if (!painter) {
    painter = { canvas: document.createElement('canvas') };
    painter.engine = new Engine(painter.canvas);
    painter.engine.showPlayer = false;
    painter.engine.still = true;
    painter.engine.frame.island = [0.5, 0.5, 0.98, 0.98];
    painter.engine.resize(248, 208);
  }
  clearTimeout(painter.timer);
  painter.engine.phase = light;
  painter.engine.biome = null;
  painter.engine.setIsland(biome, seed);
  painter.engine.render(0);
  return new Promise((resolve, reject) => {
    painter.canvas.toBlob((blob) => {
      // Finite le miniature, si restituisce tutta la memoria della scheda video.
      painter.timer = setTimeout(() => {
        painter.engine.dispose();
        painter = null;
      }, 1500);
      if (blob) resolve(URL.createObjectURL(blob));
      else reject(new Error('miniatura non riuscita'));
    }, 'image/webp', 0.92);
  });
}

/** Riempie un <img> con la miniatura di un'isola. */
export function thumbInto(img, biome, seed) {
  img.dataset.want = `${biome}:${seed}`;
  thumbnail(biome, seed).then(
    (url) => {
      if (img.dataset.want === `${biome}:${seed}`) img.src = url;
    },
    () => {}
  );
  return img;
}
