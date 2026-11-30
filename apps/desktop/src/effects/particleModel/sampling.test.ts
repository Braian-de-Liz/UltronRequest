import { describe, expect, it } from 'bun:test';
import * as THREE from 'three';

import {
  CORE_PART,
  MODEL_RADIUS,
  SHAPES,
  buildShape,
  coreParams,
  geometryFromObject,
  sampleGeometry,
} from './sampling';

describe('sampleGeometry', () => {
  it('espalha os pontos e normaliza o modelo ao raio padrão', () => {
    const geo = new THREE.BoxGeometry(10, 2, 2);
    geo.translate(50, 0, 0);
    const { targets, normals } = sampleGeometry(geo, 2000);
    expect(targets).toHaveLength(8000);
    expect(normals).toHaveLength(6000);

    let maxR = 0;
    let sumX = 0;
    for (let i = 0; i < 2000; i++) {
      const [x, y, z, seed] = targets.slice(i * 4, i * 4 + 4);
      maxR = Math.max(maxR, Math.hypot(x, y, z));
      sumX += x;
      expect(seed).toBeGreaterThanOrEqual(0);
      expect(seed).toBeLessThan(1);
    }
    expect(maxR).toBeCloseTo(MODEL_RADIUS, 5);
    expect(Math.abs(sumX / 2000)).toBeLessThan(0.1);
  });

  it('é determinístico', () => {
    const a = sampleGeometry(new THREE.SphereGeometry(1), 500);
    const b = sampleGeometry(new THREE.SphereGeometry(1), 500);
    expect(a.targets).toEqual(b.targets);
  });

  it('gera todas as formas embutidas', () => {
    for (const s of SHAPES) {
      if (s.id === 'core') continue;
      const { targets } = sampleGeometry(buildShape(s.id), 300);
      expect(targets.every(Number.isFinite)).toBe(true);
    }
  });
});

describe('geometryFromObject', () => {
  it('junta malhas aplicando as transformações', () => {
    const root = new THREE.Group();
    const a = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1));
    const b = new THREE.Mesh(new THREE.SphereGeometry(0.5));
    b.position.set(3, 0, 0);
    root.add(a, b);
    const geo = geometryFromObject(root);
    expect(geo).not.toBeNull();
    geo!.computeBoundingBox();
    expect(geo!.boundingBox!.max.x).toBeCloseTo(3.5, 3);
    expect(geo!.getAttribute('normal')).toBeDefined();
  });

  it('devolve null sem malhas', () => {
    expect(geometryFromObject(new THREE.Group())).toBeNull();
  });
});

describe('coreParams', () => {
  it('distribui as partículas entre fitas, anéis, esfera e poeira', () => {
    const { targets, procedural } = coreParams(10000);
    expect(procedural).toBe(true);
    const parts = new Map<number, number>();
    for (let i = 0; i < 10000; i++) parts.set(targets[i * 4], (parts.get(targets[i * 4]) ?? 0) + 1);
    for (let p = 0; p <= CORE_PART.dust; p++) expect(parts.get(p)).toBeGreaterThan(0);
    expect([...parts.keys()].every((p) => p >= 0 && p <= CORE_PART.dust)).toBe(true);
    const ribbons = [...parts].filter(([p]) => p < CORE_PART.ring).reduce((n, [, c]) => n + c, 0);
    expect(ribbons / 10000).toBeCloseTo(0.65, 1);
  });

  it('é a forma principal', () => {
    expect(SHAPES[0].id).toBe('core');
  });
});

describe('tons', () => {
  it('cada forma mistura peças escuras e vermelhas', () => {
    for (const s of SHAPES) {
      if (s.id === 'core') continue;
      const { tones } = sampleGeometry(buildShape(s.id), 3000);
      const min = Math.min(...tones);
      const max = Math.max(...tones);
      expect(min).toBeGreaterThanOrEqual(0);
      expect(max).toBeLessThanOrEqual(1);
      expect(max - min).toBeGreaterThan(0.4);
    }
  });

  it('modelos sem tom usam o padrão', () => {
    const { tones } = sampleGeometry(new THREE.BoxGeometry(), 50);
    expect(new Set(tones)).toEqual(new Set([Math.fround(0.6)]));
  });

  it('o transformer é a segunda forma', () => {
    expect(SHAPES[1]).toEqual({ id: 'transformer', label: 'Transformer' });
  });
});
