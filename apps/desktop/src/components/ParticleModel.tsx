import { useEffect, useRef, useState, type ChangeEvent } from 'react';
import * as THREE from 'three';
import { GPUComputationRenderer } from 'three/examples/jsm/misc/GPUComputationRenderer.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import type { CoreState } from '../types/ultron';
import { coreMotion } from '../effects/particleModel/coreState';
import { NeuralCoreScene } from './NeuralCoreScene';

import {
  PARTICLE_COUNT,
  SHAPES,
  SIM_SIZE,
  geometryFromObject,
  sampleGeometry,
  sampledShape,
  type SampledModel,
  type ShapeId,
} from '../effects/particleModel/sampling';
import {
  POINTS_FRAGMENT,
  POINTS_VERTEX,
  POSITION_SHADER,
  VELOCITY_SHADER,
} from '../effects/particleModel/shaders';

function canCreateWebGL2(): boolean {
  if (typeof document === 'undefined') return false;
  try {
    return Boolean(document.createElement('canvas').getContext('webgl2'));
  } catch {
    return false;
  }
}

/** Controle que a cena expõe para a interface trocar o modelo. */
interface SceneHandle {
  /** `kick` sopra as partículas antes de irem para a forma nova. */
  setModel: (model: SampledModel, kick?: boolean) => void;
}

/**
 * Forma do modelo em cada atividade do agente. O núcleo é a forma principal
 * (repouso); as outras aparecem enquanto o agente faz o que elas representam.
 */
const ACTIVITY_SHAPE: Record<CoreState, ShapeId> = {
  idle: 'core',
  thinking: 'transformer', // camadas de atenção: o modelo raciocinando
  recording: 'core', // o núcleo, só que mais ativo (ritmo e pulso de coreState.ts)
  tool_executing: 'circuit', // trabalho correndo pelas trilhas
  approval_required: 'lock', // o agente travado, esperando a sua aprovação
};

const idle = (fn: () => void) => {
  if (typeof window.requestIdleCallback === 'function') window.requestIdleCallback(fn);
  else window.setTimeout(fn, 200);
};

const COUNT_LABEL = PARTICLE_COUNT.toLocaleString('pt-BR');

export interface ParticleModelProps {
  /** Estado do agente: o núcleo de partículas acelera, muda de tom e pulsa com ele. */
  coreState?: CoreState;
  /** O que o agente está fazendo agora ("Usando ferramentas…"). */
  statusLine?: string;
  /** Floating Companion: só as partículas, sem textos nem controles. */
  compact?: boolean;
}

/**
 * Núcleo do Ultron: o agente como um modelo de partículas simulado na GPU.
 * Em repouso fica na forma de núcleo; trabalhando, assume a forma da
 * atividade (transformer, circuito, cadeado) e acelera, muda de tom e
 * pulsa com o estado. Sem WebGL 2 (ou se a
 * GPU recusar a simulação), mostra a cena clássica do núcleo no lugar.
 */
export function ParticleModel({ coreState = 'idle', statusLine, compact = false }: ParticleModelProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const handleRef = useRef<SceneHandle | null>(null);
  const [shape, setShape] = useState<ShapeId | 'file'>(SHAPES[0].id);
  const shapeRef = useRef(shape);
  shapeRef.current = shape;
  const [fileName, setFileName] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [webgl2] = useState(canCreateWebGL2);
  const [gpuFailed, setGpuFailed] = useState(false);
  const supported = webgl2 && !gpuFailed;
  // O laço de animação lê o estado por aqui, sem recriar a cena.
  const motionRef = useRef(coreMotion(coreState));
  motionRef.current = coreMotion(coreState);
  const busy = coreState !== 'idle';

  useEffect(() => {
    const container = containerRef.current;
    if (!container || !supported) return;

    const size = () => ({
      width: Math.max(container.clientWidth, 200),
      height: Math.max(container.clientHeight, 200),
    });
    const initial = size();

    const renderer = new THREE.WebGLRenderer({ antialias: false, alpha: true, powerPreference: 'high-performance' });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(initial.width, initial.height);
    container.appendChild(renderer.domElement);

    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(40, initial.width / initial.height, 0.1, 100);
    camera.position.set(0, 0, 6.2);

    // ── Simulação na GPU ──────────────────────────────────────────────
    const gpu = new GPUComputationRenderer(SIM_SIZE, SIM_SIZE, renderer);
    const pos0 = gpu.createTexture();
    const vel0 = gpu.createTexture();
    const targetTexture = new THREE.DataTexture(
      new Float32Array(PARTICLE_COUNT * 4),
      SIM_SIZE,
      SIM_SIZE,
      THREE.RGBAFormat,
      THREE.FloatType,
    );

    // Entrada: as partículas começam espalhadas numa casca e se juntam.
    const start = pos0.image.data as Float32Array;
    for (let i = 0; i < PARTICLE_COUNT; i++) {
      const u = Math.random() * 2 - 1;
      const a = Math.random() * Math.PI * 2;
      const r = 5 + Math.random() * 4;
      const s = Math.sqrt(1 - u * u);
      start[i * 4] = Math.cos(a) * s * r;
      start[i * 4 + 1] = u * r;
      start[i * 4 + 2] = Math.sin(a) * s * r;
      start[i * 4 + 3] = 1;
    }

    const velVar = gpu.addVariable('textureVelocity', VELOCITY_SHADER, vel0);
    const posVar = gpu.addVariable('texturePosition', POSITION_SHADER, pos0);
    gpu.setVariableDependencies(velVar, [velVar, posVar]);
    gpu.setVariableDependencies(posVar, [velVar, posVar]);

    const velUniforms = velVar.material.uniforms;
    velUniforms.tTarget = { value: targetTexture };
    velUniforms.uRayOrigin = { value: new THREE.Vector3(0, 0, 100) };
    velUniforms.uRayDir = { value: new THREE.Vector3(0, 0, -1) };
    // Raio do quadro anterior: o cursor varre a faixa entre os dois, então
    // um movimento rápido não pula partículas.
    velUniforms.uPrevOrigin = { value: new THREE.Vector3(0, 0, 100) };
    velUniforms.uPrevDir = { value: new THREE.Vector3(0, 0, -1) };
    // Velocidade do cursor no espaço do modelo (unidades por segundo).
    velUniforms.uCursorVel = { value: new THREE.Vector3() };
    velUniforms.uRadius = { value: 0.45 };
    velUniforms.uStrength = { value: 45 };
    velUniforms.uActive = { value: 0 };
    velUniforms.uDelta = { value: 0 };
    velUniforms.uKick = { value: 0 };
    velUniforms.uTime = { value: 0 };
    velUniforms.uProcedural = { value: 0 };
    velUniforms.uClockRate = { value: 1 };
    velUniforms.uCoreTurb = { value: motionRef.current.turbulence };
    posVar.material.uniforms.uDelta = { value: 0 };

    const initError = gpu.init();
    if (initError) {
      // Sem simulação na GPU: a cena clássica assume.
      renderer.dispose();
      container.removeChild(renderer.domElement);
      setGpuFailed(true);
      return;
    }

    // ── Pontos ────────────────────────────────────────────────────────
    const geometry = new THREE.BufferGeometry();
    const reference = new Float32Array(PARTICLE_COUNT * 2);
    for (let i = 0; i < PARTICLE_COUNT; i++) {
      reference[i * 2] = ((i % SIM_SIZE) + 0.5) / SIM_SIZE;
      reference[i * 2 + 1] = (Math.floor(i / SIM_SIZE) + 0.5) / SIM_SIZE;
    }
    // A posição real vem da textura; este atributo só define a contagem.
    geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(PARTICLE_COUNT * 3), 3));
    geometry.setAttribute('reference', new THREE.BufferAttribute(reference, 2));
    const normalAttr = new THREE.BufferAttribute(new Float32Array(PARTICLE_COUNT * 3), 3);
    geometry.setAttribute('aNormal', normalAttr);
    const toneAttr = new THREE.BufferAttribute(new Float32Array(PARTICLE_COUNT), 1);
    geometry.setAttribute('aTone', toneAttr);

    const material = new THREE.ShaderMaterial({
      vertexShader: POINTS_VERTEX,
      fragmentShader: POINTS_FRAGMENT,
      uniforms: {
        tPosition: { value: null },
        tTarget: { value: targetTexture },
        uSize: { value: 0.0115 },
        uCalm: { value: 1 }, // a entrada também não pinta de vermelho
        uTime: { value: 0 },
        uProcedural: { value: 0 },
        uCoreMix: { value: 0 },
        uCoreTurb: { value: motionRef.current.turbulence },
        uCoreTint: { value: new THREE.Vector3(1, 1, 1) },
        uCoreGlow: { value: 1 },
        uFlow: { value: 0 },
        uFlowX: { value: 0 },
        uScale: { value: 1 },
        // Cores da interface, em tons intermediários: vermelho dessaturado,
        // rosado acinzentado, grafite e um contorno rosa claro.
        uBase: { value: new THREE.Color(0xa8605f) },
        uMid: { value: new THREE.Color(0x6e5d5e) },
        uShadow: { value: new THREE.Color(0x262122) },
        uHot: { value: new THREE.Color(0xc9b2b0) },
      },
    });
    const points = new THREE.Points(geometry, material);
    points.frustumCulled = false;
    scene.add(points);

    const setScale = (height: number) => {
      const fov = THREE.MathUtils.degToRad(camera.fov);
      material.uniforms.uScale.value = (height / (2 * Math.tan(fov / 2))) * renderer.getPixelRatio();
    };
    setScale(initial.height);

    handleRef.current = {
      setModel: ({ targets, normals, tones, procedural = false, flowHorizontal = false }, kick = false) => {
        toneAttr.array.set(tones);
        toneAttr.needsUpdate = true;
        velUniforms.uProcedural.value = procedural ? 1 : 0;
        material.uniforms.uProcedural.value = procedural ? 1 : 0;
        material.uniforms.uFlowX.value = flowHorizontal ? 1 : 0;
        if (kick) {
          velUniforms.uKick.value = 1.6;
          material.uniforms.uCalm.value = 1;
        }
        (targetTexture.image.data as Float32Array).set(targets);
        targetTexture.needsUpdate = true;
        normalAttr.array.set(normals);
        normalAttr.needsUpdate = true;
      },
    };
    handleRef.current.setModel(sampledShape(SHAPES[0].id));

    const ORIGIN = new THREE.Vector3();
    const ZERO = new THREE.Vector3();
    // ── Cursor ────────────────────────────────────────────────────────
    const ndc = new THREE.Vector2();
    const raycaster = new THREE.Raycaster();
    const localRay = new THREE.Ray();
    const inverse = new THREE.Matrix4();
    let pointerInside = false;
    let entered = false;
    let active = 0;
    // Ponto do cursor no plano que passa pelo centro do modelo, para medir
    // a velocidade do gesto.
    const cursorPoint = new THREE.Vector3();
    const lastPoint = new THREE.Vector3();
    const rawVel = new THREE.Vector3();
    const MAX_CURSOR_SPEED = 22;
    const tilt = { x: 0, y: 0 };

    const onMove = (e: PointerEvent) => {
      const rect = container.getBoundingClientRect();
      ndc.set(((e.clientX - rect.left) / rect.width) * 2 - 1, -((e.clientY - rect.top) / rect.height) * 2 + 1);
      if (!pointerInside) entered = true;
      pointerInside = true;
    };
    const onLeave = () => {
      pointerInside = false;
    };
    container.addEventListener('pointermove', onMove);
    container.addEventListener('pointerdown', onMove);
    container.addEventListener('pointerleave', onLeave);

    const onResize = () => {
      const { width, height } = size();
      camera.aspect = width / height;
      camera.updateProjectionMatrix();
      renderer.setSize(width, height);
      setScale(height);
    };
    const observer = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(onResize) : null;
    observer?.observe(container);

    // ── Laço ──────────────────────────────────────────────────────────
    const clock = new THREE.Clock();
    let raf = 0;
    // Relógio do núcleo: anda na velocidade do estado do agente. Acumular
    // (em vez de multiplicar o tempo) evita saltos quando o estado muda.
    let coreClock = 0;
    let rate = motionRef.current.speed;
    let pulseAmp = 0;
    let pulsePhase = 0;
    const tint = material.uniforms.uCoreTint.value as THREE.Vector3;
    const frame = () => {
      raf = requestAnimationFrame(frame);
      const dt = Math.min(clock.getDelta(), 1 / 30);
      const t = clock.elapsedTime;

      // Giro lento + inclinação seguindo o cursor.
      tilt.x += ((pointerInside ? ndc.y * 0.25 : 0) - tilt.x) * 0.03;
      tilt.y += ((pointerInside ? ndc.x * 0.35 : 0) - tilt.y) * 0.03;
      // Balanço em vez de giro completo: as formas ficam sempre de frente.
      points.rotation.set(-tilt.x + Math.sin(t * 0.2) * 0.08, Math.sin(t * 0.25) * 0.6 + tilt.y, 0);
      material.uniforms.uCalm.value = Math.max(0, material.uniforms.uCalm.value - dt * 0.45);
      // As cores do núcleo entram e saem aos poucos junto com a forma.
      const coreMix = material.uniforms.uCoreMix;
      coreMix.value += (material.uniforms.uProcedural.value - coreMix.value) * Math.min(1, dt * 1.6);
      // Transição suave entre estados (cerca de meio segundo).
      const motion = motionRef.current;
      const ease = Math.min(1, dt * 2.5);
      rate += (motion.speed - rate) * ease;
      coreClock += dt * rate;
      const turb = material.uniforms.uCoreTurb;
      turb.value += (motion.turbulence - turb.value) * ease;
      velUniforms.uCoreTurb.value = turb.value;
      tint.x += (motion.tint[0] - tint.x) * ease;
      tint.y += (motion.tint[1] - tint.y) * ease;
      tint.z += (motion.tint[2] - tint.z) * ease;
      material.uniforms.uFlow.value += (motion.flow - material.uniforms.uFlow.value) * ease;
      pulseAmp += (motion.pulse - pulseAmp) * ease;
      pulsePhase += dt * motion.pulseRate;
      material.uniforms.uCoreGlow.value = 1 + pulseAmp * (0.5 + 0.5 * Math.sin(pulsePhase));
      velUniforms.uClockRate.value = rate;
      velUniforms.uTime.value = coreClock;
      material.uniforms.uTime.value = coreClock;
      points.updateMatrixWorld();

      // Raio do cursor no espaço do modelo.
      raycaster.setFromCamera(ndc, camera);
      inverse.copy(points.matrixWorld).invert();
      localRay.copy(raycaster.ray).applyMatrix4(inverse);
      localRay.direction.normalize();
      // Entra na hora; sai devagar, para o rastro não sumir de uma vez.
      active = pointerInside ? 1 : active * Math.exp(-dt * 4);
      localRay.closestPointToPoint(ORIGIN, cursorPoint);
      const cursorVel = velUniforms.uCursorVel.value as THREE.Vector3;
      if (entered) {
        // Recém-entrado: sem varredura nem velocidade vindas de onde o
        // cursor saiu.
        entered = false;
        velUniforms.uRayOrigin.value.copy(localRay.origin);
        velUniforms.uRayDir.value.copy(localRay.direction);
        lastPoint.copy(cursorPoint);
        cursorVel.set(0, 0, 0);
      }
      velUniforms.uPrevOrigin.value.copy(velUniforms.uRayOrigin.value);
      velUniforms.uPrevDir.value.copy(velUniforms.uRayDir.value);
      velUniforms.uRayOrigin.value.copy(localRay.origin);
      velUniforms.uRayDir.value.copy(localRay.direction);
      rawVel.subVectors(cursorPoint, lastPoint).divideScalar(Math.max(dt, 1e-3));
      rawVel.clampLength(0, MAX_CURSOR_SPEED);
      lastPoint.copy(cursorPoint);
      // Suaviza só o bastante para quadros sem evento de mouse não zerarem
      // a velocidade.
      cursorVel.lerp(pointerInside ? rawVel : ZERO, 1 - Math.exp(-dt * 25));
      velUniforms.uActive.value = active;
      velUniforms.uDelta.value = dt;
      posVar.material.uniforms.uDelta.value = dt;

      gpu.compute();
      velUniforms.uKick.value = 0; // o sopro dura um passo só
      material.uniforms.tPosition.value = gpu.getCurrentRenderTarget(posVar).texture;
      renderer.render(scene, camera);
    };
    frame();

    return () => {
      cancelAnimationFrame(raf);
      observer?.disconnect();
      container.removeEventListener('pointermove', onMove);
      container.removeEventListener('pointerdown', onMove);
      container.removeEventListener('pointerleave', onLeave);
      handleRef.current = null;
      gpu.dispose();
      targetTexture.dispose();
      geometry.dispose();
      material.dispose();
      renderer.dispose();
      renderer.domElement.remove();
    };
  }, [supported]);

  const pickShape = (id: ShapeId) => {
    setShape(id);
    setFileName(null);
    setError(null);
    handleRef.current?.setModel(sampledShape(id), true);
  };

  // Prepara as formas de atividade em segundo plano para a primeira troca
  // não engasgar.
  useEffect(() => {
    if (!supported) return;
    for (const id of new Set(Object.values(ACTIVITY_SHAPE))) idle(() => sampledShape(id));
  }, [supported]);

  // A forma segue a atividade: o núcleo em repouso, outra forma enquanto o
  // agente trabalha. Uma forma escolhida à mão vale até o estado mudar; um
  // .glb aberto pelo usuário não é trocado.
  useEffect(() => {
    const current = shapeRef.current;
    const target = ACTIVITY_SHAPE[coreState];
    if (!supported || current === 'file' || current === target) return;
    pickShape(target);
  }, [supported, coreState]);

  const loadFile = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    try {
      const gltf = await new GLTFLoader().parseAsync(await file.arrayBuffer(), '');
      const geometry = geometryFromObject(gltf.scene);
      if (!geometry) throw new Error('o arquivo não tem malhas');
      handleRef.current?.setModel(sampleGeometry(geometry), true);
      geometry.dispose();
      setShape('file');
      setFileName(file.name);
      setError(null);
    } catch (err) {
      setError(`Não deu para ler ${file.name}: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  const motion = coreMotion(coreState);

  return (
    <section
      className={`particle-model particle-model--core ${compact ? 'particle-model--compact' : ''}`}
      data-testid="ultron-core"
      data-core-state={coreState}
    >
      {supported ? (
        <div ref={containerRef} className="particle-canvas" />
      ) : (
        <NeuralCoreScene coreState={coreState} statusLine={statusLine} compact={compact} />
      )}

      {supported && !compact && (
        <header className="graph-head particle-head">
          <div>
            <p
              className={`particle-state ${busy ? 'particle-state--busy' : ''}`}
              data-core-state={coreState}
            >
              {motion.label}
            </p>
            {busy && statusLine && <p className="particle-status">{statusLine}</p>}
            <p className="particle-sub">
              {COUNT_LABEL} partículas na GPU · passe o cursor para espalhar
            </p>
          </div>
        </header>
      )}

      {supported && !compact && (
        <div className="particle-controls" aria-label="Formas do núcleo">
          {SHAPES.map((s) => (
            <button
              key={s.id}
              type="button"
              className={`chip ${shape === s.id ? 'chip--active' : ''}`}
              aria-pressed={shape === s.id}
              onClick={() => pickShape(s.id)}
            >
              {s.label}
            </button>
          ))}
          <label className={`chip chip--file ${shape === 'file' ? 'chip--active' : ''}`}>
            {fileName ?? 'Abrir .glb'}
            <input type="file" accept=".glb,model/gltf-binary" onChange={loadFile} />
          </label>
        </div>
      )}

      {error && !compact && (
        <p className="particle-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
