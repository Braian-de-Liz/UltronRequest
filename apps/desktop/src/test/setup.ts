// Segundo preload do `bun test` (o DOM vem de `dom.ts`): matchers do
// jest-dom e limpeza do Testing Library entre testes.
import { afterEach, expect } from 'bun:test';
import * as matchers from '@testing-library/jest-dom/matchers';
import { cleanup } from '@testing-library/react';

expect.extend(matchers);

// O React avisa quando atualizações acontecem fora de `act` sem isto.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

// Sem o Vitest, o Testing Library não desmonta sozinho entre os testes.
afterEach(() => {
  cleanup();
});

// jsdom não implementa WebGL; devolve null de forma limpa para os componentes Three.js.
if (typeof HTMLCanvasElement !== 'undefined') {
  Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
    value: () => null,
    configurable: true,
  });
}
