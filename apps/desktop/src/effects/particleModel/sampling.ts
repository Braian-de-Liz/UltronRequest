import * as THREE from 'three';
import { MeshSurfaceSampler } from 'three/examples/jsm/math/MeshSurfaceSampler.js';
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';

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
  const p = new THREE.Vector3();
  const n = new THREE.Vector3();
  const min = new THREE.Vector3(Infinity, Infinity, Infinity);
  const max = new THREE.Vector3(-Infinity, -Infinity, -Infinity);

  for (let i = 0; i < count; i++) {
    sampler.sample(p, n);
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
  return { targets, normals };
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

/** Deixa só posição e normal, para todas as peças poderem ser unidas. */
function clean(g: THREE.BufferGeometry): THREE.BufferGeometry {
  const f = flat(g);
  for (const name of Object.keys(f.attributes)) {
    if (name !== 'position' && name !== 'normal') f.deleteAttribute(name);
  }
  if (!f.getAttribute('normal')) f.computeVertexNormals();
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

export type ShapeId = 'core' | 'brain' | 'network' | 'chip' | 'eye' | 'letters';
export type MeshShapeId = Exclude<ShapeId, 'core'>;

/** Ordem em que o modelo alterna sozinho. */
export const SHAPES: Array<{ id: ShapeId; label: string }> = [
  { id: 'core', label: 'Núcleo' },
  { id: 'brain', label: 'Cérebro' },
  { id: 'network', label: 'Rede neural' },
  { id: 'chip', label: 'Chip' },
  { id: 'eye', label: 'Olho' },
  { id: 'letters', label: 'IA' },
];

/** Hemisfério com sulcos e giros, lado interno achatado. */
function hemisphere(side: 1 | -1): THREE.BufferGeometry {
  const g = new THREE.SphereGeometry(1, 200, 140);
  const pos = g.getAttribute('position') as THREE.BufferAttribute;
  const v = new THREE.Vector3();
  for (let i = 0; i < pos.count; i++) {
    v.fromBufferAttribute(pos, i);
    const { x, y, z } = v;
    // Dobras: ondas entortadas por outras ondas viram giros sinuosos.
    const folds =
      Math.sin(9 * x + 3 * Math.sin(6 * y)) * Math.sin(8 * z + 2.5 * Math.sin(7 * x)) +
      0.6 * Math.sin(13 * y + 4 * Math.sin(5 * z));
    v.multiplyScalar(1 + 0.06 * folds);
    // Formato: mais comprido de frente para trás, lado de dentro reto.
    v.x *= 0.6;
    v.y *= 0.78;
    v.z *= 1.08;
    if (v.x * side < 0) v.x *= 0.3;
    // Lobo temporal um pouco mais baixo na frente.
    if (v.y < 0) v.y *= 1 - 0.15 * Math.max(0, v.z);
    pos.setXYZ(i, v.x + side * 0.56, v.y, v.z);
  }
  g.computeVertexNormals();
  return g;
}

function brain(): THREE.BufferGeometry {
  const cerebellum = new THREE.SphereGeometry(0.42, 64, 40);
  const cpos = cerebellum.getAttribute('position') as THREE.BufferAttribute;
  for (let i = 0; i < cpos.count; i++) {
    const y = cpos.getY(i);
    const ridge = 1 + 0.06 * Math.sin(y * 70);
    cpos.setXYZ(i, cpos.getX(i) * 1.6 * ridge, y * 0.75, cpos.getZ(i) * ridge);
  }
  cerebellum.computeVertexNormals();
  cerebellum.translate(0, -0.62, -0.62);
  const stem = new THREE.CylinderGeometry(0.16, 0.12, 0.7, 24, 1, true);
  stem.rotateX(0.35);
  stem.translate(0, -0.95, -0.3);
  const g = merge([hemisphere(1), hemisphere(-1), cerebellum, stem]);
  g.rotateY(Math.PI / 2 - 0.55); // vista de três quartos: lado e topo
  g.rotateX(0.18);
  return g;
}

function network(): THREE.BufferGeometry {
  const rand = mulberry32(11);
  // Camadas em anéis (entrada, ocultas, saída), como num diagrama de rede.
  const layers = [
    { count: 6, radius: 0.75 },
    { count: 10, radius: 1.05 },
    { count: 10, radius: 1.05 },
    { count: 3, radius: 0.45 },
  ];
  const nodes: THREE.Vector3[][] = layers.map(({ count, radius }, li) => {
    const x = (li - (layers.length - 1) / 2) * 1.5;
    return Array.from({ length: count }, (_, k) => {
      const a = (k / count) * Math.PI * 2 + li * 0.3;
      return new THREE.Vector3(x, Math.cos(a) * radius, Math.sin(a) * radius);
    });
  });
  const parts: THREE.BufferGeometry[] = [];
  for (const layer of nodes) {
    for (const p of layer) parts.push(new THREE.IcosahedronGeometry(0.12, 3).translate(p.x, p.y, p.z));
  }
  for (let li = 0; li < nodes.length - 1; li++) {
    for (const a of nodes[li]) {
      for (const b of nodes[li + 1]) {
        if (rand() < 0.7) parts.push(beam(a, b, 0.007, 5));
      }
    }
  }
  const g = merge(parts);
  g.rotateY(-0.5); // levemente de lado, para as camadas se separarem
  return g;
}

function chip(): THREE.BufferGeometry {
  const parts: THREE.BufferGeometry[] = [];
  parts.push(new THREE.BoxGeometry(1.8, 0.14, 1.8));
  // Núcleo e a grade de unidades de processamento em cima.
  parts.push(new THREE.BoxGeometry(0.95, 0.06, 0.95).translate(0, 0.1, 0));
  for (let a = 0; a < 4; a++) {
    for (let b = 0; b < 4; b++) {
      parts.push(new THREE.BoxGeometry(0.17, 0.04, 0.17).translate(-0.33 + a * 0.22, 0.15, -0.33 + b * 0.22));
    }
  }
  // Pinos em L nos quatro lados.
  const pins = 10;
  for (let side = 0; side < 4; side++) {
    for (let i = 0; i < pins; i++) {
      const t = -0.72 + (i / (pins - 1)) * 1.44;
      const out = new THREE.BoxGeometry(0.07, 0.03, 0.28).translate(t, 0, 1.04);
      const down = new THREE.BoxGeometry(0.07, 0.22, 0.03).translate(t, -0.1, 1.17);
      for (const g of [out, down]) parts.push(g.rotateY((side * Math.PI) / 2));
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
      parts.push(beam(p.clone().applyAxisAngle(Y_AXIS, rot), q.clone().applyAxisAngle(Y_AXIS, rot), 0.012, 5));
    }
  }
  const g = merge(parts);
  g.rotateX(0.95); // inclinado para a câmera ver o topo
  return g;
}

function eye(): THREE.BufferGeometry {
  const parts: THREE.BufferGeometry[] = [];
  parts.push(new THREE.TorusGeometry(1.5, 0.05, 12, 200));
  // Anel segmentado, como a íris mecânica de uma lente.
  for (let i = 0; i < 10; i++) {
    const arc = new THREE.TorusGeometry(1.18, 0.07, 10, 40, ((Math.PI * 2) / 10) * 0.72);
    parts.push(arc.rotateZ((i * Math.PI * 2) / 10));
  }
  // Íris em disco, raios e pupila saltada.
  const iris = new THREE.CylinderGeometry(0.85, 0.85, 0.05, 96, 1);
  parts.push(iris.rotateX(Math.PI / 2));
  for (let i = 0; i < 36; i++) {
    const a = (i / 36) * Math.PI * 2;
    const p = new THREE.Vector3(Math.cos(a) * 0.42, Math.sin(a) * 0.42, 0.04);
    const q = new THREE.Vector3(Math.cos(a) * 0.82, Math.sin(a) * 0.82, 0.04);
    parts.push(beam(p, q, 0.012, 5));
  }
  const pupil = new THREE.SphereGeometry(0.34, 48, 32);
  pupil.scale(1, 1, 0.55).translate(0, 0, 0.06);
  parts.push(pupil);
  return merge(parts);
}

function letters(): THREE.BufferGeometry {
  // "IA" desenhado à mão: barra e um A com a abertura do meio.
  const i = new THREE.Shape([
    new THREE.Vector2(0, 0),
    new THREE.Vector2(0.21, 0),
    new THREE.Vector2(0.21, 1),
    new THREE.Vector2(0, 1),
  ]);
  const a = new THREE.Shape([
    new THREE.Vector2(0.35, 0),
    new THREE.Vector2(0.57, 0),
    new THREE.Vector2(0.64, 0.2),
    new THREE.Vector2(1.03, 0.2),
    new THREE.Vector2(1.1, 0),
    new THREE.Vector2(1.32, 0),
    new THREE.Vector2(0.95, 1),
    new THREE.Vector2(0.72, 1),
  ]);
  a.holes.push(
    new THREE.Path([
      new THREE.Vector2(0.7, 0.37),
      new THREE.Vector2(0.835, 0.8),
      new THREE.Vector2(0.97, 0.37),
    ]),
  );
  const g = new THREE.ExtrudeGeometry([i, a], {
    depth: 0.22,
    bevelEnabled: true,
    bevelThickness: 0.03,
    bevelSize: 0.02,
    bevelSegments: 3,
  });
  g.center();
  return merge([g]);
}

/** Formas geradas no código, para não depender de nenhum arquivo. */
export function buildShape(id: MeshShapeId): THREE.BufferGeometry {
  switch (id) {
    case 'brain':
      return brain();
    case 'network':
      return network();
    case 'chip':
      return chip();
    case 'eye':
      return eye();
    case 'letters':
      return letters();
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
  return { targets, normals: new Float32Array(count * 3), procedural: true };
}
