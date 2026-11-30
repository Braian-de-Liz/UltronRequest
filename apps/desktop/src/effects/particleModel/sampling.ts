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

export type ShapeId = 'knot' | 'crystal' | 'ring';

export const SHAPES: Array<{ id: ShapeId; label: string }> = [
  { id: 'knot', label: 'Nó' },
  { id: 'crystal', label: 'Cristal' },
  { id: 'ring', label: 'Anéis' },
];

/** Formas geradas no código, para não depender de nenhum arquivo. */
export function buildShape(id: ShapeId): THREE.BufferGeometry {
  switch (id) {
    case 'knot':
      return new THREE.TorusKnotGeometry(1, 0.34, 420, 48, 2, 3);
    case 'crystal': {
      // Cristal central com fragmentos menores orbitando, faces planas.
      const rand = mulberry32(3);
      const parts: THREE.BufferGeometry[] = [];
      const core = new THREE.OctahedronGeometry(1, 0);
      core.scale(0.8, 1.45, 0.8);
      parts.push(core);
      for (let i = 0; i < 9; i++) {
        const shard = new THREE.OctahedronGeometry(0.12 + rand() * 0.18, 0);
        shard.scale(1, 1.6, 1);
        shard.rotateZ(rand() * Math.PI);
        const a = (i / 9) * Math.PI * 2;
        const r = 1.35 + rand() * 0.35;
        shard.translate(Math.cos(a) * r, (rand() - 0.5) * 1.6, Math.sin(a) * r);
        parts.push(shard);
      }
      const merged = mergeGeometries(parts.map(flat), false);
      merged.computeVertexNormals();
      return merged;
    }
    case 'ring': {
      // Três anéis entrelaçados em planos diferentes, como um giroscópio.
      const parts = [0, 1, 2].map((i) => {
        const t = new THREE.TorusGeometry(1.25 - i * 0.22, 0.09, 24, 220);
        t.rotateX((i * Math.PI) / 3);
        t.rotateY((i * Math.PI) / 4);
        return flat(t);
      });
      const sphere = flat(new THREE.IcosahedronGeometry(0.42, 4));
      // Mantém as normais suaves de cada peça.
      return mergeGeometries([...parts, sphere], false);
    }
  }
}
