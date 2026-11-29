# UltronRequest

Camada pessoal de IA para desktop (Rust + Tauri v2). O planejamento está em
[`Specs-plan.md`](Specs-plan.md) (Plano Diretor) e [`TDD.md`](TDD.md) (estratégia test-first).

## Estado atual

Fase 1 (Core Foundation) concluída e Fase 2 (Claude Code Engine) em andamento,
apenas o backend. Ainda não há Tauri/React.

| Crate | Conteúdo |
| ----- | -------- |
| `ultron-events` | `UltronEvent` com `correlation_id` obrigatório e `EventBus` que nunca bloqueia o produtor |
| `ultron-storage` | SQLite em WAL, migrações versionadas com checksum, escritor único, backup (`VACUUM INTO`) |
| `ultron-core` | Portas `Clock` e `Ids`, máquina de estados de sessão, `SessionManager`, `UltronCore`, `ChatService` (turnos, cancelamento), `Secret`, logs JSON |
| `ultron-providers` | Contrato `AgentProvider` e adaptador `ClaudeCodeProvider` sobre o CLI oficial (`stream-json`, retomada, timeout, cancelamento) |
| `ultron-mcp` | MCP Server local em JSON-RPC 2.0 sobre stdio: escopo por projeto, negação por padrão e esquemas gerados por `schemars` |
| `ultron-testkit` | `ManualClock`, `SequentialIds`, `ScriptedAgent`, binário `fake-claude` e roteiros de contrato |

Fase 2 entregue até aqui: processo por turno, mapeamento de eventos do
`stream-json`, morte do processo, timeout, saída enorme, cancelamento sem
processo órfão, retomada após reinício do Core, conversa ponta a ponta com o
`fake-claude` persistida no SQLite e o MCP Server local com
`project_context` e `agent_session_status`. Pendente na fase: hooks
`PreToolUse` com o Policy Engine mínimo.

Migrações SQL ficam em `resources/migrations/`. Uma migração publicada nunca é editada: crie uma nova.

## Comandos

```powershell
cargo test --workspace              # suíte padrão: determinística e offline
cargo nextest run                   # runner padrão (requer: cargo install cargo-nextest --locked)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Os testes de contrato do Claude Code usam o binário `fake-claude` (crate
`ultron-testkit`), construído pelo próprio teste quando necessário. Para rodar
só esse contrato:

```powershell
cargo test -p ultron-providers --test claude_code
cargo test -p ultron-core --test claude_code
```

## MCP Server

O binário fala JSON-RPC 2.0 sobre stdio e expõe apenas as ferramentas
liberadas em `--allow`; sem a opção, nenhuma ferramenta é exposta.

```powershell
cargo run -p ultron-mcp -- --db .\ultron.sqlite --project amotif `
  --allow project_context,agent_session_status
```

Ferramentas desta entrega:

| Ferramenta | Retorno |
| ---------- | ------- |
| `project_context` | Sessões do Ultron, da mais recente para a mais antiga (até 50) |
| `agent_session_status` | Estado da sessão, quantidade de mensagens e sessões de agentes vinculadas |

O escopo por projeto limita **quais ferramentas** o agente vê e chama. O
isolamento das linhas por projeto (sessões de um projeto não aparecerem em
outro) depende de um campo de projeto nas sessões e entra junto com o Memory
Engine. Transporte em loopback com token e conformidade completa com a
especificação ficam para a Fase 5 (TDD.md).


