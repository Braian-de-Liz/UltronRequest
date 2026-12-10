import { useState, type FormEvent } from 'react';
import { Bell, Play, X } from 'lucide-react';
import type { AgendaItemDto } from '../services/backend';

export interface NewAgendaItem {
  kind: 'reminder' | 'task';
  text: string;
  /** Horário local `AAAA-MM-DD HH:MM`. */
  at: string;
  repeat: string;
}

interface AgendaPanelProps {
  items: AgendaItemDto[];
  onAdd: (item: NewAgendaItem) => Promise<boolean>;
  onCancel: (id: string) => void;
}

const REPEATS: Array<[string, string]> = [
  ['never', 'Uma vez'],
  ['daily', 'Todo dia'],
  ['weekdays', 'Dias úteis'],
  ['weekly', 'Toda semana'],
  ['hourly', 'De hora em hora'],
];

/** Lembretes e tarefas agendadas (também criados pelo próprio Ultron). */
export function AgendaPanel({ items, onAdd, onCancel }: AgendaPanelProps) {
  const [kind, setKind] = useState<'reminder' | 'task'>('reminder');
  const [text, setText] = useState('');
  const [when, setWhen] = useState('');
  const [repeat, setRepeat] = useState('never');
  const [saving, setSaving] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!text.trim() || !when || saving) return;
    setSaving(true);
    const ok = await onAdd({ kind, text: text.trim(), at: when.replace('T', ' '), repeat });
    setSaving(false);
    if (ok) {
      setText('');
      setWhen('');
      setRepeat('never');
    }
  };

  return (
    <section className="folders" aria-label="Agenda" data-testid="agenda-panel">
      <span className="eyebrow">Agenda</span>
      {items.length > 0 && (
        <ul className="folders-list">
          {items.map((item) => (
            <li key={item.id} className="folders-item">
              {item.kind === 'task' ? (
                <Play size={12} aria-label="Tarefa" />
              ) : (
                <Bell size={12} aria-label="Lembrete" />
              )}
              <span title={`${item.dueLabel} · ${item.repeatLabel}`}>
                <span className="mono">{item.dueLabel}</span>
                {item.repeat !== 'never' ? ` (${item.repeatLabel})` : ''} · {item.text}
              </span>
              <button
                type="button"
                className="folders-remove"
                aria-label={`Cancelar ${item.text}`}
                title="Cancelar"
                onClick={() => onCancel(item.id)}
              >
                <X size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <form className="folders-add folders-add--stack" onSubmit={submit}>
        <select
          className="folders-input"
          aria-label="Tipo"
          value={kind}
          onChange={(e) => setKind(e.target.value as 'reminder' | 'task')}
        >
          <option value="reminder">Lembrete (só avisa)</option>
          <option value="task">Tarefa (o Ultron executa)</option>
        </select>
        <input
          className="folders-input"
          aria-label={kind === 'task' ? 'Pedido da tarefa' : 'Texto do lembrete'}
          placeholder={kind === 'task' ? 'Resuma meus e-mails de hoje' : 'Tomar água'}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <input
          className="folders-input mono"
          type="datetime-local"
          aria-label="Quando"
          value={when}
          onChange={(e) => setWhen(e.target.value)}
        />
        <select
          className="folders-input"
          aria-label="Repetir"
          value={repeat}
          onChange={(e) => setRepeat(e.target.value)}
        >
          {REPEATS.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
        <button type="submit" className="btn btn--ghost" disabled={!text.trim() || !when || saving}>
          Agendar
        </button>
      </form>
      <p className="popover-note">
        Também dá para pedir na conversa: “me lembra às 15h de ligar para o banco”. Tarefas rodam com
        as mesmas aprovações de sempre.
      </p>
    </section>
  );
}
