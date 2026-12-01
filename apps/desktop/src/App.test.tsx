import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'bun:test';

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

  it('sends a message and gets a reply clearly labelled as simulated', async () => {
    const user = userEvent.setup();
    render(<App />);

    expect(screen.getByTestId('demo-badge')).toHaveTextContent('Demonstração');

    const input = screen.getByPlaceholderText(/Envie um comando/i);
    await user.type(input, 'Analisar projeto{enter}');

    expect(screen.getByText('Analisar projeto')).toBeInTheDocument();
    expect(screen.getByText(/\[Simulação/)).toBeInTheDocument();
    expect(screen.queryByText(/Nenhuma violação/i)).not.toBeInTheDocument();
  });

  it('never claims policy checks or execution for destructive requests (C3)', async () => {
    const user = userEvent.setup();
    render(<App />);

    const input = screen.getByPlaceholderText(/Envie um comando/i);
    await user.type(input, 'rode rm -rf / no terminal{enter}');

    const chat = screen.getByTestId('chat-messages');
    expect(chat).not.toHaveTextContent(/Nenhuma violação|registrados na trilha|Execução concluída/i);
    expect(chat).toHaveTextContent(/nada foi executado/i);

    await user.click(screen.getByRole('button', { name: 'Auditoria' }));
    const audit = screen.getByTestId('agent-monitor-panel');
    expect(audit).not.toHaveTextContent(/Transcrição concluída|Recuperação contextual|Turno concluído/i);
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
    expect(screen.getByText(/Aprovação registrada para browser\.submit_form/i)).toHaveTextContent(
      /nada foi executado/i,
    );
  });

  it('locks the rest of the UI while an approval is pending (C4)', async () => {
    const user = userEvent.setup();
    render(<App />);

    const input = screen.getByPlaceholderText(/Envie um comando/i);
    await user.type(input, 'publicar build A{enter}');
    const hash = screen.getByTestId('approval-call-hash').textContent;
    expect(screen.getByTestId('approval-modal')).toHaveTextContent('publicar build A');

    // O campo fica desabilitado e o resto da interface inerte.
    expect(input).toBeDisabled();
    expect(screen.getByRole('main', { hidden: true })).toHaveAttribute('inert');

    // Mesmo forçando o envio do formulário, a pendência não é substituída.
    fireEvent.change(input, { target: { value: 'deploy build B' } });
    fireEvent.submit(input.closest('form')!);
    expect(screen.getByTestId('approval-call-hash').textContent).toBe(hash);
    expect(screen.getByTestId('approval-modal')).not.toHaveTextContent('deploy build B');
    expect(screen.queryByText('deploy build B')).not.toBeInTheDocument();

    // O foco começa em "Negar" e não sai do modal com Tab.
    expect(screen.getByRole('button', { name: 'Negar Execução' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'Aprovar Esta Chamada' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'Negar Execução' })).toHaveFocus();

    // Aprovar resolve exatamente a chamada A, e a interface volta a funcionar.
    await user.click(screen.getByRole('button', { name: /Aprovar Esta Chamada/i }));
    expect(screen.queryByTestId('approval-modal')).not.toBeInTheDocument();
    expect(input).toBeEnabled();
    expect(input).toHaveValue('deploy build B');
  });

  it('denies the pending call when Escape is pressed', async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole('button', { name: /Publicar build de release/i }));
    await user.keyboard('{Escape}');

    expect(screen.queryByTestId('approval-modal')).not.toBeInTheDocument();
    expect(screen.getByText(/negada pelo usuário/i)).toBeInTheDocument();
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'idle');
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

  it('shows the particle core on the main view, with the classic scene as WebGL 2 fallback', () => {
    render(<App />);

    // Núcleo e Modelo são uma tela só.
    expect(screen.queryByRole('button', { name: 'Modelo' })).not.toBeInTheDocument();
    const core = screen.getByTestId('ultron-core');
    expect(core).toHaveAttribute('data-core-state', 'idle');
    // jsdom não tem WebGL 2: a cena clássica assume dentro do núcleo.
    expect(core).toContainElement(screen.getByTestId('neural-core-3d'));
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
