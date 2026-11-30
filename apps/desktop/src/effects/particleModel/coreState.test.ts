import { describe, expect, it } from 'bun:test';
import type { CoreState } from '../../types/ultron';
import { coreMotion } from './coreState';

const STATES: CoreState[] = ['idle', 'thinking', 'recording', 'tool_executing', 'approval_required'];

describe('coreMotion', () => {
  it('repouso é a referência: velocidade 1, sem tom e sem pulso', () => {
    const idle = coreMotion('idle');
    expect(idle.speed).toBe(1);
    expect(idle.tint).toEqual([1, 1, 1]);
    expect(idle.pulse).toBe(0);
  });

  it('todo estado ativo anda mais rápido e mais agitado que o repouso', () => {
    const idle = coreMotion('idle');
    for (const state of STATES.filter((s) => s !== 'idle')) {
      const m = coreMotion(state);
      expect(m.speed).toBeGreaterThan(idle.speed);
      expect(m.turbulence).toBeGreaterThan(idle.turbulence);
      expect(m.speed).toBeLessThanOrEqual(3);
    }
  });

  it('aprovação pulsa mais forte que qualquer outro estado', () => {
    const approval = coreMotion('approval_required').pulse;
    for (const state of STATES.filter((s) => s !== 'approval_required')) {
      expect(coreMotion(state).pulse).toBeLessThan(approval);
    }
  });

  it('ferramenta puxa para o âmbar: mais vermelho que azul', () => {
    const [r, , b] = coreMotion('tool_executing').tint;
    expect(r).toBeGreaterThan(1);
    expect(b).toBeLessThan(1);
  });

  it('cada estado tem um rótulo próprio', () => {
    const labels = new Set(STATES.map((s) => coreMotion(s).label));
    expect(labels.size).toBe(STATES.length);
  });
});
