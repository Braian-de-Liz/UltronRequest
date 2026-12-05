import type { CoreState } from '../../types/ultron';

/** Como o núcleo de partículas se comporta em cada estado do agente. */
export interface CoreMotion {
  /** Velocidade do relógio do núcleo, relativa ao repouso. */
  speed: number;
  /** Amplitude das ondas das fitas. */
  turbulence: number;
  /** Multiplicador de cor (r, g, b) sobre a paleta intermediária. */
  tint: [number, number, number];
  /** Amplitude do pulso de brilho (0 = sem pulso). */
  pulse: number;
  /** Frequência do pulso, em radianos por segundo. */
  pulseRate: number;
  /** Intensidade das ondas de informação que cruzam a forma (0 = nenhuma). */
  flow: number;
  label: string;
}

// Mesma ideia do NeuralCoreScene (repouso calmo, pensando mais rápido,
// ouvindo mais agitado, ferramenta em tom âmbar, aprovação pulsando), mas
// com velocidades menores: 100 mil partículas acelerando demais viram ruído.
const MOTION: Record<CoreState, CoreMotion> = {
  idle: { speed: 1, turbulence: 0.24, tint: [1, 1, 1], pulse: 0, pulseRate: 0, flow: 0, label: 'Online' },
  thinking: { speed: 2.2, turbulence: 0.33, tint: [1.12, 1.02, 1.02], pulse: 0.08, pulseRate: 3, flow: 1, label: 'Pensando' },
  recording: { speed: 2.6, turbulence: 0.4, tint: [1.18, 1.12, 1.12], pulse: 0.12, pulseRate: 7, flow: 0, label: 'Ouvindo' },
  tool_executing: {
    speed: 1.9,
    turbulence: 0.3,
    tint: [1.2, 0.98, 0.74],
    pulse: 0.06,
    pulseRate: 4,
    flow: 0,
    label: 'Executando',
  },
  approval_required: {
    speed: 2.4,
    turbulence: 0.38,
    tint: [1.22, 0.92, 0.92],
    pulse: 0.35,
    pulseRate: 5.5,
    flow: 0,
    label: 'Aprovação',
  },
};

export function coreMotion(state: CoreState): CoreMotion {
  return MOTION[state] ?? MOTION.idle;
}
