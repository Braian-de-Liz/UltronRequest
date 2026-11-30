import '@testing-library/jest-dom/vitest';

// jsdom não implementa WebGL; devolve null de forma limpa para os componentes Three.js.
if (typeof HTMLCanvasElement !== 'undefined') {
  Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
    value: () => null,
    configurable: true,
  });
}
