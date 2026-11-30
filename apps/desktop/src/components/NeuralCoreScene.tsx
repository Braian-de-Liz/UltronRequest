import { useEffect, useRef } from 'react';
import * as THREE from 'three';

import type { CoreState } from '../types/ultron';

interface NeuralCoreSceneProps {
  coreState: CoreState;
  statusLine?: string;
  compact?: boolean;
}

const STATE_PALETTE: Record<
  CoreState,
  {
    primary: number;
    secondary: number;
    accent: number;
    speed: number;
    turbulence: number;
    heading: string;
  }
> = {
  idle: {
    primary: 0xff3b3b,
    secondary: 0xb4161b,
    accent: 0xff8a8a,
    speed: 0.6,
    turbulence: 0.2,
    heading: 'Online',
  },
  thinking: {
    primary: 0xff5252,
    secondary: 0xd11a2a,
    accent: 0xffb3b3,
    speed: 1.5,
    turbulence: 0.36,
    heading: 'Pensando',
  },
  recording: {
    primary: 0xff6b6b,
    secondary: 0xe11d48,
    accent: 0xffd1d1,
    speed: 1.9,
    turbulence: 0.46,
    heading: 'Ouvindo',
  },
  tool_executing: {
    primary: 0xff8a3d,
    secondary: 0xc2410c,
    accent: 0xffc59a,
    speed: 1.35,
    turbulence: 0.32,
    heading: 'Executando',
  },
  approval_required: {
    primary: 0xff4d4d,
    secondary: 0xff1f3d,
    accent: 0xffffff,
    speed: 2.0,
    turbulence: 0.44,
    heading: 'Aprovação',
  },
};

function canCreateWebGL(): boolean {
  if (typeof window === 'undefined' || typeof document === 'undefined') return false;
  try {
    const canvas = document.createElement('canvas');
    return Boolean(canvas.getContext('webgl2') || canvas.getContext('webgl'));
  } catch {
    return false;
  }
}

interface RibbonSpec {
  line: THREE.Line;
  geometry: THREE.BufferGeometry;
  material: THREE.LineBasicMaterial;
  baseRadius: number;
  freqA: number;
  freqB: number;
  phase: number;
  tiltX: number;
  tiltY: number;
  speedMult: number;
  useSecondary: boolean;
}

export function NeuralCoreScene({
  coreState,
  statusLine,
  compact = false,
}: NeuralCoreSceneProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const stateRef = useRef<CoreState>(coreState);
  stateRef.current = coreState;

  useEffect(() => {
    const container = containerRef.current;
    if (!container || !canCreateWebGL()) return;

    const getSize = () => ({
      width: Math.max(container.clientWidth || 640, 200),
      height: Math.max(container.clientHeight || 480, 200),
    });

    const initial = getSize();
    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(46, initial.width / initial.height, 0.1, 100);
    camera.position.z = compact ? 6.6 : 6.0;

    const renderer = new THREE.WebGLRenderer({
      antialias: true,
      alpha: true,
      powerPreference: 'high-performance',
    });
    renderer.setSize(initial.width, initial.height);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    container.innerHTML = '';
    container.appendChild(renderer.domElement);

    const vortexGroup = new THREE.Group();
    scene.add(vortexGroup);

    const disposables: Array<{ dispose: () => void }> = [];

    // 1. Flowing luminous plasma energy ribbons (organic undulating 3D loops)
    const ribbonCount = 13;
    const segments = 160;
    const ribbons: RibbonSpec[] = [];

    for (let i = 0; i < ribbonCount; i++) {
      const positions = new Float32Array((segments + 1) * 3);
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));

      const useSecondary = i % 3 === 1;
      const material = new THREE.LineBasicMaterial({
        color: useSecondary
          ? STATE_PALETTE[stateRef.current].secondary
          : STATE_PALETTE[stateRef.current].primary,
        transparent: true,
        opacity: 0.34 + (i % 4) * 0.14,
        blending: THREE.AdditiveBlending,
      });

      const line = new THREE.Line(geometry, material);
      const tiltX = ((i / ribbonCount) - 0.5) * 0.95;
      const tiltY = ((i % 5) - 2) * 0.24;
      line.rotation.x = tiltX;
      line.rotation.y = tiltY;
      vortexGroup.add(line);

      ribbons.push({
        line,
        geometry,
        material,
        baseRadius: 1.55 + (i % 5) * 0.16,
        freqA: 2 + (i % 4),
        freqB: 3 + ((i + 2) % 5),
        phase: (i * Math.PI * 2) / ribbonCount,
        tiltX,
        tiltY,
        speedMult: 0.65 + (i % 4) * 0.22,
        useSecondary,
      });
      disposables.push(geometry, material);
    }

    // 2. Concentric precision HUD rings
    const hudRings: THREE.Mesh[] = [];
    const ringRadii = [0.92, 1.18, 1.44, 2.38];
    const ringOpacity = [0.22, 0.1, 0.18, 0.1];
    const ringMaterials: THREE.MeshBasicMaterial[] = [];

    for (let i = 0; i < ringRadii.length; i++) {
      const geo = new THREE.RingGeometry(ringRadii[i], ringRadii[i] + 0.012, 96);
      const mat = new THREE.MeshBasicMaterial({
        color: STATE_PALETTE[stateRef.current].accent,
        side: THREE.DoubleSide,
        transparent: true,
        opacity: ringOpacity[i],
        blending: THREE.AdditiveBlending,
      });
      const mesh = new THREE.Mesh(geo, mat);
      vortexGroup.add(mesh);
      hudRings.push(mesh);
      ringMaterials.push(mat);
      disposables.push(geo, mat);
    }

    // 3. Soft translucent inner core disc with glowing plasma aura
    const coreGeo = new THREE.CircleGeometry(0.76, 64);
    const coreMat = new THREE.MeshBasicMaterial({
      color: STATE_PALETTE[stateRef.current].secondary,
      transparent: true,
      opacity: 0.2,
      blending: THREE.AdditiveBlending,
    });
    const coreDisc = new THREE.Mesh(coreGeo, coreMat);
    vortexGroup.add(coreDisc);
    disposables.push(coreGeo, coreMat);

    // 4. Floating neural star/energy particles around the vortex 
    const particleCount = 420;
    const pPositions = new Float32Array(particleCount * 3);
    for (let i = 0; i < particleCount; i++) {
      const r = 1.65 + Math.random() * 3.8;
      const theta = Math.random() * Math.PI * 2;
      const phi = Math.acos(2 * Math.random() - 1);
      pPositions[i * 3] = r * Math.sin(phi) * Math.cos(theta);
      pPositions[i * 3 + 1] = r * Math.sin(phi) * Math.sin(theta);
      pPositions[i * 3 + 2] = r * Math.cos(phi) * 0.7;
    }
    const particleGeo = new THREE.BufferGeometry();
    particleGeo.setAttribute('position', new THREE.BufferAttribute(pPositions, 3));
    const particleMat = new THREE.PointsMaterial({
      color: STATE_PALETTE[stateRef.current].primary,
      size: 0.034,
      transparent: true,
      opacity: 0.7,
      blending: THREE.AdditiveBlending,
    });
    const particles = new THREE.Points(particleGeo, particleMat);
    vortexGroup.add(particles);
    disposables.push(particleGeo, particleMat);

    // Smooth mouse parallax
    const pointer = { x: 0, y: 0 };
    const handlePointerMove = (e: MouseEvent) => {
      const rect = container.getBoundingClientRect();
      if (!rect.width || !rect.height) return;
      pointer.x = ((e.clientX - rect.left) / rect.width - 0.5) * 1.1;
      pointer.y = ((e.clientY - rect.top) / rect.height - 0.5) * 1.1;
    };
    window.addEventListener('mousemove', handlePointerMove);

    const handleResize = () => {
      const { width, height } = getSize();
      camera.aspect = width / height;
      camera.updateProjectionMatrix();
      renderer.setSize(width, height);
    };
    window.addEventListener('resize', handleResize);

    const resizeObserver =
      typeof ResizeObserver !== 'undefined' ? new ResizeObserver(handleResize) : null;
    resizeObserver?.observe(container);

    const targetPrimary = new THREE.Color();
    const targetSecondary = new THREE.Color();
    const targetAccent = new THREE.Color();
    const clock = new THREE.Clock();
    let rafId = 0;

    const animate = () => {
      rafId = window.requestAnimationFrame(animate);
      const t = clock.getElapsedTime();
      const palette = STATE_PALETTE[stateRef.current];

      targetPrimary.setHex(palette.primary);
      targetSecondary.setHex(palette.secondary);
      targetAccent.setHex(palette.accent);

      coreMat.color.lerp(targetSecondary, 0.06);
      particleMat.color.lerp(targetPrimary, 0.06);
      for (const rm of ringMaterials) {
        rm.color.lerp(targetAccent, 0.06);
      }

      // Animate flowing organic plasma waves on every ribbon
      for (const ribbon of ribbons) {
        ribbon.material.color.lerp(
          ribbon.useSecondary ? targetSecondary : targetPrimary,
          0.07,
        );
        const posAttr = ribbon.geometry.getAttribute('position') as THREE.BufferAttribute;
        const arr = posAttr.array as Float32Array;
        const waveTime = t * palette.speed * ribbon.speedMult;

        for (let s = 0; s <= segments; s++) {
          const angle = (s / segments) * Math.PI * 2;
          const wave1 = Math.sin(angle * ribbon.freqA + waveTime + ribbon.phase);
          const wave2 = Math.cos(angle * ribbon.freqB - waveTime * 1.35 + ribbon.phase);
          const radialOffset = (wave1 * 0.55 + wave2 * 0.45) * palette.turbulence;
          const r = ribbon.baseRadius + radialOffset;
          const zWave =
            Math.sin(angle * 2 + waveTime * 0.9 + ribbon.phase) * palette.turbulence * 1.15;

          const idx = s * 3;
          arr[idx] = Math.cos(angle) * r;
          arr[idx + 1] = Math.sin(angle) * r;
          arr[idx + 2] = zWave;
        }
        posAttr.needsUpdate = true;

        ribbon.line.rotation.z = t * 0.14 * palette.speed * ribbon.speedMult;
        ribbon.line.rotation.x =
          ribbon.tiltX + Math.sin(t * 0.4 + ribbon.phase) * 0.18;
      }

      const breath = 1 + Math.sin(t * (2.2 + palette.speed)) * 0.055;
      coreDisc.scale.setScalar(breath);
      hudRings[0].scale.setScalar(1 + Math.sin(t * 2.0) * 0.02);
      hudRings[2].rotation.z = -t * 0.2;

      particles.rotation.y = t * 0.05 * palette.speed;
      particles.rotation.z = t * 0.02;

      vortexGroup.rotation.y += (pointer.x * 0.35 - vortexGroup.rotation.y) * 0.04;
      vortexGroup.rotation.x += (pointer.y * 0.25 - vortexGroup.rotation.x) * 0.04;

      renderer.render(scene, camera);
    };

    animate();

    return () => {
      window.cancelAnimationFrame(rafId);
      resizeObserver?.disconnect();
      window.removeEventListener('mousemove', handlePointerMove);
      window.removeEventListener('resize', handleResize);
      for (const item of disposables) item.dispose();
      renderer.dispose();
    };
  }, [compact]);

  const palette = STATE_PALETTE[coreState];

  return (
    <div
      className={`core core--${coreState} ${compact ? 'core--compact' : ''}`}
      data-testid="neural-core-3d"
      data-core-state={coreState}
    >
      <div className="core-glow" aria-hidden="true" />
      <div ref={containerRef} className="core-canvas" />

      <div className="core-label">
        <span className="core-label-title">{palette.heading}</span>
        {statusLine && coreState !== 'idle' && (
          <span className="core-label-sub">{statusLine}</span>
        )}
      </div>
    </div>
  );
}
