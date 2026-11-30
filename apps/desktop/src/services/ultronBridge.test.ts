import { describe, expect, it } from 'vitest';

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

  it('exposes Claude Code, Kiro ACP, and Native Engine providers', () => {
    const ids = DEFAULT_PROVIDERS.map((p) => p.id);
    expect(ids).toEqual(['claude-code', 'kiro-acp', 'native-engine']);
  });
});
