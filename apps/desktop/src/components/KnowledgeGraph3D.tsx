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
  vault: 0xef4444,
  graphify: 0xfb923c,
  sqlite: 0xd4d4d4,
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
    camera.position.set(0, 0.6, 11);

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

      const sphereGeo = new THREE.SphereGeometry(node.id === 'core' ? 0.22 : 0.13, 24, 24);
      const sphereMat = new THREE.MeshBasicMaterial({
        color: SOURCE_COLORS[node.source],
      });
      const mesh = new THREE.Mesh(sphereGeo, sphereMat);
      mesh.position.copy(pos);
      graphGroup.add(mesh);

      disposables.push(sphereGeo, sphereMat);
    }

    for (const edge of INITIAL_KNOWLEDGE_EDGES) {
      const from = nodePositions.get(edge.from);
      const to = nodePositions.get(edge.to);
      if (!from || !to) continue;
      const lineGeo = new THREE.BufferGeometry().setFromPoints([from, to]);
      const lineMat = new THREE.LineBasicMaterial({
        color: 0xffffff,
        transparent: true,
        opacity: 0.14,
      });
      const line = new THREE.Line(lineGeo, lineMat);
      graphGroup.add(line);
      disposables.push(lineGeo, lineMat);
    }

    const handleResize = () => {
      const w = container.clientWidth;
      const h = container.clientHeight;
      if (!w || !h) return;
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    };
    const resizeObserver =
      typeof ResizeObserver !== 'undefined' ? new ResizeObserver(handleResize) : null;
    resizeObserver?.observe(container);

    let rafId = 0;
    const animate = () => {
      rafId = window.requestAnimationFrame(animate);
      graphGroup.rotation.y += 0.0025;
      graphGroup.rotation.x = Math.sin(Date.now() * 0.0005) * 0.12;
      renderer.render(scene, camera);
    };
    animate();

    return () => {
      window.cancelAnimationFrame(rafId);
      resizeObserver?.disconnect();
      for (const item of disposables) item.dispose();
      renderer.dispose();
    };
  }, []);

  return (
    <section className="panel graph" data-testid="knowledge-graph-3d">
      <header className="panel-head">
        <div>
          <h2>Grafo de conhecimento</h2>
          <p>Notas do Vault, entidades do código e memória operacional.</p>
        </div>
        <div className="legend">
          <span className="legend-item legend-item--vault">Vault</span>
          <span className="legend-item legend-item--graphify">Graphify</span>
          <span className="legend-item legend-item--sqlite">SQLite</span>
        </div>
      </header>

      <div className="graph-body">
        <div ref={containerRef} className="graph-canvas" />
        <div className="inspector">
          <span className="eyebrow">
            {selected.source} · {selected.cluster}
          </span>
          <h3>{selected.label}</h3>
          <p>{selected.summary}</p>
          <div className="node-list">
            {INITIAL_KNOWLEDGE_NODES.map((node) => (
              <button
                key={node.id}
                type="button"
                className={`node-btn ${selected.id === node.id ? 'node-btn--active' : ''}`}
                onClick={() => setSelected(node)}
              >
                <span className={`dot dot--${node.source}`} />
                {node.label}
              </button>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
