import type { AuditEvent } from '../types/ultron';

interface AgentMonitorPanelProps {
  events: AuditEvent[];
}

export function AgentMonitorPanel({ events }: AgentMonitorPanelProps) {
  return (
    <section className="panel" data-testid="agent-monitor-panel">
      <header className="panel-head">
        <div>
          <h2>Auditoria</h2>
          <p>Decisões do PolicyEngine e eventos dos agentes, registrados localmente.</p>
        </div>
        <span className="count">{events.length}</span>
      </header>

      <ul className="audit-list">
        {events.map((evt) => (
          <li key={evt.id} className="audit-row">
            <span className="audit-time mono">{evt.timestamp}</span>
            <div className="audit-body">
              <span className="audit-type mono">{evt.type}</span>
              <p>{evt.summary}</p>
            </div>
            <div className="audit-tags">
              <span className="tag">{evt.providerId}</span>
              {evt.risk && (
                <span className={`tag ${evt.risk === 'L2' || evt.risk === 'L3' ? 'tag--hot' : ''}`}>
                  {evt.risk}
                </span>
              )}
              {evt.decision && (
                <span className={`tag tag--${evt.decision}`}>{evt.decision}</span>
              )}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
