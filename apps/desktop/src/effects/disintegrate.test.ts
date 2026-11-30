import { describe, expect, it } from 'bun:test';
import { disintegrate, sampleParticles } from './disintegrate';

function image(width: number, height: number, opaque: (x: number, y: number) => boolean) {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      data.set([200, 100, 50, opaque(x, y) ? 255 : 0], i);
    }
  }
  return data;
}

describe('sampleParticles', () => {
  it('ignora pixels transparentes e posiciona as partículas na viewport', () => {
    const data = image(4, 4, (x) => x < 2);
    const ps = sampleParticles(data, 4, 4, 100, 50, 1000, 900, () => 0);
    expect(ps).toHaveLength(8);
    expect(ps.every((p) => p.x >= 100 && p.x < 102 && p.y >= 50 && p.y < 54)).toBe(true);
    expect(ps[0]).toMatchObject({ r: 200, g: 100, b: 50, a: 1, size: 1 });
  });

  it('respeita o limite aumentando o passo da amostragem', () => {
    const data = image(100, 100, () => true);
    const ps = sampleParticles(data, 100, 100, 0, 0, 500, 900);
    expect(ps.length).toBeLessThanOrEqual(500);
    expect(ps[0].size).toBeGreaterThan(1);
  });

  it('varre da esquerda para a direita', () => {
    const data = image(10, 1, () => true);
    const ps = sampleParticles(data, 10, 1, 0, 0, 1000, 1000, () => 0);
    expect(ps[0].delay).toBeLessThan(ps[9].delay);
  });

  it('não gera nada para uma imagem vazia', () => {
    expect(sampleParticles(image(3, 3, () => false), 3, 3, 0, 0, 100, 900)).toEqual([]);
  });
});

describe('disintegrate', () => {
  it('resolve sem efeito quando não há canvas 2D', async () => {
    const el = document.createElement('div');
    document.body.appendChild(el);
    await expect(disintegrate(el)).resolves.toBeUndefined();
    expect(document.querySelector('.disintegrate-overlay')).toBeNull();
  });
});
