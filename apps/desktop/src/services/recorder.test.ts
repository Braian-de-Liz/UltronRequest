import { describe, expect, it } from 'bun:test';

import { VoiceActivity } from './recorder';

const CHUNK_MS = 85;

describe('VoiceActivity', () => {
  it('ignora ruído de fundo e encerra depois da pausa', () => {
    const vad = new VoiceActivity(900);
    for (let i = 0; i < 30; i++) expect(vad.feed(0.005, CHUNK_MS)).toBe(false);
    expect(vad.started).toBe(false);
    // Fala.
    for (let i = 0; i < 20; i++) expect(vad.feed(0.12, CHUNK_MS)).toBe(false);
    expect(vad.started).toBe(true);
    // Pausa curta entre palavras não encerra.
    for (let i = 0; i < 5; i++) expect(vad.feed(0.004, CHUNK_MS)).toBe(false);
    vad.feed(0.1, CHUNK_MS);
    // Silêncio longo encerra.
    let done = false;
    for (let i = 0; i < 12 && !done; i++) done = vad.feed(0.004, CHUNK_MS);
    expect(done).toBe(true);
  });

  it('a espera antes da fala não conta para o limite da frase', () => {
    const vad = new VoiceActivity(900, 180, 2000);
    for (let i = 0; i < 100; i++) vad.feed(0.004, CHUNK_MS); // 8,5 s calado
    for (let i = 0; i < 5; i++) expect(vad.feed(0.2, CHUNK_MS)).toBe(false);
    let done = false;
    for (let i = 0; i < 40 && !done; i++) done = vad.feed(0.2, CHUNK_MS);
    expect(done).toBe(true); // fala sem pausa: corta em ~2 s
  });

  it('um estalo isolado não conta como fala', () => {
    const vad = new VoiceActivity(900);
    vad.feed(0.3, CHUNK_MS);
    vad.feed(0.004, CHUNK_MS);
    expect(vad.started).toBe(false);
  });
});
