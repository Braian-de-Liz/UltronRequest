import type { GrantDto, TimelineDto } from '../services/backend';

interface TimelinePanelProps {
  timeline: TimelineDto | null;
  daysAgo: number;
  onDay: (daysAgo: number) => void;
  grants: GrantDto[];
  onRevokeGrants: () => void;
}

const KIND_LABEL: Record<string, string> = {
  conversation: 'Conversa',
  action: 'Ação',
  approval: 'Aprovação',
  auto_approval: 'Pelo prazo',
  denied: 'Negado',
  agenda: 'Agenda',
  memory: 'Memória',
  problem: 'Problema',
};

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "O que o Ultron fez hoje": a linha do tempo do dia, em português. */
export function TimelinePanel({ timeline, daysAgo, onDay, grants, onRevokeGrants }: TimelinePanelProps) {
  const counts = timeline?.counts;
  return (
    <section className="timeline" aria-label="O que o Ultron fez" data-testid="timeline">
      <header className="timeline-head">
        <div>
          <span className="eyebrow">{daysAgo === 0 ? 'Hoje' : daysAgo === 1 ? 'Ontem' : timeline?.dateLabel}</span>
          <h2 className="timeline-title">O que o Ultron fez</h2>
        </div>
        <div className="timeline-nav">
          <button type="button" className="btn btn--ghost" onClick={() => onDay(daysAgo + 1)}>
            Dia anterior
          </button>
          <button
            type="button"
            className="btn btn--ghost"
            disabled={daysAgo === 0}
            onClick={() => onDay(Math.max(0, daysAgo - 1))}
          >
            Próximo dia
          </button>
        </div>
      </header>

      {counts && (
        <p className="timeline-counts" data-testid="timeline-counts">
          {plural(counts.conversations, 'conversa', 'conversas')} ·{' '}
          {plural(counts.actions, 'ação', 'ações')} · {plural(counts.approvals, 'aprovada', 'aprovadas')} ·{' '}
          {plural(counts.denied, 'negada', 'negadas')}
          {counts.autoApproved > 0 ? ` · ${counts.autoApproved} pelo prazo` : ''}
        </p>
      )}

      {grants.length > 0 && (
        <div className="timeline-grants" data-testid="grants">
          <span>
            Aprovado por um tempo:{' '}
            {grants.map((g) => `${g.tool} até ${g.untilLabel}`).join(', ')}
          </span>
          <button type="button" className="btn btn--ghost" onClick={onRevokeGrants}>
            Revogar
          </button>
        </div>
      )}

      {!timeline || timeline.entries.length === 0 ? (
        <p className="popover-note">Nada registrado neste dia.</p>
      ) : (
        <ol className="timeline-list">
          {timeline.entries.map((e, n) => (
            <li key={`${e.time}-${n}`} className={`timeline-item timeline-item--${e.kind}`}>
              <span className="mono timeline-time">{e.time}</span>
              <span className="timeline-kind">{KIND_LABEL[e.kind] ?? e.kind}</span>
              <span className="timeline-text">{e.text}</span>
              {e.provider && <span className="mono timeline-provider">{e.provider}</span>}
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
