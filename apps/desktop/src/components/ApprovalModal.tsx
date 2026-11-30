import { ShieldAlert, CheckCircle2, XCircle, Hash } from 'lucide-react';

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
      className="approval-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="approval-title"
      data-testid="approval-modal"
    >
      <div className="approval-card">
        <div className="approval-header">
          <ShieldAlert size={22} className="approval-icon" />
          <div>
            <h2 id="approval-title">Aprovação Humana Obrigatória ({approval.risk})</h2>
            <p>PolicyEngine bloqueou a execução até confirmação vinculada aos parâmetros exatos.</p>
          </div>
        </div>

        <div className="approval-meta">
          <div>
            <span className="meta-label">Ferramenta</span>
            <code>{approval.tool}</code>
          </div>
          <div>
            <span className="meta-label">Provedor</span>
            <code>{approval.providerId}</code>
          </div>
          <div>
            <span className="meta-label">Efeito Externo</span>
            <span className="risk-pill risk-l2">
              {approval.externalEffect ? 'SIM (Exige L2+)' : 'NÃO'}
            </span>
          </div>
        </div>

        <p className="approval-reason">{approval.reason}</p>

        <div className="approval-payload">
          <span className="meta-label">Parâmetros Exatos</span>
          <pre>{JSON.stringify(approval.input, null, 2)}</pre>
        </div>

        <div className="approval-hash" data-testid="approval-call-hash">
          <Hash size={14} />
          <span>Vínculo Criptográfico:</span>
          <code>{approval.callHash}</code>
        </div>

        <div className="approval-actions">
          <button
            type="button"
            className="btn-deny"
            onClick={onDeny}
          >
            <XCircle size={16} />
            Negar Execução
          </button>
          <button
            type="button"
            className="btn-approve"
            onClick={onApprove}
          >
            <CheckCircle2 size={16} />
            Aprovar Esta Chamada
          </button>
        </div>
      </div>
    </div>
  );
}
