/**
 * Shaders da nuvem de partículas. A simulação roda inteira na GPU
 * (GPUComputationRenderer): uma textura guarda a posição de cada partícula,
 * outra a velocidade, e `tTarget` a forma original para onde elas voltam.
 */

/** Velocidade: mola até o alvo + empurrão do cursor + amortecimento. */
export const VELOCITY_SHADER = /* glsl */ `
  uniform sampler2D tTarget;
  uniform vec3 uRayOrigin;
  uniform vec3 uRayDir;
  uniform float uRadius;
  uniform float uStrength;
  uniform float uActive;
  uniform float uDelta;
  uniform float uKick;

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

    // Mola: cada partícula tem rigidez própria, então a volta não é em bloco.
    float stiffness = mix(5.0, 13.0, seed);
    vec3 acc = (target.xyz - pos) * stiffness;

    // Cursor: um raio saindo da câmera. Empurra para longe do raio, com um
    // leve giro em volta dele e um pouco para o fundo.
    vec3 toP = pos - uRayOrigin;
    vec3 away = toP - uRayDir * dot(toP, uRayDir);
    float d = length(away);
    float influence = 1.0 - smoothstep(0.0, uRadius, d);
    influence *= influence * uActive;
    vec3 dir = d > 1e-4 ? away / d : vec3(0.0, 1.0, 0.0);
    vec3 swirl = cross(uRayDir, dir);
    acc += (dir + swirl * 0.4 + uRayDir * 0.3) * influence * uStrength * mix(0.6, 1.4, seed);

    // Troca de forma: um sopro para fora e em direções aleatórias, para a
    // nuvem se desfazer antes de se juntar na forma nova.
    if (uKick > 0.0) {
      vec3 outward = length(pos) > 1e-4 ? normalize(pos) : vec3(0.0);
      vel += (outward * 0.6 + hash3(uv)) * uKick * mix(0.5, 1.5, seed);
    }

    vel += acc * uDelta;
    // Um pouco abaixo do amortecimento crítico: volta suave, quase sem quicar.
    vel *= exp(-uDelta * 1.8 * sqrt(stiffness));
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
  attribute vec2 reference;
  attribute vec3 aNormal;
  varying float vDisp;
  varying float vLight;

  void main() {
    vec3 pos = texture2D(tPosition, reference).xyz;
    vec4 target = texture2D(tTarget, reference);
    // Durante a troca de forma a nuvem toda está fora do lugar; ali o
    // vermelho fica guardado para o cursor.
    vDisp = clamp(length(pos - target.xyz) * 2.2, 0.0, 1.0) * (1.0 - uCalm);

    vec3 n = normalize(normalMatrix * aNormal);
    vec3 light = normalize(vec3(0.45, 0.75, 0.55));
    // Luz difusa + contorno, para a forma ler em 3D mesmo sendo pontos.
    float diffuse = max(dot(n, light), 0.0);
    float rim = pow(1.0 - abs(n.z), 2.0);
    vLight = 0.22 + 0.7 * diffuse + 0.35 * rim;

    vec4 mv = modelViewMatrix * vec4(pos, 1.0);
    gl_Position = projectionMatrix * mv;
    float size = uSize * (0.75 + 0.5 * target.w) * (1.0 + vDisp * 0.8);
    gl_PointSize = size * uScale / max(0.001, -mv.z);
  }
`;

export const POINTS_FRAGMENT = /* glsl */ `
  uniform vec3 uBase;
  uniform vec3 uHot;
  varying float vDisp;
  varying float vLight;

  void main() {
    vec2 c = gl_PointCoord - 0.5;
    if (dot(c, c) > 0.25) discard;
    vec3 color = mix(uBase * vLight, uHot, smoothstep(0.08, 0.85, vDisp));
    gl_FragColor = vec4(color, 1.0);
  }
`;
