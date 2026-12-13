# 01. Arquitetura

Camadas de baixo para cima: **eventos → storage → Core → provedores/segurança →
aplicação → interface**. Cada seção diz o que o código faz e, quando relevante, o
que o código **não** faz.

## 1. Eventos (`crates/ultron-events`)

- `UltronEvent<T>` (`event.rs`): `event_id`, `event_type`, `timestamp`,
  `correlation_id` (obrigatório; desserializar sem ele falha), `causation_id`
  (opcional), `source` e `payload`. `Event = UltronEvent<serde_json::Value>` é o
  tipo usado pelo bus e pelo storage.
- `EventSource` (`event.rs`): `System`, `Core`, `SessionManager`, `Provider { id }`, `Ui`.
- `Event::caused(...)` cria um evento filho: herda o `correlation_id` e aponta o
  `causation_id` para o pai.
- `EventBus` (`bus.rs`): envolve `tokio::sync::broadcast`. `publish` nunca bloqueia e
  devolve quantos assinantes receberam (0 não é erro). `subscribe_topic(prefixo)`
  filtra por `starts_with` no receptor. Um assinante lento recebe
  `RecvError::Lagged(n)`; um que cai não afeta os outros; panic de consumidor não
  derruba o bus. O bus **não persiste e não deduplica**: persistir é papel do `Store`.
- Convenção de uso no app: `correlation_id` de um evento de conversa é o **id da
  sessão**; eventos de sistema usam o `run_id` da execução do Core.

### Tipos canônicos (`types.rs`, 29 constantes)

| Grupo | Tipos |
| ----- | ----- |
| Sistema | `system.started`, `system.stopped` |
| Sessão | `session.created`, `.started`, `.updated`, `.completed`, `.failed` |
| Mensagem | `message.created` |
| Agente | `agent.session_created`, `.session_resumed`, `.text_delta`, `.tool_started`, `.tool_completed`, `.turn_completed`, `.turn_failed`, `.turn_cancelled`, `.died`, `.tool_round`, `.process_started`, `.process_exited` |
| Hooks | `hook.pre_tool_use`, `.post_tool_use`, `.session_start`, `.session_end`, `.notification`, `.stop` |
| Aprovação | `approval.requested`, `approval.resolved`, `approval.auto_approved` |

Eventos que o **app** cria como texto solto (sem constante em `types.rs`):
`agenda.reminder`, `agenda.task_started`, `agenda.task_done` (`ultron-app/src/app.rs`,
constantes `EVENT_REMINDER`, `EVENT_TASK_STARTED`, `EVENT_TASK_DONE`),
`voice.install_progress`/`voice.install_done`/`voice.piper_progress`/`voice.piper_done`
e `memory.summarized` (`EVENT_MEMORY_SAVED`). `ui.hotkey` e `ui.resync` nascem no
Tauri/ponte e só existem na interface.

`payload` é JSON livre: nada valida o conteúdo contra o `event_type`.

### Do Core para a interface

`UiEvent` (`ultron-app/src/dto.rs`, `impl From<&Event> for UiEvent`) copia o evento
quase inteiro: `kind` = `event_type`, `session_id` = `correlation_id`, `provider_id`
= id do `Provider` da fonte ou `payload.provider_id`. O Tauri emite cada evento em
`ultron://event`; a ponte HTTP de desenvolvimento envia por SSE em `/events`.

## 2. Storage (`crates/ultron-storage`)

- **`Store`** (`store.rs`): uma thread dedicada (`ultron-store-writer`) é dona da
  única conexão `rusqlite`; todo acesso, inclusive leitura, vira um job nessa fila
  (`std::sync::mpsc` sem limite). Isso elimina `SQLITE_BUSY` entre escritores.
- `Store::open`: `PRAGMA journal_mode = WAL` (exige o retorno `wal`),
  `synchronous = FULL`, `foreign_keys = ON`. `open_in_memory()` serve de fake nos testes.
- `backup_to(path)` usa `VACUUM INTO` (destino não pode existir). **Nada no app chama
  `backup_to`**; só os testes.
- Tempos gravados em RFC 3339 com nanossegundos e `Z`, para a ordem textual ser a
  ordem cronológica.

### Migrações (`resources/migrations`, embutidas com `include_str!`)

Uma migração publicada nunca é editada (checksum SHA-256 em `schema_migrations`;
alteração gera `MigrationChecksumMismatch`; banco mais novo que o código gera
`UnknownMigration`). Cada migração roda numa transação junto com o seu registro.

`0001_init.sql`:

| Tabela | Colunas |
| ------ | ------- |
| `sessions` | `id` PK, `title`, `state`, `created_at`, `updated_at` |
| `events` | `sequence` PK AUTOINCREMENT, `event_id` UNIQUE, `event_type`, `timestamp`, `correlation_id`, `causation_id`, `source` (JSON), `payload` (JSON); índice `(correlation_id, sequence)` |

`0002_messages_agent_sessions.sql`:

| Tabela | Colunas |
| ------ | ------- |
| `messages` | `id` PK, `session_id` FK, `role`, `content`, `created_at`; índice `(session_id, created_at, id)` |
| `agent_sessions` | PK `(session_id, provider_id)`, `provider_session_id`, `created_at`, `updated_at` |

Todas as tabelas são `STRICT`. `schema_migrations` é criada em código
(`migrations.rs`), não em arquivo SQL.

### Registros e idempotência

`save_session(SessionRecord, Option<Event>)` grava a sessão e o evento na **mesma
transação**. `append_message(MessageRecord, Vec<Event>)` idem. `append_event` é
idempotente por `event_id` (`ON CONFLICT DO NOTHING`, devolve a sequência original).
`agent_sessions` guarda o id da sessão no provedor, que permite **retomar** depois de
reiniciar.

**O que o schema não tem** (previsto no `Specs-plan.md` §6.1): `providers`,
`projects`, `tasks`, `conversations`, `agent_runs`, `agent_events`, `approvals`,
`permissions`, `memory_*`, `audit_events`, `index_jobs`. Aprovações vivem em memória e a
auditoria em arquivo JSONL. Sem paginação, retenção ou restauração de backup.
Sem `CHECK` em `sessions.state` e `messages.role`.

## 3. Core (`crates/ultron-core`)

### Portas

- `Clock`/`Ids` (`ports.rs`): `SystemClock` e `UuidV7Ids` em produção. O Core nunca
  chama `Utc::now()` direto.
- `ToolRuntime` (`tools.rs`): `run(ToolExecution) -> ToolOutput` e `definitions()`.
  Só pode ser chamada depois de um `Allow` auditado. `ToolOutput` carrega texto,
  `is_error` e imagens (valem só para a rodada atual).
- `ApprovalGate` (`approval.rs`): `request(ApprovalRequest) -> Approved|Denied|TimedOut`,
  `standing_approval()` (aprovação com prazo) e `grantable()`. O padrão do
  `NativeEngine` é `DenyAllGate` (nega tudo).
- `ContextProvider` (`context.rs`): devolve texto extra para o prompt de sistema de
  um turno. Não vira mensagem nem se acumula no histórico.
- `Sleeper` (`tools.rs`): espera injetável (testes de backoff sem tempo real).

### Máquina de estados da sessão (`session.rs`)

| De \ comando | start | interrupt | resume | complete | fail |
| ------------ | ----- | --------- | ------ | -------- | ---- |
| `Created` | Active | — | — | Completed | — |
| `Active` | — | Interrupted | — | Completed | Failed |
| `Interrupted` | — | — | Active | Completed | Failed |
| `Completed` / `Failed` | — | — | — | — | — |

`—` = `InvalidTransition`, sem efeito. A tabela de 25 pares está nos testes
(`TABLE`) e há um teste de propriedade com sequências aleatórias de comandos.
Eventos: `start` → `session.started`; `interrupt` e `resume` → `session.updated`;
`complete` → `session.completed`; `fail` → `session.failed`; criação →
`session.created`.

### `SessionManager` (`manager.rs`)

Um mutex serializa as transições (duas chamadas concorrentes não leem o mesmo estado
velho). Cada transição grava sessão + evento na mesma transação e só depois publica
no bus. `interrupt_active` é usado na inicialização.

### `UltronCore::start` (`core.rs`)

1. cria `data_dir`; 2. `Store::open(data_dir/ultron.db)`; 3. cria `EventBus`
(capacidade padrão 1024); 4. cria o `SessionManager`; 5. gera o `run_id`;
6. **marca toda sessão `Active` como `Interrupted`** (motivo `core_restart`), porque
depois de uma queda nenhuma está realmente ativa; 7. cria o `ChatService`;
8. emite `system.started` com `interrupted_sessions` no payload.
`shutdown` só emite `system.stopped`. `turn_timeout` padrão: 15 min (vale para o
`ChatService`, não para o `NativeEngine`, que tem o próprio em `NativeConfig`).

### `ChatService` (`chat.rs`) — modo agente externo

O Core **não chama LLM** neste modo (há teste que falha se o `ScriptedLlm` for usado).
Passos de `send`:

1. localiza o agente registrado; trava o *slot* `(sessão, provedor)` (serializa turnos
   da mesma conversa);
2. ajusta o estado da sessão (`Created` → start, `Interrupted` → resume; `Completed`
   e `Failed` → `SessionClosed`);
3. grava a mensagem do usuário + `message.created` na mesma transação;
4. abre a sessão do agente (`open_agent_session`): se há registro salvo e o
   provedor declara `session_resume`, tenta `resume`; se falhar, cria uma nova;
   grava em `agent_sessions` e emite `agent.session_created`/`agent.session_resumed`;
5. envia a mensagem e lê eventos até `TurnCompleted` com prazo total `turn_timeout`.

Mapeamento dos eventos do agente:

| Evento do provedor | Efeito |
| ------------------ | ------ |
| `TextDelta` | acumula a resposta, emite `agent.text_delta` |
| `ToolStarted` / `ToolCompleted` | emite `agent.tool_started` / `agent.tool_completed` |
| `TurnCompleted` | grava a resposta e `agent.turn_completed` na mesma transação |
| `Cancelled` | zera o slot, grava resposta parcial, `agent.turn_cancelled`, sessão `Interrupted` |
| `Failed` | grava parcial, `agent.turn_failed`; **não** zera o slot nem interrompe a sessão |
| canal fechado | agente morreu: `agent.died`, parcial, sessão `Interrupted` |
| prazo | `cancel` no provedor, `agent.turn_failed` (`timeout`), sessão `Interrupted` |

**Resposta parcial**: qualquer turno que não termina normalmente grava a mensagem do
assistente com o texto até ali + `⚠ Turno interrompido: <motivo>.`
(`INTERRUPTED_MARKER`, `partial: true` no evento). Assim a conversa nunca fica com
uma pergunta sem resposta depois de recarregar.

`cancel(sessão, provedor)` usa a tabela `active` (sem pegar o lock do slot, que fica
preso durante o turno). Sem turno ativo, devolve sucesso.

### `NativeEngine` (`native.rs`) — modo Nativo

Detalhado em `02-PROVEDORES.md` §4.

### Ecossistema e inteligência (`ecosystem.rs`, `intelligence.rs`)

Existem e têm testes, mas **o app não os usa** (nenhuma referência em
`ultron-app/src`):

- `ProcessObserver`: emite `agent.process_started`/`agent.process_exited` ao observar um
  `Child`.
- `HookIngestor`: converte payloads de hook (`PreToolUse`, `PostToolUse`, `SessionStart`,
  `SessionEnd`, `Notification`, `Stop`) em eventos `hook.*`. Payload malformado ou
  desconhecido vira aviso de log e `Ok(None)`. Não redige `tool_input`.
- `MultiAgentCoordinator`: delegação com política isolada (`DelegationSpec`: o
  agente delegado recebe só o `profile` e as `allowed_tools` declarados) e
  `verify_before_consolidation` (rejeita saída vazia, ferramenta sem regra no escopo
  delegado ou falha do verificador). Limites: não impõe a política ao provedor (devolve
  o `PolicyConfig` e confia no chamador), não tem timeout e não persiste a sessão
  delegada.
- `generalize_procedures`: dado ≥ 2 execuções com a mesma sequência de ferramentas,
  troca valores que variam por `{{chave_N}}` e devolve um procedimento sempre em
  `Proposed` (o enum só tem essa variante). `render_procedure_proposal` gera o Markdown.

### `Secret` e logs

`Secret<T>` (`secret.rs`) não implementa `Serialize`; `Debug` e `Display` imprimem
`[REDACTED]`; o acesso é `expose()`. Logs JSON por `tracing` (`logging.rs`,
`json_subscriber`/`init`). Não há camada de redação no log: a proteção depende de
usar `Secret`.

## 4. Dados em disco

Pasta de dados = `app_data_dir()` do Tauri (no Windows,
`%APPDATA%\dev.ultron.requests`), ou `--data-dir` na ponte de desenvolvimento
(padrão `.ultron-dev`).

| Arquivo / pasta | Quem escreve | Conteúdo |
| --------------- | ------------ | -------- |
| `ultron.db` | `Store` | sessões, eventos, mensagens, sessões de agentes |
| `vault-index.db` | `VaultIndex` | índice FTS5 + grafo de links do vault |
| `memoria/` | `ConversationMemory`, `Procedures` | vault próprio, quando não há `ULTRON_VAULT` |
| `config.json` | usuário e `AppConfig::save_*` | configuração (sem segredos) |
| `policy-audit.jsonl` | `JsonlAudit` | uma linha por decisão da política |
| `file-scope.json` | `scope::write_scope_file` | pastas liberadas/protegidas, relido pelo hook a cada chamada |
| `claude-policy.json` | `write_claude_policy` | regras + perfil do Claude Code |
| `claude-settings.json` | `UltronApp::start` | `hooks.PreToolUse` apontando para `ultron-hook` |
| `claude-mcp.json` | `write_claude_mcp_config` | URL e token do MCP do Ultron (permissão restrita) |
| `agenda.json` | `Agenda` | lembretes e tarefas |
| `procedures/` | `Procedures` | procedimentos gravados (`<slug>.json`) |
| `voice-tmp/` | `CommandStt`, `CommandTts` | WAVs temporários |
| pasta de voz (modelo whisper, `whisper-cli`, Piper) | `voice_setup`, `piper_setup` | ver `06-DESKTOP-E-VOZ.md` |

Não verificado: onde exatamente `voice_setup` grava o modelo (não li o corpo de
`voice_setup::model_path`); a pasta de dados é o ponto de partida.
