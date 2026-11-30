import * as THREE from 'three';

import { MODEL_RADIUS, SHAPES, buildShape, geometryFromObject, sampleGeometry } from './sampling';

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
