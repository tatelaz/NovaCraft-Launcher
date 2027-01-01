// Il personaggio: scatole con la texture della skin, animate a mano.

/** Più grande del vero: sull'isola deve essere il protagonista. */
export const PLAYER_SCALE = 1.62;

// nome, angolo minimo, dimensioni (in pixel skin), uv base, uv secondo strato, perno
const parts = (slim) => {
  const a = slim ? 3 : 4;
  return [
    { id: 'head', o: [-4, 24, -4], s: [8, 8, 8], uv: [0, 0], over: [32, 0], grow: 0.5, pivot: [0, 24, 0] },
    { id: 'body', o: [-4, 12, -2], s: [8, 12, 4], uv: [16, 16], over: [16, 32], grow: 0.25, pivot: [0, 12, 0] },
    { id: 'armR', o: [-4 - a, 12, -2], s: [a, 12, 4], uv: [40, 16], over: [40, 32], grow: 0.25, pivot: [-5, 22, 0] },
    { id: 'armL', o: [4, 12, -2], s: [a, 12, 4], uv: [32, 48], over: [48, 48], grow: 0.25, pivot: [5, 22, 0] },
    { id: 'legR', o: [-4, 0, -2], s: [4, 12, 4], uv: [0, 16], over: [0, 32], grow: 0.24, pivot: [-2, 12, 0] },
    { id: 'legL', o: [0, 0, -2], s: [4, 12, 4], uv: [16, 48], over: [0, 48], grow: 0.24, pivot: [2, 12, 0] },
  ];
};

const out = new Float32Array(6 * 2 * 36 * 11);

function rotation(rx, ry, rz) {
  const [cx, sx, cy, sy, cz, sz] = [Math.cos(rx), Math.sin(rx), Math.cos(ry), Math.sin(ry), Math.cos(rz), Math.sin(rz)];
  // Z · Y · X
  return [
    cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx,
    sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx,
    -sy, cy * sx, cy * cx,
  ];
}
const mul = (m, v) => [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]];

export function buildPlayer({ at, time, look, face, slim, hop, wave, scale = PLAYER_SCALE }) {
  const PX = scale / 16;
  const t = time * 0.001;
  const breathe = Math.sin(t * 1.7);
  const pose = {
    head: [look[1] * 0.6 - 0.04, look[0], 0],
    body: [0, 0, 0],
    armR: [Math.sin(t * 1.1) * 0.05, 0, -0.06 - breathe * 0.025],
    armL: [-Math.sin(t * 1.1) * 0.05, 0, 0.06 + breathe * 0.025],
    legR: [0, 0, 0],
    legL: [0, 0, 0],
  };
  if (wave > 0) pose.armR = [0, 0, -2.55 + Math.sin(t * 13) * 0.28 * wave];
  if (hop > 0) {
    pose.armR = [0, 0, -0.5 * hop - 0.06];
    pose.armL = [0, 0, 0.5 * hop + 0.06];
  }
  const turn = rotation(0, face, 0);
  let k = 0;

  for (const p of parts(slim)) {
    const m = rotation(...pose[p.id]);
    for (const layer of [0, 1]) {
      const g = layer ? p.grow : 0;
      const [u0, v0] = layer ? p.over : p.uv;
      const [w, h, d] = p.s;
      const lo = p.o.map((c) => c - g);
      const hi = p.o.map((c, i) => c + p.s[i] + g);
      const corner = (x, y, z) => {
        const local = mul(m, [(x ? hi[0] : lo[0]) - p.pivot[0], (y ? hi[1] : lo[1]) - p.pivot[1], (z ? hi[2] : lo[2]) - p.pivot[2]]);
        return mul(turn, [(local[0] + p.pivot[0]) * PX, (local[1] + p.pivot[1] + hop * 14) * PX, (local[2] + p.pivot[2]) * PX]);
      };
      // [normale, 4 angoli in ordine: alto-sx, alto-dx, basso-dx, basso-sx, rettangolo uv]
      const faces = [
        [[0, 0, 1], [[0, 1, 1], [1, 1, 1], [1, 0, 1], [0, 0, 1]], [u0 + d, v0 + d, w, h]],
        [[0, 0, -1], [[1, 1, 0], [0, 1, 0], [0, 0, 0], [1, 0, 0]], [u0 + d + w + d, v0 + d, w, h]],
        [[-1, 0, 0], [[0, 1, 0], [0, 1, 1], [0, 0, 1], [0, 0, 0]], [u0, v0 + d, d, h]],
        [[1, 0, 0], [[1, 1, 1], [1, 1, 0], [1, 0, 0], [1, 0, 1]], [u0 + d + w, v0 + d, d, h]],
        [[0, 1, 0], [[0, 1, 0], [1, 1, 0], [1, 1, 1], [0, 1, 1]], [u0 + d, v0, w, d]],
        [[0, -1, 0], [[0, 0, 1], [1, 0, 1], [1, 0, 0], [0, 0, 0]], [u0 + d + w, v0, w, d]],
      ];
      for (const [n, cs, [fu, fv, fw, fh]] of faces) {
        const nn = mul(turn, mul(m, n));
        const ps = cs.map((c) => corner(...c));
        const uv = [[fu, fv], [fu + fw, fv], [fu + fw, fv + fh], [fu, fv + fh]];
        for (const i of [0, 3, 2, 0, 2, 1]) {
          out[k++] = ps[i][0] + at[0];
          out[k++] = ps[i][1] + at[1];
          out[k++] = ps[i][2] + at[2];
          out[k++] = nn[0];
          out[k++] = nn[1];
          out[k++] = nn[2];
          out[k++] = uv[i][0] / 64;
          out[k++] = uv[i][1] / 64;
          k += 3; // tinta (non usata con la skin)
        }
      }
    }
  }
  return out;
}
