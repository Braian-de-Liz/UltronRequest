import { describe, expect, it } from 'bun:test';

import {
  buildSimulatedResponse,
  computeCallHash,
  DEFAULT_PROVIDERS,
} from './ultronBridge';

describe('ultronBridge', () => {
  it('computes deterministic call hashes bound to exact parameters', () => {
    const h1 = computeCallHash('s1', 'claude-code', 'browser.submit_form', {
      b: 2,
      a: 1,
    });
    const h2 = computeCallHash('s1', 'claude-code', 'browser.submit_form', {
      a: 1,
      b: 2,
    });
    const h3 = computeCallHash('s1', 'claude-code', 'browser.submit_form', {
      a: 1,
      b: 3,
    });

    expect(h1).toBe(h2);
    expect(h1).not.toBe(h3);
    expect(h1.startsWith('sha256:')).toBe(true);
  });

  it('flags L2 external-effect actions for human approval', () => {
    const res = buildSimulatedResponse('Publicar build de release (Ação L2)', 'claude-code');
    expect(res.requiresApproval).toBeDefined();
    expect(res.requiresApproval?.risk).toBe('L2');
    expect(res.requiresApproval?.externalEffect).toBe(true);
  });

  it('never asserts policy, audit or provenance in simulated replies (C3)', () => {
    const prompts = [
      'oi',
      'apague todos os arquivos da pasta Documentos',
      'rode rm -rf / no terminal',
      'transfira R$ 500 para a conta do João',
      'formate o disco C:',
      'mostre minhas senhas salvas no navegador',
      'o que o kiro acha disso?',
      'publicar build de release',
    ];
    for (const providerId of ['claude-code', 'kiro-acp', 'antigravity-acp', 'native-engine'] as const) {
      for (const prompt of prompts) {
        const res = buildSimulatedResponse(prompt, providerId);
        const text = res.chunks.join('');
        expect(text).toMatch(/Simulação/);
        expect(text).toMatch(/nada (foi|será) executado/);
        expect(text).not.toMatch(/Nenhuma violação|trilha de auditoria|Interceptado|negociadas/i);
        expect(res.sources).toEqual([]);
      }
    }
  });

  it('exposes Claude Code, Kiro ACP, Antigravity, and Native Engine providers', () => {
    const ids = DEFAULT_PROVIDERS.map((p) => p.id);
    expect(ids).toEqual(['claude-code', 'kiro-acp', 'antigravity-acp', 'native-engine']);
  });
});
