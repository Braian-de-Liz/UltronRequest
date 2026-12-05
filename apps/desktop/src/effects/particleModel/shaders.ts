/**
 * Shaders da nuvem de partículas. A simulação roda inteira na GPU
 * (GPUComputationRenderer): uma textura guarda a posição de cada partícula,
 * outra a velocidade, e `tTarget` a forma para onde elas voltam.
 *
 * Formas comuns guardam a posição alvo em `tTarget`. O núcleo neural é vivo:
 * `tTarget` guarda parâmetros e `coreTarget` calcula o alvo a cada quadro,
 * com as mesmas equações das fitas do NeuralCoreScene.
 */
import { CORE_PART, CORE_RIBBONS, CORE_RING_RADII } from './sampling';

const f = (n: number) => n.toFixed(4);

/** Alvo do núcleo neural no instante `t`. Compartilhado pela física e pelo desenho. */
const CORE_GLSL = /* glsl */ `
  const float CORE_SCALE = 0.66;
  const float CORE_SPEED = 0.85;
  // Turbulência das fitas: segue o estado do agente (ver coreState.ts).
  uniform float uCoreTurb;
  #define CORE_TURB uCoreTurb

  float h1(float n) { return fract(sin(n * 91.345) * 47453.5453); }
  vec3 jitter(float s) {
    return vec3(h1(s * 1.31 + 0.1), h1(s * 2.73 + 0.2), h1(s * 3.97 + 0.3)) * 2.0 - 1.0;
  }
  mat3 rotX(float a) { float c = cos(a), s = sin(a); return mat3(1.0, 0.0, 0.0, 0.0, c, s, 0.0, -s, c); }
  mat3 rotY(float a) { float c = cos(a), s = sin(a); return mat3(c, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, c); }
  mat3 rotZ(float a) { float c = cos(a), s = sin(a); return mat3(c, s, 0.0, -s, c, 0.0, 0.0, 0.0, 1.0); }

  // kind: 0 fita primária, 1 fita secundária, 2 anel, 3 esfera, 4 poeira.
  vec3 coreTarget(vec4 p, float t, out vec3 n, out float kind) {
    float part = p.x;
    float a = p.y;
    float b = p.z;
    float seed = p.w;

    if (part < ${f(CORE_RIBBONS - 0.5)}) {
      float i = floor(part + 0.5);
      float base = 1.55 + mod(i, 5.0) * 0.16;
      float fA = 2.0 + mod(i, 4.0);
      float fB = 3.0 + mod(i + 2.0, 5.0);
      float phase = i * 6.2831853 / ${f(CORE_RIBBONS)};
      float tiltX = (i / ${f(CORE_RIBBONS)} - 0.5) * 0.95;
      float tiltY = (mod(i, 5.0) - 2.0) * 0.24;
      float sm = 0.65 + mod(i, 4.0) * 0.22;
      float wt = t * CORE_SPEED * sm;
      float r = base + (sin(a * fA + wt + phase) * 0.55 + cos(a * fB - wt * 1.35 + phase) * 0.45) * CORE_TURB;
      float z = sin(a * 2.0 + wt * 0.9 + phase) * CORE_TURB * 1.15;
      vec3 q = vec3(cos(a) * r, sin(a) * r, z) + jitter(seed * 17.0 + a) * 0.035 * b;
      q = rotX(tiltX + sin(t * 0.4 + phase) * 0.18) * rotY(tiltY) * rotZ(t * 0.14 * CORE_SPEED * sm) * q;
      n = normalize(q);
      kind = mod(i, 3.0) == 1.0 ? 1.0 : 0.0;
      return q * CORE_SCALE;
    }

    if (part < ${f(CORE_PART.sphere - 0.5)}) {
      float k = floor(part - ${f(CORE_PART.ring)} + 0.5);
      float R = k < 0.5 ? ${f(CORE_RING_RADII[0])} * (1.0 + sin(t * 2.0) * 0.02)
        : k < 1.5 ? ${f(CORE_RING_RADII[1])}
        : k < 2.5 ? ${f(CORE_RING_RADII[2])}
        : ${f(CORE_RING_RADII[3])};
      float ang = a + (k > 1.5 && k < 2.5 ? -t * 0.2 : t * 0.03);
      vec3 q = vec3(cos(ang) * R, sin(ang) * R, 0.0) + jitter(seed * 23.0) * 0.012;
      n = vec3(cos(ang), sin(ang), 0.0);
      kind = 2.0;
      return q * CORE_SCALE;
    }

    if (part < ${f(CORE_PART.dust - 0.5)}) {
      // Esfera central respirando, com a superfície girando devagar.
      float breath = 1.0 + sin(t * (2.2 + CORE_SPEED)) * 0.055;
      float s = sqrt(max(0.0, 1.0 - b * b));
      float ang = a + t * 0.12;
      vec3 dir = vec3(s * cos(ang), b, s * sin(ang));
      n = dir;
      kind = 3.0;
      return dir * 0.78 * breath * CORE_SCALE;
    }

    // Poeira estelar girando em volta.
    float u = seed * 2.0 - 1.0;
    float s = sqrt(max(0.0, 1.0 - u * u));
    vec3 q = vec3(s * cos(a), s * sin(a), u * 0.7) * b;
    q = rotZ(t * 0.02) * rotY(t * 0.05 * CORE_SPEED) * q;
    n = normalize(q);
    kind = 4.0;
    return q * CORE_SCALE;
  }
`;

/** Velocidade: mola até o alvo + empurrão do cursor + amortecimento. */
export const VELOCITY_SHADER = /* glsl */ `
  uniform sampler2D tTarget;
  uniform vec3 uRayOrigin;
  uniform vec3 uRayDir;
  uniform vec3 uPrevOrigin;
  uniform vec3 uPrevDir;
  uniform vec3 uCursorVel;
  uniform float uRadius;
  uniform float uStrength;
  uniform float uActive;
  uniform float uDelta;
  uniform float uKick;
  uniform float uTime;
  uniform float uProcedural;
  uniform float uClockRate;

  ${CORE_GLSL}

  vec3 hash3(vec2 p) {
    vec3 q = vec3(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)), dot(p, vec2(419.2, 371.9)));
    return fract(sin(q) * 43758.5453) * 2.0 - 1.0;
  }

  void main() {
    vec2 uv = gl_FragCoord.xy / resolution.xy;
    vec3 pos = texture2D(texturePosition, uv).xyz;
    vec3 vel = texture2D(textureVelocity, uv).xyz;
    vec4 target = texture2D(tTarget, uv);
    float seed = target.w;

    // Alvo e a velocidade do próprio alvo (zero nas formas paradas). Seguir a
    // velocidade do alvo deixa as fitas vivas sem as partículas ficarem para trás.
    vec3 goal = target.xyz;
    vec3 goalVel = vec3(0.0);
    if (uProcedural > 0.5) {
      vec3 n0;
      float k0;
      goal = coreTarget(target, uTime, n0, k0);
      // uTime é o relógio do núcleo, que anda mais rápido quando o agente
      // trabalha; 0.02 s reais equivalem a 0.02 * uClockRate nele.
      vec3 ahead = coreTarget(target, uTime + 0.02 * uClockRate, n0, k0);
      goalVel = (ahead - goal) / 0.02;
    }

    // Mola: cada partícula tem rigidez própria, então a volta não é em bloco.
    float stiffness = mix(5.0, 13.0, seed);
    vec3 acc = (goal - pos) * stiffness;

    // Cursor: um raio saindo da câmera, varrendo a faixa entre o raio do
    // quadro anterior e o atual (movimento rápido não pula partículas).
    vec3 onNow = uRayOrigin + uRayDir * dot(pos - uRayOrigin, uRayDir);
    vec3 onPrev = uPrevOrigin + uPrevDir * dot(pos - uPrevOrigin, uPrevDir);
    vec3 sweep = onNow - onPrev;
    float h = clamp(dot(pos - onPrev, sweep) / max(dot(sweep, sweep), 1e-8), 0.0, 1.0);
    vec3 away = pos - (onPrev + sweep * h);
    away -= uRayDir * dot(away, uRayDir);
    float d = length(away);
    // Gesto rápido abre um rastro um pouco mais largo.
    float speed = length(uCursorVel);
    float radius = uRadius * (1.0 + min(speed * 0.05, 0.7));
    float influence = 1.0 - smoothstep(0.0, radius, d);
    influence *= influence * uActive;
    vec3 dir = d > 1e-4 ? away / d : vec3(0.0, 1.0, 0.0);
    vec3 swirl = cross(uRayDir, dir);
    // Empurrão contínuo: cursor parado abre um buraco na nuvem.
    acc += (dir + swirl * 0.4 + uRayDir * 0.3) * influence * uStrength * mix(0.6, 1.4, seed);

    // Troca de forma: um sopro para fora e em direções aleatórias, para a
    // nuvem se desfazer antes de se juntar na forma nova.
    if (uKick > 0.0) {
      vec3 outward = length(pos) > 1e-4 ? normalize(pos) : vec3(0.0);
      vel += (outward * 0.6 + hash3(uv)) * uKick * mix(0.5, 1.5, seed);
    }

    vel += acc * uDelta;

    // Rastro: quem está no caminho do cursor ganha a velocidade do gesto,
    // arrastado na direção do movimento e jogado para os lados. Quanto mais
    // rápido o mouse, mais forte; não depende da taxa de quadros.
    // Só acrescenta o que falta para chegar à velocidade do rastro: nunca
    // freia a partícula e não acumula se o cursor rodar no mesmo lugar.
    vec3 wake = uCursorVel * 0.7 + (dir + swirl * 0.5) * speed * 0.6;
    float wakeLen = length(wake);
    if (wakeLen > 1e-3) {
      vec3 wakeDir = wake / wakeLen;
      float missing = max(wakeLen - dot(vel, wakeDir), 0.0);
      float grab = influence * (1.0 - exp(-uDelta * 22.0)) * mix(0.7, 1.3, seed);
      vel += wakeDir * missing * grab;
    }
    // Um pouco abaixo do amortecimento crítico: volta suave, quase sem quicar.
    vel = goalVel + (vel - goalVel) * exp(-uDelta * 1.8 * sqrt(stiffness));
    gl_FragColor = vec4(vel, 1.0);
  }
`;

/** Posição: integra a velocidade. */
export const POSITION_SHADER = /* glsl */ `
  uniform float uDelta;

  void main() {
    vec2 uv = gl_FragCoord.xy / resolution.xy;
    vec4 pos = texture2D(texturePosition, uv);
    vec3 vel = texture2D(textureVelocity, uv).xyz;
    gl_FragColor = vec4(pos.xyz + vel * uDelta, pos.w);
  }
`;

/** Desenho: lê a posição da textura; acende quem foi deslocado. */
export const POINTS_VERTEX = /* glsl */ `
  uniform sampler2D tPosition;
  uniform sampler2D tTarget;
  uniform float uSize;
  uniform float uScale;
  uniform float uCalm;
  uniform float uTime;
  uniform float uProcedural;
  uniform float uCoreMix;
  uniform vec3 uCoreTint;
  uniform float uCoreGlow;
  uniform float uFlow;
  uniform float uFlowX;
  uniform vec3 uBase;
  uniform vec3 uShadow;
  uniform vec3 uMid;
  uniform vec3 uHot;
  attribute vec2 reference;
  attribute vec3 aNormal;
  attribute float aTone;
  varying vec3 vColor;

  ${CORE_GLSL}

  void main() {
    vec3 pos = texture2D(tPosition, reference).xyz;
    vec4 target = texture2D(tTarget, reference);

    vec3 normal = aNormal;
    vec3 goal = target.xyz;
    float kind = 0.0;
    vec3 coreN;
    vec3 coreGoal = coreTarget(target, uTime, coreN, kind);
    if (uProcedural > 0.5) {
      goal = coreGoal;
      normal = coreN;
    }

    // Durante a troca de forma a nuvem toda está fora do lugar; ali o
    // vermelho fica guardado para o cursor.
    float disp = clamp(length(pos - goal) * 2.2, 0.0, 1.0) * (1.0 - uCalm);

    vec3 n = normalize(normalMatrix * normal);
    vec3 light = normalize(vec3(0.45, 0.75, 0.55));
    // Luz difusa + contorno, para a forma ler em 3D mesmo sendo pontos.
    float diffuse = max(dot(n, light), 0.0);
    float rim = pow(1.0 - abs(n.z), 2.0);

    // Núcleo em tons intermediários: vermelho só nas fitas principais,
    // o resto em rosado acinzentado e grafite.
    vec3 core = kind < 0.5 ? vec3(0.72, 0.45, 0.44)
      : kind < 1.5 ? vec3(0.46, 0.36, 0.36)
      : kind < 2.5 ? vec3(0.62, 0.52, 0.52) * 0.6
      : kind < 3.5 ? vec3(0.36, 0.25, 0.25) * (0.7 + 0.9 * rim)
      : vec3(0.7, 0.55, 0.55) * 0.45;
    core *= kind < 2.5 ? 0.8 + 0.35 * diffuse : 1.0;
    // Estado do agente: tom (âmbar na ferramenta, rosado na aprovação) e
    // pulso de brilho. A poeira pulsa menos para não piscar a tela toda.
    core *= uCoreTint * (kind > 3.5 ? 1.0 + (uCoreGlow - 1.0) * 0.4 : uCoreGlow);

    // Formas: paleta da interface em três paradas. A estrutura vai do
    // grafite a um rosado acinzentado; só os tons mais altos chegam ao
    // vermelho, já dessaturado. O contorno acende num rosa claro.
    vec3 body = aTone < 0.6
      ? mix(uShadow, uMid, aTone / 0.6)
      : mix(uMid, uBase, (aTone - 0.6) / 0.4);
    vec3 shape = body * (0.4 + 0.85 * diffuse) + uHot * rim * (0.14 + 0.3 * aTone);

    // Informação passando pela estrutura: frentes de onda atravessam as camadas
    // (inclinadas pela posição lateral, como se seguissem as ligações) e
    // acendem as partículas por onde passam.
    float pulse = 0.0;
    if (uFlow > 0.001 && uProcedural < 0.5) {
      // Na horizontal a frente anda em x, inclinada pela altura da partícula.
      float h = uFlowX > 0.5
        ? goal.x / ${f(2.5)} * 0.5 + 0.5 + goal.y * 0.05
        : goal.y / ${f(1.7)} * 0.5 + 0.5 + goal.x * 0.05;
      float ph = uTime * 0.16;
      for (int k = 0; k < 3; k++) {
        float d = h - fract(ph + float(k) / 3.0) * 1.5 + 0.25;
        pulse += exp(-d * d * 60.0);
      }
      pulse = min(pulse, 1.0) * uFlow * (0.35 + 0.65 * aTone);
      shape = mix(shape, vec3(1.0, 0.62, 0.55), pulse);
    }

    vec3 base = mix(shape, core, uCoreMix);
    // Deslocadas pelo cursor, as partículas ficam brancas e quentes.
    vColor = mix(base, vec3(1.0, 0.86, 0.82), smoothstep(0.08, 0.85, disp));

    vec4 mv = modelViewMatrix * vec4(pos, 1.0);
    gl_Position = projectionMatrix * mv;
    float size = uSize * (0.75 + 0.5 * target.w) * (1.0 + disp * 0.8 + pulse * 0.9);
    // Poeira do núcleo menor, para não competir com as fitas.
    if (uProcedural > 0.5 && kind > 3.5) size *= 0.65;
    gl_PointSize = size * uScale / max(0.001, -mv.z);
  }
`;

export const POINTS_FRAGMENT = /* glsl */ `
  varying vec3 vColor;

  void main() {
    vec2 c = gl_PointCoord - 0.5;
    if (dot(c, c) > 0.25) discard;
    gl_FragColor = vec4(vColor, 1.0);
  }
`;
