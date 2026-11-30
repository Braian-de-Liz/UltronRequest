/**
 * Desintegração em partículas de elementos da interface.
 *
 * O elemento é rasterizado de forma síncrona (caixas, bordas e texto lidos do
 * layout real), então quem chama pode removê-lo do DOM logo em seguida: o
 * "fantasma" continua na tela num canvas sobreposto e se desfaz em cinzas que
 * sobem e esquentam até o vermelho do Ultron, varrendo da esquerda para a
 * direita.
 *
 * Sem canvas 2D (jsdom) ou com `prefers-reduced-motion`, nada acontece.
 */

export interface DisintegrateOptions {
  /** Recorta a captura à área visível deste elemento (ex.: lista com rolagem). */
  clipTo?: Element | null;
  /** Duração da varredura, em ms. */
  sweepMs?: number;
  /** Limite de partículas para o lote inteiro. */
  maxParticles?: number;
}

/** Cor das brasas: `--accent-strong`. */
const EMBER: readonly [number, number, number] = [242, 85, 90];

interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Particle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  r: number;
  g: number;
  b: number;
  a: number;
  size: number;
  delay: number;
  life: number;
  seed: number;
}

/**
 * Converte pixels rasterizados em partículas. Pura, para ser testável.
 * `originX/originY` posicionam a imagem na viewport; `sweepMs` distribui o
 * atraso pela coordenada horizontal.
 */
export function sampleParticles(
  data: Uint8ClampedArray,
  width: number,
  height: number,
  originX: number,
  originY: number,
  maxParticles: number,
  sweepMs: number,
  random: () => number = Math.random,
  /** Pixels da imagem por pixel CSS (devicePixelRatio da captura). */
  scale = 1,
): Particle[] {
  let opaque = 0;
  for (let i = 3; i < data.length; i += 4) if (data[i] > 24) opaque++;
  if (opaque === 0 || maxParticles <= 0) return [];

  const step = Math.max(1, Math.ceil(Math.sqrt(opaque / maxParticles)));
  const particles: Particle[] = [];
  for (let y = 0; y < height; y += step) {
    for (let x = 0; x < width; x += step) {
      const i = (y * width + x) * 4;
      const a = data[i + 3];
      if (a <= 24) continue;
      const along = width > 1 ? x / (width - 1) : 0;
      particles.push({
        x: originX + x / scale,
        y: originY + y / scale,
        vx: 0.02 + random() * 0.05,
        vy: -(0.02 + random() * 0.06),
        r: data[i],
        g: data[i + 1],
        b: data[i + 2],
        a: a / 255,
        size: step / scale,
        delay: along * sweepMs + (y / Math.max(1, height)) * sweepMs * 0.08 + random() * sweepMs * 0.25,
        life: 700 + random() * 900,
        seed: random() * Math.PI * 2,
      });
      if (particles.length >= maxParticles) return particles;
    }
  }
  return particles;
}

function intersect(a: Rect, b: Rect): Rect | null {
  const r = {
    left: Math.max(a.left, b.left),
    top: Math.max(a.top, b.top),
    right: Math.min(a.right, b.right),
    bottom: Math.min(a.bottom, b.bottom),
  };
  return r.right > r.left && r.bottom > r.top ? r : null;
}

function isTransparent(color: string): boolean {
  return (
    !color ||
    color === 'transparent' ||
    /rgba\([^)]*,\s*0\s*\)$/.test(color) ||
    /\/\s*0\s*\)$/.test(color)
  );
}

function roundedPath(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, style: CSSStyleDeclaration) {
  const radii = [
    style.borderTopLeftRadius,
    style.borderTopRightRadius,
    style.borderBottomRightRadius,
    style.borderBottomLeftRadius,
  ].map((v) => Math.min(parseFloat(v) || 0, w / 2, h / 2));
  ctx.beginPath();
  if (typeof ctx.roundRect === 'function') ctx.roundRect(x, y, w, h, radii);
  else ctx.rect(x, y, w, h);
}

function isHidden(el: Element): boolean {
  const style = getComputedStyle(el);
  return style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0';
}

function paintBox(ctx: CanvasRenderingContext2D, el: Element, ox: number, oy: number) {
  const style = getComputedStyle(el);
  const r = el.getBoundingClientRect();
  if (r.width <= 0 || r.height <= 0) return;
  const x = r.left - ox;
  const y = r.top - oy;
  if (!isTransparent(style.backgroundColor)) {
    roundedPath(ctx, x, y, r.width, r.height, style);
    ctx.fillStyle = style.backgroundColor;
    ctx.fill();
  }
  const bw = parseFloat(style.borderTopWidth) || 0;
  if (bw > 0 && style.borderTopStyle !== 'none' && !isTransparent(style.borderTopColor)) {
    roundedPath(ctx, x + bw / 2, y + bw / 2, r.width - bw, r.height - bw, style);
    ctx.lineWidth = bw;
    ctx.strokeStyle = style.borderTopColor;
    ctx.stroke();
  }
}

function paintText(ctx: CanvasRenderingContext2D, node: Text, range: Range, ox: number, oy: number) {
  const text = node.data;
  const parent = node.parentElement;
  if (!parent || !text.trim()) return;
  const style = getComputedStyle(parent);
  ctx.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  ctx.fillStyle = style.color;
  ctx.textBaseline = 'middle';
  for (const m of text.matchAll(/\S+/g)) {
    const start = m.index ?? 0;
    range.setStart(node, start);
    range.setEnd(node, start + m[0].length);
    const rects = range.getClientRects();
    if (rects.length === 1) {
      const wr = rects[0];
      ctx.fillText(m[0], wr.left - ox, wr.top - oy + wr.height / 2, wr.width + 1);
      continue;
    }
    // Palavra quebrada entre linhas: desenha caractere a caractere.
    for (let c = 0; c < m[0].length; c++) {
      range.setStart(node, start + c);
      range.setEnd(node, start + c + 1);
      const cr = range.getBoundingClientRect();
      if (cr.width > 0) ctx.fillText(m[0][c], cr.left - ox, cr.top - oy + cr.height / 2);
    }
  }
}

/** Desenha caixa, borda e texto de `root` e descendentes visíveis. */
function paintElement(ctx: CanvasRenderingContext2D, root: Element, ox: number, oy: number) {
  if (isHidden(root)) return;
  paintBox(ctx, root, ox, oy);
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
    acceptNode: (n) =>
      n.nodeType === Node.ELEMENT_NODE && isHidden(n as Element)
        ? NodeFilter.FILTER_REJECT
        : NodeFilter.FILTER_ACCEPT,
  });
  const range = document.createRange();
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (n.nodeType === Node.TEXT_NODE) paintText(ctx, n as Text, range, ox, oy);
    else paintBox(ctx, n as Element, ox, oy);
  }
}

function prefersReducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/* ───────────── Sobreposição compartilhada ───────────── */

let overlay: HTMLCanvasElement | null = null;
let overlayCtx: CanvasRenderingContext2D | null = null;
interface Batch {
  start: number;
  particles: Particle[];
  /** Captura nítida, desenhada à frente da varredura. */
  image: HTMLCanvasElement;
  left: number;
  top: number;
  width: number;
  height: number;
  sweepMs: number;
  done: () => void;
}

let batches: Batch[] = [];
let frame = 0;
let lastTick = 0;
const colorCache = new Map<number, string>();

function colorString(r: number, g: number, b: number): string {
  const key = ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3);
  let s = colorCache.get(key);
  if (!s) {
    s = `rgb(${(r >> 3) << 3},${(g >> 3) << 3},${(b >> 3) << 3})`;
    colorCache.set(key, s);
  }
  return s;
}

function ensureOverlay(): CanvasRenderingContext2D | null {
  if (overlay && overlayCtx) return overlayCtx;
  const canvas = document.createElement('canvas');
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  canvas.className = 'disintegrate-overlay';
  canvas.setAttribute('aria-hidden', 'true');
  document.body.appendChild(canvas);
  overlay = canvas;
  overlayCtx = ctx;
  resizeOverlay();
  window.addEventListener('resize', resizeOverlay);
  return ctx;
}

function resizeOverlay() {
  if (!overlay || !overlayCtx) return;
  const dpr = window.devicePixelRatio || 1;
  overlay.width = Math.round(window.innerWidth * dpr);
  overlay.height = Math.round(window.innerHeight * dpr);
  overlayCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
}

function teardownOverlay() {
  window.removeEventListener('resize', resizeOverlay);
  overlay?.remove();
  overlay = null;
  overlayCtx = null;
  frame = 0;
}

function tick(now: number) {
  const ctx = overlayCtx;
  if (!ctx) return;
  const dt = Math.min(48, now - (lastTick || now));
  lastTick = now;
  ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);

  const alive: Batch[] = [];
  for (const batch of batches) {
    let living = 0;
    const t0 = now - batch.start;
    // Tudo à direita da frente da varredura ainda é o elemento intacto.
    const { image, left, top, width, height, sweepMs } = batch;
    const front = Math.max(0, (t0 / sweepMs) * width);
    if (front < width) {
      const k = image.width / width;
      ctx.globalAlpha = 1;
      ctx.drawImage(
        image,
        front * k,
        0,
        (width - front) * k,
        image.height,
        left + front,
        top,
        width - front,
        height,
      );
    }
    for (const p of batch.particles) {
      const t = t0 - p.delay;
      if (t >= p.life) continue;
      living++;
      if (t <= 0) {
        // Parada na borda da varredura; adiante dela a captura nítida cobre.
        if (p.x - left >= front) continue;
        ctx.globalAlpha = p.a;
        ctx.fillStyle = colorString(p.r, p.g, p.b);
        ctx.fillRect(p.x, p.y, p.size, p.size);
        continue;
      }
      const k = t / p.life;
      // Vento para a direita, empuxo para cima e turbulência.
      p.vx += 0.00004 * dt;
      p.vy -= 0.00006 * dt;
      p.x += (p.vx + Math.sin(p.seed + t * 0.006) * 0.04) * dt;
      p.y += (p.vy + Math.cos(p.seed * 1.7 + t * 0.005) * 0.025) * dt;

      // Esquenta até a brasa e depois apaga.
      const heat = Math.min(1, k * 2.2);
      const r = p.r + (EMBER[0] - p.r) * heat;
      const g = p.g + (EMBER[1] - p.g) * heat;
      const b = p.b + (EMBER[2] - p.b) * heat;
      ctx.globalAlpha = Math.max(0, p.a * (1 - k) ** 1.6 * (0.6 + 0.4 * heat));
      ctx.fillStyle = colorString(r, g, b);
      const s = p.size * (1 - k * 0.5);
      ctx.fillRect(p.x, p.y, s, s);
    }
    if (living > 0) alive.push(batch);
    else batch.done();
  }
  ctx.globalAlpha = 1;
  batches = alive;

  if (batches.length > 0) {
    frame = requestAnimationFrame(tick);
  } else {
    lastTick = 0;
    teardownOverlay();
  }
}

/**
 * Captura `targets` agora e os desfaz em partículas. Retorna uma promessa que
 * resolve quando a animação termina (ou imediatamente, se não houver efeito).
 */
export function disintegrate(
  targets: Element | Iterable<Element> | null | undefined,
  options: DisintegrateOptions = {},
): Promise<void> {
  if (!targets || typeof document === 'undefined' || prefersReducedMotion()) return Promise.resolve();
  const list = targets instanceof Element ? [targets] : Array.from(targets);
  if (list.length === 0) return Promise.resolve();

  const ctx = ensureOverlay();
  if (!ctx) return Promise.resolve();

  const sweepMs = options.sweepMs ?? 900;
  const viewport: Rect = { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight };
  const clipRect = options.clipTo?.getBoundingClientRect();
  const clip = clipRect ? intersect(viewport, clipRect) : viewport;

  // Área total que os alvos ocupam na tela.
  let area: Rect | null = null;
  for (const el of list) {
    const r = el.getBoundingClientRect();
    const vis = clip && intersect(clip, r);
    if (!vis) continue;
    area = area
      ? {
          left: Math.min(area.left, vis.left),
          top: Math.min(area.top, vis.top),
          right: Math.max(area.right, vis.right),
          bottom: Math.max(area.bottom, vis.bottom),
        }
      : vis;
  }
  if (!area) {
    if (batches.length === 0) teardownOverlay();
    return Promise.resolve();
  }

  const left = Math.floor(area.left);
  const top = Math.floor(area.top);
  const width = Math.ceil(area.right) - left;
  const height = Math.ceil(area.bottom) - top;
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const scratch = document.createElement('canvas');
  scratch.width = Math.round(width * dpr);
  scratch.height = Math.round(height * dpr);
  const sctx = scratch.getContext('2d', { willReadFrequently: true });
  if (!sctx) return Promise.resolve();

  sctx.scale(dpr, dpr);
  for (const el of list) paintElement(sctx, el, left, top);
  const { data } = sctx.getImageData(0, 0, scratch.width, scratch.height);
  const particles = sampleParticles(
    data,
    scratch.width,
    scratch.height,
    left,
    top,
    options.maxParticles ?? 9000,
    sweepMs,
    Math.random,
    dpr,
  );
  if (particles.length === 0) {
    if (batches.length === 0) teardownOverlay();
    return Promise.resolve();
  }

  return new Promise<void>((resolve) => {
    batches.push({ start: performance.now(), particles, image: scratch, left, top, width, height, sweepMs, done: resolve });
    if (!frame) frame = requestAnimationFrame(tick);
  });
}
