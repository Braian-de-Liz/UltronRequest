# 02. Provedores (cérebros) e MCP

Código: `crates/ultron-providers` (contratos e adaptadores), `crates/ultron-core`
(`ChatService`, `NativeEngine`), `crates/ultron-mcp` (servidor e cliente MCP) e
`crates/ultron-app` (`app.rs`, `gateway.rs`, `acp_policy.rs`, `external_mcp.rs`, que
montam tudo).

## 1. Contratos (`ultron-providers`)

### `AgentProvider` (`agent.rs`) — agentes completos com loop próprio

Métodos: `id`, `mode` (`ProviderMode`: `Managed`, `Connected`, `Observed`),
`initialize`, `capabilities`, `create_session`, `send_message`, `cancel`, `resume`,
`shutdown`, `bind_ultron_session` (liga a sessão do provedor à do Ultron).

- `AgentCapabilities` (todas opcionais): `streaming`, `session_resume`,
  `interactive_input`, `permission_requests`, `structured_events`, `image_input`,
  `tool_observation`, `hooks`, `mcp_support`.
- `AgentEvent`: `TextDelta`, `ToolStarted`, `ToolCompleted`, `TurnCompleted`,
  `Cancelled`, `Failed`. O fechamento do canal sem `TurnCompleted` significa que o
  agente morreu.
- Só `Managed` é usado. **`Connected` e `Observed` existem apenas como valores do enum**
  (nenhum provedor os implementa).

### `LlmProvider` (`llm.rs`) — modelo sem loop próprio

`stream(LlmRequest) -> Receiver<LlmEvent>` com `TextDelta`, `ThinkingDelta`,
`ToolUse`, `Done { stop_reason }`, `Error`. Erros tipados (`LlmError`):
`Unauthorized` (401), `RateLimited { retry_after_secs }` (429), `ServerError`
(5xx/transporte), `ContextLengthExceeded`, `StreamTruncated`, `InvalidToolJson`,
`EmptyResponse`, `Protocol`. Só `RateLimited` e `ServerError` são repetíveis
(`is_retryable`).

## 2. Claude Code (`claude_code.rs`, id `claude-code`)

- **Um processo por turno**: `claude -p <texto> --output-format stream-json --verbose
  --include-partial-messages`, mais `--session-id <uuid>` no primeiro turno e
  `--resume <uuid>` nos seguintes, `--settings <arquivo>` (hooks) e os argumentos
  extras (`--mcp-config`, `--append-system-prompt`, `--chrome`).
- Roda na pasta de trabalho (`working_dir`). Variáveis injetadas:
  `ULTRON_SESSION_ID`, `ULTRON_APPROVAL_URL`, `ULTRON_APPROVAL_TOKEN`,
  `ULTRON_APPROVAL_TIMEOUT_SECS`, `ULTRON_PROJECT_ROOT`.
- Capacidades declaradas: `streaming`, `session_resume`, `structured_events`,
  `tool_observation`. `permission_requests`, `hooks` e `mcp_support` ficam `false`:
  as permissões são aplicadas pelo hook externo, não pelo adaptador.
- **Limites** (`ClaudeCodeConfig`): turno 600 s (configurável em `claude.turn_timeout_secs`,
  mínimo 30), espera de saída do processo 5 s, linha de `stream-json` até 8 MiB,
  stderr guardado até 8 KiB.
- Conversão `stream-json` → `AgentEvent`: `stream_event` com `delta.text` → `TextDelta`;
  `assistant` com `tool_use` → `ToolStarted` (e texto, se não houve delta);
  `user` com `tool_result` → `ToolCompleted`; `result` → `TurnCompleted` ou
  `Failed`. Tipos desconhecidos e linhas inválidas são ignorados com log.
- Cancelar acorda o `Notify` do turno: o processo é morto e o evento final é
  `Cancelled`. Morte do processo sem `result` fecha o canal (o Core registra
  `agent.died`). Um segundo `send_message` com turno em andamento é recusado.
- `initialize()` **não faz nada** (não confere versão do CLI).
- **Montagem no app** (`UltronApp::start`, `app.rs`):
  1. localiza `claude` (`ULTRON_CLAUDE_BIN` ou PATH) e o `ultron-hook`;
  2. confere `ultron-hook version` == `ultron-hook 3` (`HOOK_PROTOCOL`). Hook ausente
     usa as permissões do próprio Claude; hook de outra versão **desliga** o Claude
     Code com o motivo na tela (rodar sem a política não é alternativa);
  3. grava `claude-policy.json`, `claude-settings.json` (hook `PreToolUse` com
     `matcher: "*"`) e `claude-mcp.json`;
  4. sobe o servidor de aprovação e o MCP do Ultron (seção 5);
  5. acrescenta `--append-system-prompt` com `PROVIDER_INSTRUCTIONS`, `--mcp-config` e
     `--chrome` (a menos que o usuário já tenha posto `--chrome`/`--no-chrome`).
- Regras do Claude Code: ver `04-FERRAMENTAS.md` §3.

## 3. ACP (`acp.rs`) — Antigravity (`antigravity-acp`) e Kiro (`kiro-acp`)

Agent Client Protocol v1, JSON-RPC 2.0 por linha em stdin/stdout.
`AcpConfig::kiro` roda `kiro-cli acp`; `AcpConfig::antigravity` roda `agy acp` (dica de
login: `agy acp --login`).

- `initialize`: manda `protocolVersion: 1` e `clientCapabilities` com
  `fs`/`terminal` **desligados** (o agente usa as próprias ferramentas e pede
  permissão). Versão diferente de 1 → indisponível. `negotiate_capabilities` monta o
  `NegotiationReport`: `session_resume` = `loadSession`, `image_input` =
  `promptCapabilities.image`, `mcp_http` = `mcpCapabilities.http`; o que falta vira
  texto em `degradations`.
- `session/new` (cwd + `mcpServers`), `session/load` (retomada; o histórico que o agente
  reenvia não vira resposta nova), `session/prompt` (a resposta só chega no fim do
  turno, por isso é esperada em segundo plano e o `stopReason` vira o evento final:
  `cancelled` → `Cancelled`, `refusal` → `Failed`, o resto → `TurnCompleted`),
  `session/cancel` (notificação).
- **Instruções**: o ACP não tem prompt de sistema, então `PROVIDER_INSTRUCTIONS` vai como
  bloco antes da primeira mensagem de cada sessão.
- **`mcpServers`**: o MCP do Ultron vai por HTTP se o agente anuncia `mcpCapabilities.http`
  (com `Authorization: Bearer`), senão por stdio via `ultron-hook mcp-proxy`.
- **Permissões** (`session/request_permission`): tratadas em tarefa própria (a leitura
  continua enquanto o humano decide) e roteadas ao `AcpPermissionHandler`
  (`AcpPolicy`, `acp_policy.rs`). Sem handler: nega. Responde com `allow_once` ou
  `reject_once`; **nunca** `allow_always`. Sem opção adequada oferecida: `cancelled`.
  `cancel` responde `cancelled` aos pedidos ainda abertos, como o protocolo exige.
- Métodos que o agente pedir (`fs/*`, `terminal/*`...): `-32601`.
- `session/update` aproveitados: `agent_message_chunk` (texto), `tool_call`,
  `tool_call_update` (`completed`/`failed`). Pensamento, plano, comandos e modo são
  ignorados.
- **Política ACP** (`acp_policy.rs`): `kind` do ACP vira a regra `acp_<kind>`
  (`read`, `search`, `think`, `switch_mode`, `edit`, `delete`, `move`, `execute`,
  `fetch`, `other`). Pedido cujo título indica uma ferramenta do MCP do Ultron
  (`mcp__ultron__…`, `ultron/…`, `ultron.…`, `ultron:…`, `… (ultron MCP Server)`) passa
  direto para o gateway decidir (evita perguntar duas vezes), **exceto** os tipos
  `edit`, `delete`, `move` e `execute`, que nunca pulam o modal.
- Limites: se o agente executa ferramentas próprias sem pedir permissão (configuração
  dele), isso foge do Ultron. O README orienta deixar o `agy` no modo que pergunta.
- Ativação: Antigravity vem **ligado**; Kiro, **desligado** (`kiro.enabled` ou
  `ULTRON_KIRO_BIN`). Caminho explícito inexistente não cai no PATH.

## 4. Motor Nativo (`ultron-core/src/native.rs` + `ultron-providers/src/http.rs`)

### Provedor HTTP (`HttpLlmProvider`)

- `HttpApi::Anthropic`: `POST {base}/v1/messages`, cabeçalhos `x-api-key` e
  `anthropic-version: 2023-06-01`, SSE. Mensagens do mesmo papel são unidas;
  resultados de ferramenta viram blocos `tool_result` (com imagens base64 dentro).
- `HttpApi::OpenAiCompatible`: `POST {base}/chat/completions`, `Authorization: Bearer`
  se houver chave. Imagens de ferramentas vão numa mensagem de usuário logo após o
  bloco de resultados. Padrão do app: `http://localhost:11434/v1` (Ollama).
- Padrões: `max_tokens` 4096, conexão 15 s, silêncio máximo entre pedaços 120 s. Hosts
  de loopback nunca usam proxy.
- `SseDecoder` (`sse.rs`) decodifica os dois formatos. Anthropic: `content_block_*`,
  `message_delta`, `message_stop`, `error` (`authentication_error` → `Unauthorized`,
  `rate_limit_error` → `RateLimited`, `overloaded_error` → `ServerError 529`).
  OpenAI: `delta.content`, `reasoning_content`, `tool_calls` fragmentados por índice,
  `[DONE]`. Stream sem término → `StreamTruncated`; JSON de ferramenta inválido →
  `InvalidToolJson`; sem conteúdo → `EmptyResponse`.
- `SseFixtureProvider` reproduz fixtures sem rede (uso em testes).

### Loop (`NativeEngine`)

| Parâmetro (`NativeConfig`) | Padrão |
| -------------------------- | ------ |
| `max_iterations` | 8 (contadas por requisição ao LLM) |
| `max_retries` / `base_backoff_secs` | 3 / 1 s (espera `base * 2^min(tentativa,6)` ou o `Retry-After`) |
| `turn_timeout` | 15 min (inclui o tempo de aprovação humana) |
| `approval_timeout` | 5 min |
| validade da aprovação concedida | 5 min fixos |
| histórico por resultado de ferramenta | 32 KiB (`MAX_HISTORY_TOOL_BYTES`) |

Fluxo de `run_turn`: carrega o histórico → injeta contexto (fatos + notas do vault) no
prompt de sistema → a cada iteração chama o LLM com retry → grava `agent.text_delta`
por pedaço → para cada ferramenta: `agent.tool_started` (entrada redigida),
`evaluate_and_run_tool`, `agent.tool_completed` → ao fim da rodada grava
`agent.tool_round` (permite reconstruir o histórico no próximo turno).

`evaluate_and_run_tool`:
1. monta o `PolicyRequest` com o escopo atual; caminho bloqueado ou fora do escopo vira
   erro devolvido ao modelo (o turno continua);
2. **detecção de ciclo**: guarda `(ferramenta, call_hash)` do turno; repetir exatamente
   a mesma chamada **aborta o turno** com `CycleDetected` (conta mesmo chamadas negadas),
   exceto para as ferramentas de `NativeConfig::repeatable_tools` (no app: `screenshot`,
   `list_windows`, `list_processes`);
3. `policy.decide`; se `RequireApproval`, `ask_approval` (aprovação com prazo vigente
   gera `approval.auto_approved`; senão `approval.requested` e espera);
4. só `Allow` chama `tools.run`.

Cancelamento (`watch::Receiver<bool>`) é checado no início de cada iteração, dentro do
stream, antes de cada ferramenta e durante a espera de aprovação. Turno que falha grava
a resposta parcial com o motivo.

Troca de política em tempo de execução: `replace_policy` (usada ao mudar o perfil).

Persona (`PERSONA`, `app.rs`): português do Brasil, direta; usar ferramentas em vez de
supor; nunca dizer que fez o que não fez; guardar fatos duráveis com `remember`.

### Montagem no app

Config `native` ou, sem ela, `ANTHROPIC_API_KEY` presente (modelo padrão
`claude-sonnet-5-5`). `ULTRON_NATIVE_API` = `anthropic` | `openai_compatible` |
`openai` | `ollama`. A chave nunca vai para `config.json`: só o nome da variável
(`api_key_env`). Com `ULTRON_NATIVE_API=ollama` sem `ULTRON_NATIVE_MODEL` o modelo
fica vazio (só a Anthropic tem padrão). O mesmo provedor alimenta o resumo automático
de conversas (`Summarizer`).

## 5. MCP (`ultron-mcp` e `ultron-app`)

### Servidor (`McpServer`, `server.rs`)

JSON-RPC 2.0. Métodos: `initialize`, `ping`, `tools/list`, `tools/call`. Versões aceitas:
`2024-11-05`, `2025-03-26`, `2025-06-18` (padrão), `2025-11-25`. Só a capacidade `tools`
(sem `resources`, `prompts` ou `listChanged`). Notificações não geram resposta.
`ProjectScope` define quais ferramentas aparecem e podem ser chamadas; fora do escopo é
indistinguível de inexistente (`-32602`).

- **stdio** (`bin/ultron-mcp`): `--db`, `--project`, `--allow a,b`. Sem `--allow`,
  nenhuma ferramenta. Linha acima de 1 MiB encerra o transporte. Ferramentas embutidas:
  `project_context` (lista sessões, máx. 50; **o campo projeto é só rótulo, não filtra**)
  e `agent_session_status`.
- **Loopback HTTP** (`LoopbackMcpServer`, `loopback.rs`): só IP de loopback; token não
  vazio; `POST /mcp` com `Authorization: Bearer` (comparação em tempo constante);
  corpo ≤ 1 MiB. HTTP/1.1 escrito à mão, sem keep-alive. **Não** implementa Streamable
  HTTP completo (sem SSE, `Mcp-Session-Id` ou `Origin`).

### Um servidor por agente externo (`gateway.rs`, `memory.rs::start_mcp`)

Claude Code, Antigravity e Kiro recebem **o mesmo conjunto de ferramentas do Ultron**
(as de `AppTools::tool_definitions` mais as de MCPs externos), cada agente num servidor
próprio (porta e token distintos), para o Ultron saber quem chama. Cada `GatewayTool`:

1. descobre a conversa pelo turno ativo (`ActiveTurns`); sem turno do Ultron em
   andamento a chamada é **recusada**;
2. chama `ToolGate::authorize`: `PolicyRequest::parse_in` com o escopo atual →
   `PolicyEngine` com as mesmas regras do Nativo → auditoria → modal se L2 (espera 300 s);
3. só então executa a ferramenta (em `spawn_blocking`).

`replace_engine` acompanha a troca de perfil. `PROVIDER_INSTRUCTIONS` diz aos agentes:
você é o Ultron; use o MCP `ultron` para máquina e desktop; capacidades próprias
continuam disponíveis sob a política; se o usuário negar, aceite; navegador pelo
Claude in Chrome; memória pelo Ultron (`vault_search`, `remember`); agenda no Ultron;
responder curto em português (a resposta pode ser falada).

### Servidor de aprovação do hook (`approval_server.rs`)

Loopback, token de 2 UUIDs v4, `POST /approval`. O `ultron-hook` envia
`{session_id, provider_id, tool, input (redigido), call_hash, reason}`; o app emite o
mesmo `approval.requested` do Nativo e responde `{approved, approval_id}`.

### MCPs externos (`external_mcp.rs`, `McpClient`)

Configurados em `mcp_servers` (stdio `command`/`args`/`env` ou HTTP `url`/`headers`;
`${VARIAVEL}` é expandida do ambiente; HTTP só `https` ou `http` em 127.0.0.1; resposta
JSON ou SSE). Conectam uma vez ao iniciar e valem para todos os cérebros.

- Nome da ferramenta: `ext_<servidor>_<ferramenta>` (saneado, máx. 64).
- Risco: **L2 + efeito externo** em qualquer perfil; só as listadas em `allow` caem para
  L1. A descrição vinda do servidor é dado não confiável e não altera a política.
- Limites: conexão 30 s, chamada 120 s, resultado 64 KiB. Servidor que cai ou demora
  aparece no status com o motivo e não derruba o app. Servidor novo só entra ao
  reiniciar. OAuth **não é suportado** (use token em `headers`).
- `McpClient` (genérico sobre qualquer leitor/escritor por linha) é sequencial e recusa
  pedidos do servidor (`sampling`, `roots`) com `-32601`.
