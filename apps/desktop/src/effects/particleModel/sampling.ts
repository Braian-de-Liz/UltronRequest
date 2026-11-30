import * as THREE from 'three';
import { MeshSurfaceSampler } from 'three/examples/jsm/math/MeshSurfaceSampler.js';
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';

/** Tom das peças sem tom próprio (e de modelos .glb). */
export const DEFAULT_TONE = 0.6;

/** Lado da textura de simulação: 320² = 102.400 partículas. */
export const SIM_SIZE = 320;
export const PARTICLE_COUNT = SIM_SIZE * SIM_SIZE;

/** Raio que o modelo ocupa depois de normalizado, em unidades de mundo. */
export const MODEL_RADIUS = 1.7;

export interface SampledModel {
  /** RGBA por partícula: posição alvo (xyz) e semente aleatória (w). */
  targets: Float32Array;
  /** Normal da superfície em cada ponto, para iluminar a nuvem. */
  normals: Float32Array;
  /** Tom de cada ponto, de 0 (quase preto) a 1 (vermelho de destaque). */
  tones: Float32Array;
  /**
   * Forma viva: `targets` não guarda posições, e sim parâmetros (peça,
   * ângulo, deslocamento, semente) que o shader transforma em posição a cada
   * quadro. Usado pelo núcleo neural.
   */
  procedural?: boolean;
}

/** PRNG determinístico, para o modelo sair igual em todo carregamento. */
export function mulberry32(seed: number): () => number {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * Espalha `count` pontos pela superfície da geometria, com densidade
 * proporcional à área, e normaliza o resultado: centrado na origem e com raio
 * `MODEL_RADIUS`.
 */
export function sampleGeometry(
  geometry: THREE.BufferGeometry,
  count = PARTICLE_COUNT,
  random: () => number = mulberry32(7),
): SampledModel {
  const mesh = new THREE.Mesh(geometry);
  const sampler = new MeshSurfaceSampler(mesh);
  // Existe no JS do three, mas falta nos tipos de @types/three 0.174.
  (sampler as unknown as { setRandomGenerator: (fn: () => number) => void }).setRandomGenerator(random);
  sampler.build();
  const targets = new Float32Array(count * 4);
  const normals = new Float32Array(count * 3);
  const tones = new Float32Array(count).fill(DEFAULT_TONE);
  const hasTone = Boolean(geometry.getAttribute('color'));
  const p = new THREE.Vector3();
  const n = new THREE.Vector3();
  const c = new THREE.Color();
  const min = new THREE.Vector3(Infinity, Infinity, Infinity);
  const max = new THREE.Vector3(-Infinity, -Infinity, -Infinity);

  for (let i = 0; i < count; i++) {
    sampler.sample(p, n, c);
    if (hasTone) tones[i] = c.r;
    targets[i * 4] = p.x;
    targets[i * 4 + 1] = p.y;
    targets[i * 4 + 2] = p.z;
    targets[i * 4 + 3] = random();
    normals[i * 3] = n.x;
    normals[i * 3 + 1] = n.y;
    normals[i * 3 + 2] = n.z;
    min.min(p);
    max.max(p);
  }

  const center = min.clone().add(max).multiplyScalar(0.5);
  let radius = 0;
  for (let i = 0; i < count; i++) {
    const dx = targets[i * 4] - center.x;
    const dy = targets[i * 4 + 1] - center.y;
    const dz = targets[i * 4 + 2] - center.z;
    radius = Math.max(radius, dx * dx + dy * dy + dz * dz);
  }
  const scale = radius > 0 ? MODEL_RADIUS / Math.sqrt(radius) : 1;
  for (let i = 0; i < count; i++) {
    targets[i * 4] = (targets[i * 4] - center.x) * scale;
    targets[i * 4 + 1] = (targets[i * 4 + 1] - center.y) * scale;
    targets[i * 4 + 2] = (targets[i * 4 + 2] - center.z) * scale;
  }
  return { targets, normals, tones };
}

/**
 * Junta todas as malhas de uma cena (ex.: um .glb) numa geometria só, com as
 * transformações aplicadas. Devolve `null` se não houver malha.
 */
export function geometryFromObject(root: THREE.Object3D): THREE.BufferGeometry | null {
  root.updateMatrixWorld(true);
  const parts: THREE.BufferGeometry[] = [];
  root.traverse((obj) => {
    const mesh = obj as THREE.Mesh;
    if (!mesh.isMesh || !mesh.geometry?.getAttribute('position')) return;
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', mesh.geometry.getAttribute('position').clone());
    if (mesh.geometry.index) g.setIndex(mesh.geometry.index.clone());
    g.applyMatrix4(mesh.matrixWorld);
    parts.push(flat(g));
  });
  if (parts.length === 0) return null;
  const merged = parts.length === 1 ? parts[0] : mergeGeometries(parts, false);
  if (!merged) return null;
  merged.computeVertexNormals();
  return merged;
}

/** `toNonIndexed` avisa no console se a geometria já não tem índice. */
const flat = (g: THREE.BufferGeometry) => (g.index ? g.toNonIndexed() : g);

/** Pinta a peça inteira com um tom (vai no canal de cor e é amostrado junto). */
function tone<T extends THREE.BufferGeometry>(g: T, t: number): T {
  const count = g.getAttribute('position').count;
  g.setAttribute('color', new THREE.BufferAttribute(new Float32Array(count * 3).fill(t), 3));
  return g;
}

/** Deixa só posição, normal e tom, para todas as peças poderem ser unidas. */
function clean(g: THREE.BufferGeometry): THREE.BufferGeometry {
  const f = flat(g);
  for (const name of Object.keys(f.attributes)) {
    if (name !== 'position' && name !== 'normal' && name !== 'color') f.deleteAttribute(name);
  }
  if (!f.getAttribute('normal')) f.computeVertexNormals();
  if (!f.getAttribute('color')) tone(f, DEFAULT_TONE);
  return f;
}

function merge(parts: THREE.BufferGeometry[]): THREE.BufferGeometry {
  return mergeGeometries(parts.map(clean), false);
}

const Y_AXIS = new THREE.Vector3(0, 1, 0);

/** Cilindro fino ligando dois pontos (arestas da rede, trilhas do chip). */
function beam(a: THREE.Vector3, b: THREE.Vector3, radius: number, sides = 6): THREE.BufferGeometry {
  const dir = b.clone().sub(a);
  const g = new THREE.CylinderGeometry(radius, radius, dir.length(), sides, 1, true);
  g.applyQuaternion(new THREE.Quaternion().setFromUnitVectors(Y_AXIS, dir.normalize()));
  g.translate((a.x + b.x) / 2, (a.y + b.y) / 2, (a.z + b.z) / 2);
  return g;
}

export type ShapeId = 'core' | 'transformer' | 'circuit' | 'neurons' | 'chip' | 'eye';
export type MeshShapeId = Exclude<ShapeId, 'core'>;

/** Ordem em que o modelo alterna sozinho. */
export const SHAPES: Array<{ id: ShapeId; label: string }> = [
  { id: 'core', label: 'Núcleo' },
  { id: 'transformer', label: 'Transformer' },
  { id: 'circuit', label: 'Circuito' },
  { id: 'neurons', label: 'Neurônios' },
  { id: 'chip', label: 'Chip' },
  { id: 'eye', label: 'Olho' },
];

/**
 * Transformer: filas de tokens empilhadas em camadas. Entre uma camada e a
 * próxima, a autoatenção liga cada token a todos os da camada de baixo, em
 * três cabeças (planos em profundidade); a espessura e o brilho de cada
 * ligação são o peso da atenção. O fluxo residual sobe reto por cada coluna,
 * e cada camada se apoia numa placa de normalização.
 */
function transformer(): THREE.BufferGeometry {
  const rand = mulberry32(13);
  const tokens = 6;
  const layers = 4;
  const heads = [-0.38, 0, 0.38];
  const pos = (i: number, l: number) =>
    new THREE.Vector3((i - (tokens - 1) / 2) * 0.46, (l - (layers - 1) / 2) * 0.95, 0);
  const parts: THREE.BufferGeometry[] = [];

  for (let l = 0; l < layers; l++) {
    // Placa de normalização da camada.
    const y = pos(0, l).y;
    parts.push(tone(new THREE.BoxGeometry(2.75, 0.025, 0.95).translate(0, y - 0.14, 0), 0.12));
    for (let i = 0; i < tokens; i++) {
      const p = pos(i, l);
      const cube = new THREE.BoxGeometry(0.2, 0.2, 0.2).translate(p.x, p.y, p.z);
      parts.push(tone(cube, l === 0 ? 0.7 : l === layers - 1 ? 1 : 0.85));
      // Residual: sobe direto para o mesmo token na camada de cima.
      if (l < layers - 1) parts.push(tone(beam(p, pos(i, l + 1), 0.022, 8), 0.15));
    }
  }

  for (let l = 0; l < layers - 1; l++) {
    for (let j = 0; j < tokens; j++) {
      for (let i = 0; i < tokens; i++) {
        for (const z of heads) {
          const w = rand();
          if (w < 0.5) continue;
          const weight = (w - 0.5) / 0.5;
          const a = pos(i, l);
          const b = pos(j, l + 1);
          const mid = a.clone().lerp(b, 0.5);
          mid.z = z;
          const curve = new THREE.QuadraticBezierCurve3(a, mid, b);
          const t = new THREE.TubeGeometry(curve, 14, 0.004 + 0.009 * weight, 4, false);
          parts.push(tone(t, 0.3 + 0.65 * weight));
        }
      }
    }
  }
  const g = merge(parts);
  g.rotateY(-0.5);
  g.rotateX(0.18);
  return g;
}

/**
 * Placa de circuito: trilhas saindo de um processador central em ângulos de
 * 0° e 45°, cada uma terminando num furo metalizado (via).
 */
function circuit(): THREE.BufferGeometry {
  const rand = mulberry32(17);
  const parts: THREE.BufferGeometry[] = [];
  const W = 0.024; // largura da trilha
  const trace = (a: THREE.Vector3, b: THREE.Vector3, t = 0.85) => parts.push(tone(beam(a, b, W, 4), t));
  const via = (p: THREE.Vector3) => {
    parts.push(tone(new THREE.TorusGeometry(0.055, 0.02, 8, 24).translate(p.x, p.y, p.z), 1));
    parts.push(tone(new THREE.CylinderGeometry(0.03, 0.03, 0.05, 16).rotateX(Math.PI / 2).translate(p.x, p.y, p.z), 0.2));
  };

  // Processador no centro, com a borda de contatos.
  parts.push(tone(new THREE.BoxGeometry(0.7, 0.7, 0.08), 0.06));
  parts.push(tone(new THREE.BoxGeometry(0.42, 0.42, 0.04).translate(0, 0, 0.06), 0.9));

  const dirs = [0, 1, 2, 3, 4, 5, 6, 7].map((k) => {
    const a = (k * Math.PI) / 4;
    return new THREE.Vector3(Math.round(Math.cos(a) * 1e6) / 1e6, Math.round(Math.sin(a) * 1e6) / 1e6, 0);
  });
  const sides = [
    { dir: 0, along: new THREE.Vector3(0, 1, 0), base: new THREE.Vector3(0.35, 0, 0) },
    { dir: 2, along: new THREE.Vector3(1, 0, 0), base: new THREE.Vector3(0, 0.35, 0) },
    { dir: 4, along: new THREE.Vector3(0, 1, 0), base: new THREE.Vector3(-0.35, 0, 0) },
    { dir: 6, along: new THREE.Vector3(1, 0, 0), base: new THREE.Vector3(0, -0.35, 0) },
  ];
  for (const side of sides) {
    const n = 7;
    for (let i = 0; i < n; i++) {
      const offset = -0.27 + (i / (n - 1)) * 0.54;
      let p = side.base.clone().addScaledVector(side.along, offset);
      let d = side.dir;
      // Primeiro trecho reto; depois dobra 45° para um lado e volta.
      const segments = 2 + Math.floor(rand() * 3);
      for (let s = 0; s < segments; s++) {
        const len = s === 0 ? 0.15 + rand() * 0.35 : 0.2 + rand() * 0.45;
        const q = p.clone().addScaledVector(dirs[d], len);
        if (q.length() > 1.75) break;
        trace(p, q);
        p = q;
        if (s === 0) d = (d + (i < n / 2 ? 1 : 7)) % 8;
        else d = (d + (rand() < 0.5 ? 1 : 7)) % 8;
        // Nunca volta em direção ao processador.
        if (dirs[d].dot(dirs[side.dir]) < 0) d = side.dir;
      }
      via(p);
    }
  }
  // Barramentos paralelos atravessando a placa, ao fundo.
  for (let k = 0; k < 6; k++) {
    const y = -1.3 + k * 0.09;
    trace(new THREE.Vector3(-1.5, y, -0.02), new THREE.Vector3(-0.5, y, -0.02), 0.3);
    trace(new THREE.Vector3(0.5, -y, -0.02), new THREE.Vector3(1.5, -y, -0.02), 0.3);
  }
  return merge(parts);
}

/**
 * Neurônios: corpos celulares com dendritos ramificados, e axônios curvos
 * ligando cada um aos vizinhos mais próximos, com uma sinapse na ponta.
 */
function neurons(): THREE.BufferGeometry {
  const rand = mulberry32(29);
  const parts: THREE.BufferGeometry[] = [];
  const somas: THREE.Vector3[] = [];
  while (somas.length < 13) {
    const p = new THREE.Vector3(rand() * 2 - 1, rand() * 2 - 1, (rand() * 2 - 1) * 0.6).multiplyScalar(1.45);
    if (somas.every((q) => q.distanceTo(p) > 0.65)) somas.push(p);
  }
  const jitter = (scale: number) =>
    new THREE.Vector3(rand() - 0.5, rand() - 0.5, rand() - 0.5).multiplyScalar(scale);
  const tube = (points: THREE.Vector3[], radius: number, t: number) =>
    parts.push(tone(new THREE.TubeGeometry(new THREE.CatmullRomCurve3(points), 24, radius, 5, false), t));

  for (const p of somas) {
    // Corpo celular levemente irregular.
    const soma = new THREE.IcosahedronGeometry(0.13, 3);
    soma.scale(1 + rand() * 0.3, 1 + rand() * 0.3, 1 + rand() * 0.3);
    parts.push(tone(soma.translate(p.x, p.y, p.z), 1));
    // Dendritos curtos com um galho cada.
    for (let k = 0; k < 4; k++) {
      const dir = jitter(2).normalize();
      const mid = p.clone().addScaledVector(dir, 0.22).add(jitter(0.08));
      const tip = p.clone().addScaledVector(dir, 0.42).add(jitter(0.12));
      tube([p, mid, tip], 0.012, 0.5);
      const twig = mid.clone().add(jitter(0.3));
      tube([mid, mid.clone().lerp(twig, 0.5).add(jitter(0.05)), twig], 0.008, 0.35);
    }
  }
  // Axônios: cada neurônio liga aos dois vizinhos mais próximos.
  const linked = new Set<string>();
  somas.forEach((p, i) => {
    const near = somas
      .map((q, j) => ({ j, d: q.distanceTo(p) }))
      .filter(({ j }) => j !== i)
      .sort((x, y) => x.d - y.d)
      .slice(0, 2);
    for (const { j } of near) {
      const key = [i, j].sort().join('-');
      if (linked.has(key)) continue;
      linked.add(key);
      const q = somas[j];
      const bend = p.clone().lerp(q, 0.5).add(jitter(0.5));
      const end = q.clone().lerp(bend, 0.18); // para antes do corpo do vizinho
      tube([p, p.clone().lerp(bend, 0.5).add(jitter(0.1)), bend, end], 0.016, 0.7);
      parts.push(tone(new THREE.IcosahedronGeometry(0.045, 2).translate(end.x, end.y, end.z), 1));
    }
  });
  return merge(parts);
}

function chip(): THREE.BufferGeometry {
  const parts: THREE.BufferGeometry[] = [];
  parts.push(tone(new THREE.BoxGeometry(1.8, 0.14, 1.8), 0.06));
  // Núcleo e a grade de unidades de processamento em cima.
  parts.push(tone(new THREE.BoxGeometry(0.95, 0.06, 0.95).translate(0, 0.1, 0), 0.22));
  for (let a = 0; a < 4; a++) {
    for (let b = 0; b < 4; b++) {
      parts.push(tone(new THREE.BoxGeometry(0.17, 0.04, 0.17).translate(-0.33 + a * 0.22, 0.15, -0.33 + b * 0.22), 0.95));
    }
  }
  // Pinos em L nos quatro lados.
  const pins = 10;
  for (let side = 0; side < 4; side++) {
    for (let i = 0; i < pins; i++) {
      const t = -0.72 + (i / (pins - 1)) * 1.44;
      const out = new THREE.BoxGeometry(0.07, 0.03, 0.28).translate(t, 0, 1.04);
      const down = new THREE.BoxGeometry(0.07, 0.22, 0.03).translate(t, -0.1, 1.17);
      for (const g of [out, down]) parts.push(tone(g.rotateY((side * Math.PI) / 2), 0.55));
    }
  }
  // Trilhas saindo do núcleo até a borda, com uma dobra a 45°.
  const rand = mulberry32(5);
  for (let i = 0; i < 16; i++) {
    const side = i % 4;
    const t = -0.4 + rand() * 0.8;
    const a = new THREE.Vector3(t, 0.075, 0.5);
    const mid = new THREE.Vector3(t + (rand() - 0.5) * 0.3, 0.075, 0.68);
    const end = new THREE.Vector3(mid.x, 0.075, 0.86);
    const rot = (side * Math.PI) / 2;
    for (const [p, q] of [[a, mid], [mid, end]] as const) {
      parts.push(tone(beam(p.clone().applyAxisAngle(Y_AXIS, rot), q.clone().applyAxisAngle(Y_AXIS, rot), 0.012, 5), 1));
    }
  }
  const g = merge(parts);
  g.rotateX(0.95); // inclinado para a câmera ver o topo
  return g;
}

function eye(): THREE.BufferGeometry {
  const parts: THREE.BufferGeometry[] = [];
  parts.push(tone(new THREE.TorusGeometry(1.5, 0.05, 12, 200), 0.18));
  // Anel segmentado, como a íris mecânica de uma lente.
  for (let i = 0; i < 10; i++) {
    const arc = new THREE.TorusGeometry(1.18, 0.07, 10, 40, ((Math.PI * 2) / 10) * 0.72);
    parts.push(tone(arc.rotateZ((i * Math.PI * 2) / 10), 0.85));
  }
  // Íris em disco, raios e pupila saltada.
  const iris = new THREE.CylinderGeometry(0.85, 0.85, 0.05, 96, 1);
  parts.push(tone(iris.rotateX(Math.PI / 2), 0.1));
  for (let i = 0; i < 36; i++) {
    const a = (i / 36) * Math.PI * 2;
    const p = new THREE.Vector3(Math.cos(a) * 0.42, Math.sin(a) * 0.42, 0.04);
    const q = new THREE.Vector3(Math.cos(a) * 0.82, Math.sin(a) * 0.82, 0.04);
    parts.push(tone(beam(p, q, 0.012, 5), 1));
  }
  const pupil = new THREE.SphereGeometry(0.34, 48, 32);
  pupil.scale(1, 1, 0.55).translate(0, 0, 0.06);
  parts.push(tone(pupil, 0.45));
  return merge(parts);
}

/** Formas geradas no código, para não depender de nenhum arquivo. */
export function buildShape(id: MeshShapeId): THREE.BufferGeometry {
  switch (id) {
    case 'circuit':
      return circuit();
    case 'neurons':
      return neurons();
    case 'transformer':
      return transformer();
    case 'chip':
      return chip();
    case 'eye':
      return eye();
  }
}

const cache = new Map<ShapeId, SampledModel>();

/** Amostra a forma uma vez só; as próximas trocas reaproveitam. */
export function sampledShape(id: ShapeId): SampledModel {
  let model = cache.get(id);
  if (!model && id === 'core') {
    model = coreParams();
    cache.set(id, model);
  }
  if (!model) {
    const geometry = buildShape(id as MeshShapeId);
    model = sampleGeometry(geometry);
    geometry.dispose();
    cache.set(id, model);
  }
  return model;
}

/* ───────────── Núcleo neural ───────────── */

/** Peças do núcleo, na mesma ordem que `coreTarget` no shader espera. */
export const CORE_RIBBONS = 13;
export const CORE_RING_RADII = [0.92, 1.18, 1.44, 2.38];
export const CORE_PART = {
  ring: CORE_RIBBONS, // 13..16
  sphere: CORE_RIBBONS + CORE_RING_RADII.length, // 17
  dust: CORE_RIBBONS + CORE_RING_RADII.length + 1, // 18
} as const;

/**
 * Parâmetros da esfera de raciocínio: 13 fitas de plasma, 4 anéis, a esfera
 * central e poeira em volta. RGBA = (peça, ângulo, deslocamento, semente).
 */
export function coreParams(count = PARTICLE_COUNT, random: () => number = mulberry32(21)): SampledModel {
  const targets = new Float32Array(count * 4);
  const sphere = Math.round(count * 0.16);
  const dust = Math.round(count * 0.05);
  const rings = Math.round(count * 0.14);
  const ribbons = count - sphere - dust - rings;
  const ringTotal = CORE_RING_RADII.reduce((a, b) => a + b, 0);
  const ringEnds = CORE_RING_RADII.map((_, k) =>
    Math.round((rings * CORE_RING_RADII.slice(0, k + 1).reduce((a, b) => a + b, 0)) / ringTotal),
  );

  for (let i = 0; i < count; i++) {
    let part: number;
    let a = random() * Math.PI * 2;
    let b = random();
    if (i < ribbons) {
      part = i % CORE_RIBBONS;
    } else if (i < ribbons + rings) {
      const k = i - ribbons;
      part = CORE_PART.ring + ringEnds.findIndex((end) => k < end);
    } else if (i < ribbons + rings + sphere) {
      part = CORE_PART.sphere;
      b = random() * 2 - 1; // cos do ângulo polar: distribui por área
    } else {
      part = CORE_PART.dust;
      b = 1.8 + random() * 2.0; // raio da poeira
      a = random() * Math.PI * 2;
    }
    targets[i * 4] = part;
    targets[i * 4 + 1] = a;
    targets[i * 4 + 2] = b;
    targets[i * 4 + 3] = random();
  }
  return { targets, normals: new Float32Array(count * 3), tones: new Float32Array(count), procedural: true };
}
