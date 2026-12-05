import { useEffect, useMemo, useRef, useState } from 'react';
import * as THREE from 'three';

import {
  INITIAL_KNOWLEDGE_EDGES,
  INITIAL_KNOWLEDGE_NODES,
} from '../services/ultronBridge';
import type { KnowledgeEdge, KnowledgeNode } from '../types/ultron';

function canCreateWebGL(): boolean {
  if (typeof window === 'undefined' || typeof document === 'undefined') return false;
  try {
    const canvas = document.createElement('canvas');
    return Boolean(canvas.getContext('webgl2') || canvas.getContext('webgl'));
  } catch {
    return false;
  }
}

const SOURCE_COLORS: Record<KnowledgeNode['source'], number> = {
  vault: 0xff2d3d,
  graphify: 0xff7a4d,
  sqlite: 0xf3d3c8,
};

const SPREAD = 1.3;

/** Deterministic PRNG so the constellation looks the same on every load. */
function mulberry32(seed: number) {
  let a = seed;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function makeGlowTexture(): THREE.Texture {
  const size = 128;
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (ctx) {
    const g = ctx.createRadialGradient(size / 2, size / 2, 0, size / 2, size / 2, size / 2);
    g.addColorStop(0, 'rgba(255,255,255,1)');
    g.addColorStop(0.18, 'rgba(255,255,255,0.75)');
    g.addColorStop(0.45, 'rgba(255,255,255,0.18)');
    g.addColorStop(1, 'rgba(255,255,255,0)');
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, size, size);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}

function bezierPoint(a: THREE.Vector3, c: THREE.Vector3, b: THREE.Vector3, t: number, out: THREE.Vector3) {
  const u = 1 - t;
  out.set(
    u * u * a.x + 2 * u * t * c.x + t * t * b.x,
    u * u * a.y + 2 * u * t * c.y + t * t * b.y,
    u * u * a.z + 2 * u * t * c.z + t * t * b.z,
  );
  return out;
}

interface KnowledgeGraph3DProps {
  /** Notas do vault; sem elas, a constelação de exemplo do modo demonstração. */
  nodes?: KnowledgeNode[];
  edges?: KnowledgeEdge[];
}

export function KnowledgeGraph3D({ nodes, edges }: KnowledgeGraph3DProps = {}) {
  const NODES = nodes && nodes.length > 0 ? nodes : INITIAL_KNOWLEDGE_NODES;
  const nodeById = useMemo(() => new Map(NODES.map((n) => [n.id, n])), [NODES]);
  const EDGES = useMemo(
    () =>
      (nodes && nodes.length > 0 ? (edges ?? []) : INITIAL_KNOWLEDGE_EDGES).filter(
        (e) => nodeById.has(e.from) && nodeById.has(e.to),
      ),
    [edges, nodeById, nodes],
  );
  const containerRef = useRef<HTMLDivElement | null>(null);
  const labelRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const [selectedState, setSelected] = useState<KnowledgeNode>(NODES[0]);
  const selected = nodeById.get(selectedState.id) ?? NODES[0];
  const selectedIdRef = useRef(selected.id);
  selectedIdRef.current = selected.id;
  const [webgl, setWebgl] = useState(true);
  const hoverRef = useRef(false);

  // Um vizinho aparece uma vez só, mesmo com link nos dois sentidos.
  const connections = useMemo(() => {
    const seen = new Set<string>();
    return EDGES.filter((e) => e.from === selected.id || e.to === selected.id).flatMap((e) => {
      const otherId = e.from === selected.id ? e.to : e.from;
      if (seen.has(otherId)) return [];
      seen.add(otherId);
      return [{ relation: e.relation, node: nodeById.get(otherId) }];
    });
  }, [EDGES, nodeById, selected.id]);
  const sources = useMemo(() => new Set(NODES.map((n) => n.source)), [NODES]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    if (!canCreateWebGL()) {
      setWebgl(false);
      return;
    }

    const rand = mulberry32(7);
    const getSize = () => ({
      width: Math.max(container.clientWidth, 200),
      height: Math.max(container.clientHeight, 200),
    });
    const { width, height } = getSize();

    const scene = new THREE.Scene();
    scene.fog = new THREE.FogExp2(0x0a0909, 0.045);
    const camera = new THREE.PerspectiveCamera(48, width / height, 0.1, 200);
    let cameraDistance = 12.5;
    camera.position.set(0, 0.4, cameraDistance);

    const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    renderer.setSize(width, height);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    const canvasEl = renderer.domElement;
    container.querySelector('canvas')?.remove();
    container.prepend(canvasEl);

    const disposables: Array<{ dispose: () => void }> = [];
    const track = <T extends { dispose: () => void }>(d: T) => {
      disposables.push(d);
      return d;
    };

    const glowTex = track(makeGlowTexture());
    const graph = new THREE.Group();
    scene.add(graph);

    // ── Main nodes ────────────────────────────────────────────────
    const mainPos = new Map<string, THREE.Vector3>();
    const hitMeshes: THREE.Mesh[] = [];
    const nodeSprites = new Map<string, THREE.Sprite>();
    const hitGeo = track(new THREE.SphereGeometry(0.42, 12, 12));
    const hitMat = track(new THREE.MeshBasicMaterial({ visible: false }));

    for (const node of NODES) {
      const pos = new THREE.Vector3(...node.position).multiplyScalar(SPREAD);
      mainPos.set(node.id, pos);
      const color = new THREE.Color(SOURCE_COLORS[node.source]);
      const isCore = node.id === 'core';

      const halo = new THREE.Sprite(
        track(
          new THREE.SpriteMaterial({
            map: glowTex,
            color,
            transparent: true,
            opacity: 0.55,
            blending: THREE.AdditiveBlending,
            depthWrite: false,
          }),
        ),
      );
      halo.scale.setScalar(isCore ? 2.6 : 1.7);
      halo.position.copy(pos);
      graph.add(halo);
      nodeSprites.set(node.id, halo);

      const coreDot = new THREE.Sprite(
        track(
          new THREE.SpriteMaterial({
            map: glowTex,
            color: 0xffffff,
            transparent: true,
            opacity: 0.95,
            blending: THREE.AdditiveBlending,
            depthWrite: false,
          }),
        ),
      );
      coreDot.scale.setScalar(isCore ? 0.55 : 0.36);
      coreDot.position.copy(pos);
      graph.add(coreDot);

      const hit = new THREE.Mesh(hitGeo, hitMat);
      hit.position.copy(pos);
      hit.userData.nodeId = node.id;
      graph.add(hit);
      hitMeshes.push(hit);
    }

    // ── Satellite notes clustered around each node ──────────────
    interface Sat {
      parent: string;
      base: THREE.Vector3;
      phase: number;
      amp: number;
    }
    const sats: Sat[] = [];
    for (const node of NODES) {
      const center = mainPos.get(node.id)!;
      const count = node.id === 'core' ? 46 : 10 + Math.floor(rand() * 26);
      // Cada nuvem é um elipsoide próprio, inclinado ao acaso, em vez de uma bola.
      const stretch = new THREE.Vector3(0.6 + rand() * 0.9, 0.5 + rand() * 0.8, 0.6 + rand() * 0.9);
      const tilt = new THREE.Euler(rand() * Math.PI, rand() * Math.PI, rand() * Math.PI);
      for (let i = 0; i < count; i++) {
        const r = 0.25 + Math.pow(rand(), 1.4) * (node.id === 'core' ? 1.4 : 1.15);
        const theta = rand() * Math.PI * 2;
        const phi = Math.acos(2 * rand() - 1);
        const offset = new THREE.Vector3(
          r * Math.sin(phi) * Math.cos(theta),
          r * Math.sin(phi) * Math.sin(theta),
          r * Math.cos(phi),
        )
          .multiply(stretch)
          .applyEuler(tilt);
        sats.push({
          parent: node.id,
          base: center.clone().add(offset),
          phase: rand() * Math.PI * 2,
          amp: 0.03 + rand() * 0.07,
        });
      }
    }

    const satPositions = new Float32Array(sats.length * 3);
    const satColors = new Float32Array(sats.length * 3);
    const satSizes = new Float32Array(sats.length);
    sats.forEach((s, i) => {
      const c = new THREE.Color(SOURCE_COLORS[nodeById.get(s.parent)!.source]);
      c.lerp(new THREE.Color(0xffffff), rand() * 0.35);
      satColors.set([c.r, c.g, c.b], i * 3);
      satSizes[i] = 0.06 + rand() * 0.14;
    });
    const satGeo = track(new THREE.BufferGeometry());
    satGeo.setAttribute('position', new THREE.BufferAttribute(satPositions, 3));
    satGeo.setAttribute('color', new THREE.BufferAttribute(satColors, 3));
    satGeo.setAttribute('size', new THREE.BufferAttribute(satSizes, 1));
    const satMat = track(
      new THREE.ShaderMaterial({
        uniforms: {
          map: { value: glowTex },
          time: { value: 0 },
          pixelRatio: { value: renderer.getPixelRatio() },
        },
        vertexShader: `
          attribute float size;
          varying vec3 vColor;
          varying float vTwinkle;
          uniform float time;
          uniform float pixelRatio;
          void main() {
            vColor = color;
            vTwinkle = 0.65 + 0.35 * sin(time * 1.6 + position.x * 3.1 + position.y * 2.3);
            vec4 mv = modelViewMatrix * vec4(position, 1.0);
            gl_PointSize = size * 260.0 * pixelRatio / -mv.z;
            gl_Position = projectionMatrix * mv;
          }
        `,
        fragmentShader: `
          uniform sampler2D map;
          varying vec3 vColor;
          varying float vTwinkle;
          void main() {
            vec4 tex = texture2D(map, gl_PointCoord);
            gl_FragColor = vec4(vColor * vTwinkle, tex.a * vTwinkle);
          }
        `,
        vertexColors: true,
        transparent: true,
        depthWrite: false,
        blending: THREE.AdditiveBlending,
      }),
    );
    graph.add(new THREE.Points(satGeo, satMat));

    // ── Web of fine links (parent→satellite, satellite↔satellite, cross-cluster) ─
    const mainIds = NODES.map((n) => n.id);
    const satIndexByParent = new Map<string, number[]>();
    sats.forEach((s, i) => {
      const list = satIndexByParent.get(s.parent) ?? [];
      list.push(i);
      satIndexByParent.set(s.parent, list);
    });
    // Endpoint encoding: >= 0 satellite index, < 0 main node (-(idx + 1)).
    const pairs: Array<[number, number]> = [];
    for (const [parent, list] of satIndexByParent) {
      const mainRef = -(mainIds.indexOf(parent) + 1);
      list.forEach((si, k) => {
        if (k % 2 === 0) pairs.push([mainRef, si]);
        // link to the nearest earlier satellite in the same cluster
        let best = -1;
        let bestD = Infinity;
        for (let j = 0; j < k; j++) {
          const d = sats[si].base.distanceToSquared(sats[list[j]].base);
          if (d < bestD) {
            bestD = d;
            best = list[j];
          }
        }
        if (best >= 0) pairs.push([si, best]);
      });
    }
    for (const edge of EDGES) {
      const a = satIndexByParent.get(edge.from) ?? [];
      const b = satIndexByParent.get(edge.to) ?? [];
      for (let k = 0; k < 2; k++) {
        pairs.push([a[Math.floor(rand() * a.length)], b[Math.floor(rand() * b.length)]]);
      }
    }

    const webPositions = new Float32Array(pairs.length * 6);
    const webColors = new Float32Array(pairs.length * 6);
    const colorOf = (ref: number) =>
      new THREE.Color(
        SOURCE_COLORS[
          nodeById.get(ref >= 0 ? sats[ref].parent : mainIds[-ref - 1])!.source
        ],
      );
    pairs.forEach(([a, b], i) => {
      const ca = colorOf(a);
      const cb = colorOf(b);
      webColors.set([ca.r, ca.g, ca.b, cb.r, cb.g, cb.b], i * 6);
    });
    const webGeo = track(new THREE.BufferGeometry());
    webGeo.setAttribute('position', new THREE.BufferAttribute(webPositions, 3));
    webGeo.setAttribute('color', new THREE.BufferAttribute(webColors, 3));
    const webMat = track(
      new THREE.LineBasicMaterial({
        vertexColors: true,
        transparent: true,
        opacity: 0.16,
        blending: THREE.AdditiveBlending,
        depthWrite: false,
      }),
    );
    graph.add(new THREE.LineSegments(webGeo, webMat));

    // ── Main curved edges with travelling pulses ─────────────────
    interface Edge {
      from: string;
      to: string;
      a: THREE.Vector3;
      b: THREE.Vector3;
      c: THREE.Vector3;
      mat: THREE.LineBasicMaterial;
      pulses: Array<{ sprite: THREE.Sprite; offset: number; speed: number }>;
    }
    const edges: Edge[] = [];
    const tmp = new THREE.Vector3();
    for (const e of EDGES) {
      const a = mainPos.get(e.from);
      const b = mainPos.get(e.to);
      if (!a || !b) continue;
      const mid = a.clone().add(b).multiplyScalar(0.5);
      const bend = mid.lengthSq() < 0.01 ? new THREE.Vector3(0, 1, 0) : mid.clone().normalize();
      const c = mid.add(bend.multiplyScalar(0.55 + rand() * 0.4));

      const segs = 64;
      const pts = new Float32Array((segs + 1) * 3);
      const cols = new Float32Array((segs + 1) * 3);
      const ca = new THREE.Color(SOURCE_COLORS[nodeById.get(e.from)!.source]);
      const cb = new THREE.Color(SOURCE_COLORS[nodeById.get(e.to)!.source]);
      for (let s = 0; s <= segs; s++) {
        const t = s / segs;
        bezierPoint(a, c, b, t, tmp);
        pts.set([tmp.x, tmp.y, tmp.z], s * 3);
        const col = ca.clone().lerp(cb, t);
        cols.set([col.r, col.g, col.b], s * 3);
      }
      const geo = track(new THREE.BufferGeometry());
      geo.setAttribute('position', new THREE.BufferAttribute(pts, 3));
      geo.setAttribute('color', new THREE.BufferAttribute(cols, 3));
      const mat = track(
        new THREE.LineBasicMaterial({
          vertexColors: true,
          transparent: true,
          opacity: 0.4,
          blending: THREE.AdditiveBlending,
          depthWrite: false,
        }),
      );
      graph.add(new THREE.Line(geo, mat));

      const pulses: Edge['pulses'] = [];
      for (let k = 0; k < 2; k++) {
        const sprite = new THREE.Sprite(
          track(
            new THREE.SpriteMaterial({
              map: glowTex,
              color: 0xffe2da,
              transparent: true,
              opacity: 0,
              blending: THREE.AdditiveBlending,
              depthWrite: false,
            }),
          ),
        );
        sprite.scale.setScalar(0.26);
        graph.add(sprite);
        pulses.push({ sprite, offset: rand(), speed: 0.12 + rand() * 0.14 });
      }
      edges.push({ from: e.from, to: e.to, a, b, c, mat, pulses });
    }

    // ── Selection ring ───────────────────────────────────────────
    const ringGeo = track(new THREE.RingGeometry(0.5, 0.52, 96));
    const ringMat = track(
      new THREE.MeshBasicMaterial({
        color: 0xffffff,
        transparent: true,
        opacity: 0.55,
        side: THREE.DoubleSide,
        depthWrite: false,
      }),
    );
    const ring = new THREE.Mesh(ringGeo, ringMat);
    graph.add(ring);
    const ring2Geo = track(new THREE.RingGeometry(0.66, 0.665, 96, 1, 0, Math.PI * 1.4));
    const ring2 = new THREE.Mesh(ring2Geo, ringMat);
    graph.add(ring2);

    // ── Background dust ──────────────────────────────────────────
    const dustCount = 900;
    const dustPos = new Float32Array(dustCount * 3);
    for (let i = 0; i < dustCount; i++) {
      const r = 9 + rand() * 26;
      const th = rand() * Math.PI * 2;
      const ph = Math.acos(2 * rand() - 1);
      dustPos.set(
        [r * Math.sin(ph) * Math.cos(th), r * Math.sin(ph) * Math.sin(th), r * Math.cos(ph)],
        i * 3,
      );
    }
    const dustGeo = track(new THREE.BufferGeometry());
    dustGeo.setAttribute('position', new THREE.BufferAttribute(dustPos, 3));
    const dustMat = track(
      new THREE.PointsMaterial({
        color: 0x8a5a55,
        size: 0.06,
        transparent: true,
        opacity: 0.5,
        depthWrite: false,
      }),
    );
    const dust = new THREE.Points(dustGeo, dustMat);
    scene.add(dust);

    // ── Interaction: drag to orbit, wheel to zoom, click to select ─
    let rotX = 0.18;
    let rotY = 0;
    let velY = 0.0016;
    let dragging = false;
    let moved = 0;
    let lastX = 0;
    let lastY = 0;
    let lastInteraction = -Infinity;
    const raycaster = new THREE.Raycaster();
    const ndc = new THREE.Vector2();

    const pick = (clientX: number, clientY: number): string | null => {
      const rect = canvasEl.getBoundingClientRect();
      ndc.set(
        ((clientX - rect.left) / rect.width) * 2 - 1,
        -((clientY - rect.top) / rect.height) * 2 + 1,
      );
      raycaster.setFromCamera(ndc, camera);
      const hit = raycaster.intersectObjects(hitMeshes, false)[0];
      return hit ? (hit.object.userData.nodeId as string) : null;
    };

    const onDown = (e: PointerEvent) => {
      dragging = true;
      moved = 0;
      lastX = e.clientX;
      lastY = e.clientY;
      canvasEl.setPointerCapture(e.pointerId);
    };
    const onMove = (e: PointerEvent) => {
      if (dragging) {
        const dx = e.clientX - lastX;
        const dy = e.clientY - lastY;
        moved += Math.abs(dx) + Math.abs(dy);
        rotY += dx * 0.005;
        rotX = Math.max(-1.2, Math.min(1.2, rotX + dy * 0.005));
        velY = dx * 0.0004;
        lastX = e.clientX;
        lastY = e.clientY;
        lastInteraction = performance.now();
      } else {
        canvasEl.style.cursor = pick(e.clientX, e.clientY) ? 'pointer' : 'grab';
      }
    };
    const onUp = (e: PointerEvent) => {
      dragging = false;
      if (canvasEl.hasPointerCapture(e.pointerId)) canvasEl.releasePointerCapture(e.pointerId);
      if (moved < 5) {
        const id = pick(e.clientX, e.clientY);
        const node = id ? nodeById.get(id) : undefined;
        if (node) setSelected(node);
      }
    };
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      cameraDistance = Math.max(5, Math.min(18, cameraDistance + e.deltaY * 0.006));
      lastInteraction = performance.now();
    };
    canvasEl.addEventListener('pointerdown', onDown);
    canvasEl.addEventListener('pointermove', onMove);
    canvasEl.addEventListener('pointerup', onUp);
    canvasEl.addEventListener('wheel', onWheel, { passive: false });
    canvasEl.style.cursor = 'grab';

    // Shift the scene a little to the right so the inspector card doesn't cover it.
    const applyView = (w: number, h: number) => {
      camera.aspect = w / h;
      camera.setViewOffset(w, h, -Math.min(150, w * 0.1), 0, w, h);
    };
    applyView(width, height);

    const handleResize = () => {
      const s = getSize();
      applyView(s.width, s.height);
      renderer.setSize(s.width, s.height);
    };
    const resizeObserver =
      typeof ResizeObserver !== 'undefined' ? new ResizeObserver(handleResize) : null;
    resizeObserver?.observe(container);

    // ── Animation loop ───────────────────────────────────────────
    const clock = new THREE.Clock();
    const world = new THREE.Vector3();
    const proj = new THREE.Vector3();
    const allPos: THREE.Vector3[] = sats.map((s) => s.base.clone());
    let rafId = 0;

    const animate = () => {
      rafId = window.requestAnimationFrame(animate);
      const t = clock.getElapsedTime();
      const sel = selectedIdRef.current;

      // orbit
      if (!dragging) {
        const idle = !hoverRef.current && performance.now() - lastInteraction > 2500;
        velY += ((idle ? 0.0016 : 0) - velY) * 0.03;
        rotY += velY;
      }
      graph.rotation.y = rotY;
      graph.rotation.x = rotX + Math.sin(t * 0.25) * 0.04;
      camera.position.z += (cameraDistance - camera.position.z) * 0.08;
      dust.rotation.y = t * 0.006;

      // satellites drift
      sats.forEach((s, i) => {
        const p = allPos[i];
        p.set(
          s.base.x + Math.sin(t * 0.7 + s.phase) * s.amp,
          s.base.y + Math.cos(t * 0.6 + s.phase * 1.3) * s.amp,
          s.base.z + Math.sin(t * 0.5 + s.phase * 0.7) * s.amp,
        );
        satPositions[i * 3] = p.x;
        satPositions[i * 3 + 1] = p.y;
        satPositions[i * 3 + 2] = p.z;
      });
      satGeo.attributes.position.needsUpdate = true;
      satMat.uniforms.time.value = t;

      pairs.forEach(([a, b], i) => {
        const pa = a >= 0 ? allPos[a] : mainPos.get(mainIds[-a - 1])!;
        const pb = b >= 0 ? allPos[b] : mainPos.get(mainIds[-b - 1])!;
        webPositions.set([pa.x, pa.y, pa.z, pb.x, pb.y, pb.z], i * 6);
      });
      webGeo.attributes.position.needsUpdate = true;

      // edges + pulses
      for (const e of edges) {
        const linked = e.from === sel || e.to === sel;
        e.mat.opacity += ((linked ? 0.95 : 0.22) - e.mat.opacity) * 0.08;
        for (const p of e.pulses) {
          const u = (t * p.speed + p.offset) % 1;
          bezierPoint(e.a, e.c, e.b, u, p.sprite.position);
          const mat = p.sprite.material as THREE.SpriteMaterial;
          mat.opacity = Math.sin(Math.PI * u) * (linked ? 1 : 0.45);
        }
      }

      // node halos breathe; selected one brighter
      for (const [id, sprite] of nodeSprites) {
        const base = id === 'core' ? 2.6 : 1.7;
        const isSel = id === sel;
        sprite.scale.setScalar(base * (1 + Math.sin(t * 1.4 + base) * 0.06) * (isSel ? 1.25 : 1));
        const mat = sprite.material as THREE.SpriteMaterial;
        mat.opacity += ((isSel ? 0.9 : 0.5) - mat.opacity) * 0.1;
      }

      // selection rings always face the camera
      const selPos = mainPos.get(sel);
      if (selPos) {
        ring.position.copy(selPos);
        ring2.position.copy(selPos);
        ring.quaternion.copy(camera.quaternion).premultiply(graph.quaternion.clone().invert());
        ring2.quaternion.copy(ring.quaternion);
        ring2.rotateZ(t * 0.8);
        ring.scale.setScalar(1 + Math.sin(t * 2.2) * 0.05);
      }

      renderer.render(scene, camera);

      // project HTML labels
      const { width: w, height: h } = getSize();
      for (const node of NODES) {
        const el = labelRefs.current.get(node.id);
        if (!el) continue;
        world.copy(mainPos.get(node.id)!).applyMatrix4(graph.matrixWorld);
        const depth = world.distanceTo(camera.position);
        proj.copy(world).project(camera);
        const x = (proj.x * 0.5 + 0.5) * w;
        const y = (-proj.y * 0.5 + 0.5) * h;
        const fade = Math.max(0.35, Math.min(1, 1.6 - depth / 14));
        el.style.transform = `translate(${x}px, ${y}px) translate(-50%, 22px)`;
        el.style.opacity = node.id === sel ? '1' : String(fade);
        el.style.zIndex = String(1000 - Math.round(depth * 10));
      }
    };
    animate();

    return () => {
      window.cancelAnimationFrame(rafId);
      resizeObserver?.disconnect();
      canvasEl.removeEventListener('pointerdown', onDown);
      canvasEl.removeEventListener('pointermove', onMove);
      canvasEl.removeEventListener('pointerup', onUp);
      canvasEl.removeEventListener('wheel', onWheel);
      for (const item of disposables) item.dispose();
      renderer.dispose();
      canvasEl.remove();
    };
  }, [EDGES, NODES, nodeById]);

  return (
    <section
      className={`graph ${webgl ? '' : 'graph--fallback'}`}
      data-testid="knowledge-graph-3d"
    >
      <div ref={containerRef} className="graph-canvas">
        <div className="graph-labels">
          {NODES.map((node) => (
            <button
              key={node.id}
              ref={(el) => {
                if (el) labelRefs.current.set(node.id, el);
                else labelRefs.current.delete(node.id);
              }}
              type="button"
              className={`graph-label graph-label--${node.source} ${
                selected.id === node.id ? 'graph-label--active' : ''
              }`}
              onClick={() => setSelected(node)}
              onPointerEnter={() => (hoverRef.current = true)}
              onPointerLeave={() => (hoverRef.current = false)}
            >
              {node.label}
            </button>
          ))}
        </div>
      </div>

      <header className="graph-head">
        <h2>Grafo de conhecimento</h2>
        <div className="legend">
          {sources.has('vault') && <span className="legend-item legend-item--vault">Vault</span>}
          {sources.has('graphify') && (
            <span className="legend-item legend-item--graphify">Graphify</span>
          )}
          {sources.has('sqlite') && <span className="legend-item legend-item--sqlite">SQLite</span>}
        </div>
      </header>

      <aside className="inspector">
        <span className="eyebrow">
          {selected.source} · {selected.cluster}
        </span>
        <h3>{selected.label}</h3>
        <p>{selected.summary}</p>
        {connections.length > 0 && (
          <ul className="connections">
            {connections.map(
              (c) =>
                c.node && (
                  <li key={`${c.relation}-${c.node.id}`}>
                    <button
                      type="button"
                      className="connection"
                      onClick={() => c.node && setSelected(c.node)}
                    >
                      <span className="connection-rel mono">{c.relation}</span>
                      <span className={`dot dot--${c.node.source}`} />
                      <span className="connection-name">{c.node.label}</span>
                    </button>
                  </li>
                ),
            )}
          </ul>
        )}
      </aside>

      <p className="graph-hint">Arraste para girar · role para aproximar · clique num nó</p>
    </section>
  );
}
