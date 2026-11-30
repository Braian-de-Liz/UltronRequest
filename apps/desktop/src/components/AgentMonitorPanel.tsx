import { Activity, ShieldCheck, Database } from 'lucide-react';

import type { AuditEvent } from '../types/ultron';

interface AgentMonitorPanelProps {
  events: AuditEvent[];
  expanded?: boolean;
}

export function AgentMonitorPanel({ events, expanded = false }: AgentMonitorPanelProps) {
  return (
    <aside
      className={`monitor-panel ${expanded ? 'monitor-panel--expanded' : ''}`}
      data-testid="agent-monitor-panel"
    >
      <div className="panel-heading">
        <Activity size={16} />
        <span>Agent &amp; Policy Audit Monitor</span>
        <span className="badge-count">{events.length}</span>
      </div>

      <div className="monitor-metrics">
        <div className="metric-box">
          <ShieldCheck size={14} />
          <span>Fail-Closed</span>
          <strong>ATIVO</strong>
        </div>
        <div className="metric-box">
          <Database size={14} />
          <span>SQLite WAL</span>
          <strong>LOCAL</strong>
        </div>
      </div>

      <ul className="audit-list">
        {events.map((evt) => (
          <li key={evt.id} className="audit-item">
            <div className="audit-item-top">
              <span className="audit-type">{evt.type}</span>
              <span className="audit-time">{evt.timestamp}</span>
            </div>
            <p className="audit-summary">{evt.summary}</p>
            <div className="audit-item-foot">
              <span className="audit-provider">{evt.providerId}</span>
              {evt.risk && <span className={`risk-pill risk-${evt.risk.toLowerCase()}`}>{evt.risk}</span>}
              {evt.decision && (
                <span className={`decision-pill decision-${evt.decision}`}>
                  {evt.decision}
                </span>
              )}
            </div>
          </li>
        ))}
      </ul>
    </aside>
  );
}
