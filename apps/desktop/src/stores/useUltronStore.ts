import { detectBackend } from '../services/backend';
import type { UltronStore } from './types';
import { useCoreStore } from './useCoreStore';
import { useDemoStore } from './useDemoStore';

export type { UltronStore } from './types';

/**
 * Com Core (app desktop ou ponte de desenvolvimento), a interface usa o
 * Ultron de verdade; sem ele, o modo demonstração. O backend não muda
 * durante a vida da janela, então a escolha do hook é estável.
 */
export function useUltronStore(): UltronStore {
  const backend = detectBackend();
  // eslint-disable-next-line react-hooks/rules-of-hooks
  return backend ? useCoreStore(backend) : useDemoStore();
}
