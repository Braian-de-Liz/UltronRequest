import { useEffect, useRef, type KeyboardEvent } from 'react';
import { ShieldAlert } from 'lucide-react';

import { disintegrate } from '../effects/disintegrate';
import type { PendingApproval } from '../types/ultron';

interface ApprovalModalProps {
  approval: PendingApproval | null;
  /** Quantas aprovações aguardam na fila, contando a que está na tela. */
  queued?: number;
  onApprove: (approvalId: string) => void;
  onDeny: (approvalId: string) => void;
  /** Aprova a mesma ferramenta nesta conversa por um tempo. */
  onApproveFor?: (approvalId: string, minutes: number) => void;
}

/** Prazo oferecido no modal. */
export const GRANT_MINUTES = 15;

export function ApprovalModal({
  approval,
  queued = 1,
  onApprove,
  onDeny,
  onApproveFor,
}: ApprovalModalProps) {
  const modalRef = useRef<HTMLDivElement | null>(null);
  const denyRef = useRef<HTMLButtonElement | null>(null);
  const approvalId = approval?.id;

  // Cada nova aprovação começa com o foco na opção segura (negar).
  useEffect(() => {
    if (approvalId) denyRef.current?.focus();
  }, [approvalId]);

  if (!approval) return null;

  // Negar desfaz o pedido em partículas; a decisão segue na hora.
  const deny = () => {
    void disintegrate(modalRef.current, { sweepMs: 750, maxParticles: 16000 });
    onDeny(approval.id);
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      deny();
      return;
    }
    if (e.key !== 'Tab' || !modalRef.current) return;
    const focusable = modalRef.current.querySelectorAll<HTMLElement>('button:not([disabled])');
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    if (e.shiftKey && (active === first || !modalRef.current.contains(active))) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (active === last || !modalRef.current.contains(active))) {
      e.preventDefault();
      first.focus();
    }
  };

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="approval-title"
      data-testid="approval-modal"
      onKeyDown={handleKeyDown}
    >
      <div className="modal" ref={modalRef}>
        <div className="modal-head">
          <span className="modal-icon">
            <ShieldAlert size={18} />
          </span>
          <div>
            <h2 id="approval-title">Aprovação necessária · {approval.risk}</h2>
            <p>{approval.reason}</p>
          </div>
        </div>

        <dl className="modal-meta">
          <div>
            <dt>Ferramenta</dt>
            <dd className="mono">{approval.tool}</dd>
          </div>
          <div>
            <dt>Provedor</dt>
            <dd className="mono">{approval.providerId}</dd>
          </div>
          <div>
            <dt>Efeito externo</dt>
            <dd>{approval.externalEffect === undefined ? '—' : approval.externalEffect ? 'Sim' : 'Não'}</dd>
          </div>
          {approval.target && (
            <div data-testid="approval-target">
              <dt>Janela</dt>
              <dd>{approval.target}</dd>
            </div>
          )}
        </dl>

        <div className="modal-block">
          <span className="eyebrow">Parâmetros</span>
          <pre>{JSON.stringify(approval.input, null, 2)}</pre>
        </div>

        <div className="modal-hash" data-testid="approval-call-hash">
          <span className="eyebrow">Hash da chamada</span>
          <code>{approval.callHash}</code>
        </div>

        <div className="modal-actions">
          {queued > 1 && (
            <span className="modal-queue" data-testid="approval-queue">
              +{queued - 1} na fila
            </span>
          )}
          <button
            type="button"
            className="btn btn--ghost"
            ref={denyRef}
            onClick={deny}
          >
            Negar Execução
          </button>
          {approval.grantable && onApproveFor && (
            <button
              type="button"
              className="btn btn--ghost"
              title={`As próximas chamadas de ${approval.tool} nesta conversa${approval.target ? ', nesta mesma janela,' : ''} passam sem perguntar por ${GRANT_MINUTES} minutos`}
              onClick={() => onApproveFor(approval.id, GRANT_MINUTES)}
            >
              Aprovar por {GRANT_MINUTES} min
            </button>
          )}
          <button
            type="button"
            className="btn btn--primary"
            onClick={() => onApprove(approval.id)}
          >
            Aprovar Esta Chamada
          </button>
        </div>
      </div>
    </div>
  );
}
