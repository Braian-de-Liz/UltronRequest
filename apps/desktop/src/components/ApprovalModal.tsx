import { ShieldAlert } from 'lucide-react';

import type { PendingApproval } from '../types/ultron';

interface ApprovalModalProps {
  approval: PendingApproval | null;
  onApprove: () => void;
  onDeny: () => void;
}

export function ApprovalModal({ approval, onApprove, onDeny }: ApprovalModalProps) {
  if (!approval) return null;

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="approval-title"
      data-testid="approval-modal"
    >
      <div className="modal">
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
            <dd>{approval.externalEffect ? 'Sim' : 'Não'}</dd>
          </div>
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
          <button type="button" className="btn btn--ghost" onClick={onDeny}>
            Negar Execução
          </button>
          <button type="button" className="btn btn--primary" onClick={onApprove}>
            Aprovar Esta Chamada
          </button>
        </div>
      </div>
    </div>
  );
}
