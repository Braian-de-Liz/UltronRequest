import { useEffect, useRef, useState } from 'react';
import * as THREE from 'three';

import {
  INITIAL_KNOWLEDGE_EDGES,
  INITIAL_KNOWLEDGE_NODES,
} from '../services/ultronBridge';
import type { KnowledgeNode } from '../types/ultron';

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
  vault: 0x00f0ff,
  graphify: 0xa855f7,
  sqlite: 0x22c55e,
};

export function KnowledgeGraph3D() {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [selected, setSelected] = useState<KnowledgeNode>(INITIAL_KNOWLEDGE_NODES[0]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container || !canCreateWebGL()) return;

    const width = container.clientWidth || 720;
    const height = container.clientHeight || 460;

    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(52, width / height, 0.1, 100);
    camera.position.set(0, 0.8, 7.6);

    const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    renderer.setSize(width, height);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    container.innerHTML = '';
    container.appendChild(renderer.domElement);

    const graphGroup = new THREE.Group();
    scene.add(graphGroup);

    const nodePositions = new Map<string, THREE.Vector3>();
    const disposables: Array<{ dispose: () => void }> = [];

    for (const node of INITIAL_KNOWLEDGE_NODES) {
      const pos = new THREE.Vector3(...node.position);
      nodePositions.set(node.id, pos);

      const sphereGeo = new THREE.SphereGeometry(node.id === 'core' ? 0.38 : 0.24, 24, 24);
      const sphereMat = new THREE.MeshStandardMaterial({
        color: SOURCE_COLORS[node.source],
        emissive: SOURCE_COLORS[node.source],
        emissiveIntensity: 0.75,
        metalness: 0.6,
        roughness: 0.2,
      });
      const mesh = new THREE.Mesh(sphereGeo, sphereMat);
      mesh.position.copy(pos);
      graphGroup.add(mesh);

      const haloGeo = new THREE.RingGeometry(0.32, 0.36, 32);
      const haloMat = new THREE.MeshBasicMaterial({
        color: SOURCE_COLORS[node.source],
        side: THREE.DoubleSide,
        transparent: true,
        opacity: 0.45,
      });
      const halo = new THREE.Mesh(haloGeo, haloMat);
      halo.position.copy(pos);
      graphGroup.add(halo);

      disposables.push(sphereGeo, sphereMat, haloGeo, haloMat);
    }

    for (const edge of INITIAL_KNOWLEDGE_EDGES) {
      const from = nodePositions.get(edge.from);
      const to = nodePositions.get(edge.to);
      if (!from || !to) continue;
      const lineGeo = new THREE.BufferGeometry().setFromPoints([from, to]);
      const lineMat = new THREE.LineBasicMaterial({
        color: 0x00f0ff,
        transparent: true,
        opacity: 0.38,
      });
      const line = new THREE.Line(lineGeo, lineMat);
      graphGroup.add(line);
      disposables.push(lineGeo, lineMat);
    }

    const ambient = new THREE.AmbientLight(0xffffff, 0.7);
    scene.add(ambient);
    const keyLight = new THREE.PointLight(0x00f0ff, 4, 25);
    keyLight.position.set(5, 5, 6);
    scene.add(keyLight);

    let rafId = 0;
    const animate = () => {
      rafId = window.requestAnimationFrame(animate);
      graphGroup.rotation.y += 0.0045;
      graphGroup.rotation.x = Math.sin(Date.now() * 0.0005) * 0.12;
      renderer.render(scene, camera);
    };
    animate();

    return () => {
      window.cancelAnimationFrame(rafId);
      for (const item of disposables) item.dispose();
      renderer.dispose();
    };
  }, []);

  return (
    <section className="graph-3d-panel" data-testid="knowledge-graph-3d">
      <div className="graph-3d-header">
        <div>
          <h2>3D Knowledge Graph · Vault FTS5 + Graphify</h2>
          <p>Constelação interativa de notas Markdown, entidades do código e memória operacional</p>
        </div>
        <div className="graph-legend">
          <span className="legend-pill legend-vault">Vault</span>
          <span className="legend-pill legend-graphify">Graphify</span>
          <span className="legend-pill legend-sqlite">SQLite</span>
        </div>
      </div>

      <div className="graph-3d-body">
        <div ref={containerRef} className="graph-3d-canvas" />
        <div className="graph-node-inspector">
          <div className="inspector-badge">{selected.source.toUpperCase()} · {selected.cluster}</div>
          <h3>{selected.label}</h3>
          <p>{selected.summary}</p>
          <div className="graph-node-chips">
            {INITIAL_KNOWLEDGE_NODES.map((node) => (
              <button
                key={node.id}
                type="button"
                className={`node-chip ${selected.id === node.id ? 'node-chip--active' : ''}`}
                onClick={() => setSelected(node)}
              >
                {node.label}
              </button>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
