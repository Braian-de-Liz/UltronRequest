import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';

import App from './App';

describe('ULTRON Neural HUD (App)', () => {
  it('renders the HUD with the 3D core and opens sessions and the audit monitor', async () => {
    const user = userEvent.setup();
    render(<App />);

    expect(screen.getByRole('heading', { name: 'Ultron' })).toBeInTheDocument();
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'idle');

    await user.click(screen.getByRole('button', { name: 'Sessões' }));
    expect(screen.getByTestId('sessions-panel')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Auditoria' }));
    expect(screen.getByTestId('agent-monitor-panel')).toBeInTheDocument();
  });

  it('creates a new session and switches to it', async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole('button', { name: 'Sessões' }));
    await user.click(screen.getByRole('button', { name: /Nova Sessão/i }));
    expect(screen.getByText(/Sessão Neural #/i)).toBeInTheDocument();
  });

  it('sends a message and displays response with SQLite/Vault provenance', async () => {
    const user = userEvent.setup();
    render(<App />);

    const input = screen.getByPlaceholderText(/Envie um comando/i);
    await user.type(input, 'Analisar projeto{enter}');

    expect(screen.getByText('Analisar projeto')).toBeInTheDocument();
    expect(screen.getByText(/Análise concluída com contexto operacional/i)).toBeInTheDocument();
  });

  it('opens L2 approval modal bound to cryptographic call hash and approves execution', async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole('button', { name: /Publicar build de release/i }));

    const modal = screen.getByTestId('approval-modal');
    expect(modal).toBeInTheDocument();
    expect(screen.getByTestId('approval-call-hash').textContent).toContain('sha256:');
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute(
      'data-core-state',
      'approval_required',
    );

    await user.click(screen.getByRole('button', { name: /Aprovar Esta Chamada/i }));
    expect(screen.queryByTestId('approval-modal')).not.toBeInTheDocument();
    expect(screen.getByText(/Aprovação concedida para browser\.submit_form/i)).toBeInTheDocument();
  });

  it('switches to the 3D knowledge graph and inspects nodes', async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole('button', { name: 'Grafo' }));
    expect(screen.getByTestId('knowledge-graph-3d')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Kiro ACP Client' }));
    expect(
      screen.getByText(/Cliente JSON-RPC 2\.0 sobre stdio com negociação de capacidades/i),
    ).toBeInTheDocument();
  });

  it('toggles Push-to-Talk recording state on the 3D neural core', async () => {
    const user = userEvent.setup();
    render(<App />);

    const ptt = screen.getByRole('button', { name: /Push-to-Talk/i });
    await user.click(ptt);
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'recording');

    await user.click(ptt);
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'idle');
  });
});
