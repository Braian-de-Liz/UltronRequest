# 09. Estado real

O que **funciona hoje**, o que **existe só como contrato ou teste** e o que **não existe**,
comparado com o `Specs-plan.md`. Cada linha cita a evidência. Os identificadores `FR-`/`NFR-`
são os do plano (`Specs-plan.md` §15).

Status: **Implementado** · **Parcial** · **Só contrato/teste** (existe num crate; o app não
chama, confirmado por busca em `crates/ultron-app/src`) · **Ausente** · **Não verificado**.

Limite desta análise: li o código; **não rodei o app nem a suíte de testes**. "Implementado"
significa que o caminho existe no código de produção e há teste para ele, não que eu o
tenha executado. Os testes contra serviços reais (`ultron-app/tests/live.rs`) são `#[ignore]`
e cobrem só o motor Nativo e o Claude Code; **ACP (Kiro/Antigravity) é testado só contra o
`fake-acp`**, nunca contra o agente real dentro da suíte.

## 1. Requisitos funcionais

| ID | Requisito | Status | Evidência e observação |
| -- | --------- | ------ | ---------------------- |
| FR-001 | Conversar com LLMs | Implementado | `HttpLlmProvider` (Anthropic e OpenAI-compatível) + `NativeEngine` |
| FR-002 | Registro de múltiplos provedores | Parcial | Agentes: `ChatService::register_agent` (usado). `ChatService::register_llm` e o mapa `llms` **não têm chamador**; o Nativo recebe o `LlmProvider` direto. Não há seleção de modelo por tarefa nem registro de uso/custo |
| FR-003 | Sessões | Implementado | `SessionManager`, máquina de estados testada |
| FR-004 | Claude Code | Implementado | `claude_code.rs` + hook + MCP; teste contra `fake-claude` e `live.rs` |
| FR-005 | SQLite operacional | Implementado (schema reduzido) | 4 tabelas + `schema_migrations`; faltam as do plano (ver `01-ARQUITETURA.md` §2) |
| FR-006 | Recuperar sessões | Implementado | `interrupt_active` na partida, `agent_sessions`, `resume` |
| FR-007 | Planos de execução | **Ausente** | Não existe o crate `ultron-orchestrator`, nem estrutura de tarefa/plano, nem tabela `tasks` |
| FR-008 | Aprovação de operações | Implementado | `PolicyEngine`, hash da chamada, modal |
| FR-009 | Indexação FTS5 do vault | Implementado | `ultron-memory/src/vault.rs` |
| FR-010 | Navegação por grafo de links | Parcial | Índice de links e backlinks existe; **agentes só têm `vault_search` e `vault_read`**; `vault_links`/`vault_list`/`vault_outline` só alimentam o grafo da interface |
| FR-011 | Servidor MCP | Implementado | stdio e loopback por agente; sem OAuth, `resources`, `prompts` nem Streamable HTTP completo |
| FR-012 | Observação via hooks | Parcial | Enforcement (`PreToolUse`) implementado; `HookIngestor` (`PostToolUse`, `SessionStart`…) **só contrato/teste** |
| FR-013 | Monitor de agentes | Parcial | Aba Auditoria = lista de decisões; não mostra agentes, sessões observadas, tempos nem erros |
| FR-014 | Obsidian Connector | Parcial | Indexa e lê qualquer vault; escreve só em `Ultron/`. O fluxo `Inbox/` (`propose_to_inbox`, `consolidate_to_ultron`) é **só contrato/teste**; sem *watcher* |
| FR-015 | Kiro via ACP | Implementado, **desligado por padrão** | `acp.rs`; testes só com `fake-acp`; não verifiquei contra `kiro-cli` real |
| FR-016 | Computer Use | Parcial | UI Automation, `SendInput`, screenshot e janelas no Windows; **sem scroll, sem OCR, sem captura por monitor**; "visão" é o modelo multimodal olhando o PNG |
| FR-017 | Floating Companion | Parcial | Mesma janela redimensionada; faltam captura sob demanda, contexto da janela ativa, aprovações rápidas |
| FR-018 | Multiagente | **Só contrato/teste** | `MultiAgentCoordinator`: nenhuma referência em `ultron-app` |
| FR-019 | Memória procedural | Parcial | Gravar e repetir (pelo modelo) implementado; `generalize_procedures` e `replay_procedure` só contrato/teste |
| FR-020 | Autonomia avançada | Parcial | 4 perfis implementados; o "sandbox" só libera L2 sem efeito externo. **Não há isolamento de processo, limite de recursos nem diretório confinado** além do escopo de arquivos |
| FR-021 | Entrada por voz | Implementado | `whisper-cli` por subprocesso; sem `cpal`/`whisper-rs` (nenhum nos `Cargo.toml`) |
| FR-022 | Saída por voz | Parcial | Voz do sistema e Piper; Voice Studio só pelo script `ultron-speak.py`; **perfis de voz** (`VoiceProfileStore`) só contrato/teste |

## 2. Requisitos não funcionais

| ID | Status | Observação |
| -- | ------ | ---------- |
| NFR-001 Negar por padrão | Implementado | Sem regra → Deny; hook e gateway falham fechados |
| NFR-002 Persistência/recuperação | Implementado | Sessões, mensagens e eventos em WAL |
| NFR-003 Modularidade | Implementado | Traits `AgentProvider`, `LlmProvider`, `ToolRuntime`, `ApprovalGate`, `OsOperator` |
| NFR-004 Observabilidade | **Parcial** | Eventos com `correlation_id` sim. O **logging JSON do Core (`ultron_core::logging::init`) nunca é chamado** pelo app nem pelo Tauri: os `tracing::warn!/info!` do código não têm subscriber instalado; só `eprintln!` no `main.rs` aparece |
| NFR-005 Privacidade | Parcial | Dados locais; mas screenshots, resultados de ferramentas e a área de transferência vão ao provedor do modelo quando o cérebro lê. Transcrição de voz é local |
| NFR-006 Resiliência | Implementado | Falha de provedor/MCP/hook vira status, não derruba o app |
| NFR-007 Portabilidade | Parcial | Abstração `OsOperator` existe; Windows completo, Linux X11 parcial, macOS quase nada (`06-DESKTOP-E-VOZ.md` §1) |
| NFR-008 Não bloquear a interface | Implementado | Trabalho de disco/processo em `spawn_blocking`; voz em segundo plano |
| NFR-009 Extensibilidade | Implementado | Adaptadores novos não mexem no Core |
| NFR-010 Backup/migrações | Parcial | Migrações com checksum sim; `Store::backup_to` **só nos testes** (nenhum chamador no app) |
| NFR-011 Auditabilidade | Parcial | JSONL de decisões; sem tabela `audit_events` nem retenção; sem registro do **resultado** da ferramenta na auditoria da política (os eventos `agent.tool_*` ficam em `events`) |
| NFR-012 Capacidades negociadas | Implementado | `negotiate_capabilities` (ACP); `AgentCapabilities` |

## 3. Presente no código e **não usado pelo app**

Confirmado por busca em `crates/ultron-app/src` (zero referências):

| Item | Crate | Observação |
| ---- | ----- | ---------- |
| `ProcessObserver`, `HookIngestor` | `ultron-core` | Observação de processos e hooks `Post*` |
| `MultiAgentCoordinator`, `generalize_procedures`, `render_procedure_proposal` | `ultron-core` | Multiagente e generalização de procedimentos |
| `ChatService::register_llm` | `ultron-core` | Sem chamador |
| `MemoryEngine` | `ultron-memory` | `retrieve_context` (varredura linear de sessões e mensagens) |
| `VaultWriter::{propose_to_inbox, consolidate_to_ultron, move_note}` | `ultron-memory` | O app usa só `write_note` |
| Importação do `graph.json` do Graphify, `graph_neighbors` | `ultron-memory` | As tabelas `graph_nodes`/`graph_edges` existem; nada as preenche |
| `select_rung`, `ActionRung` | `ultron-desktop` | Escada de ações |
| `LocalBrowserEngine`, `browser_tool_rules`, `LocalHtmlPage` | `ultron-desktop` | Só HTML estático local |
| `ProcedureRecorder`, `replay_procedure`, `RecordedProcedure::save_to_inbox` | `ultron-desktop` | O app reaproveita só os tipos `ProcedureStep` e `RecordedProcedure` |
| `system_tool_rules`, `validate_system_tool_call`, `SystemOsOperator` | `ultron-desktop` | Nomes `fs.*`, `proc.*`… que não são os do app |
| `PushToTalk`, `route_voice_command`, `confirm_l2_approval_by_voice`, `VoiceProfileStore`, `authorize_reference_audio_upload`, `word_error_rate` | `ultron-voice` | Contratos e testes |
| `Store::backup_to` | `ultron-storage` | Só testes |
| `Secret<T>`, `logging::init` | `ultron-core` | Não usados no `ultron-app` |
| `ProviderMode::Connected`, `Observed` | `ultron-providers` | Só o enum |
| `SseFixtureProvider` | `ultron-providers` | Fixtures de teste |

Isso não é defeito: parte é a base já pronta e testada para os próximos passos (ver
`10-ROADMAP.md`). Mas quem lê o README pode achar que esses recursos funcionam no produto.

## 4. Lacunas e fragilidades verificadas

### Segurança

- `Assisted` e `TrustedProject` decidem igual (`autonomy_table.rs`).
- Hook, gateway e política só examinam chaves de caminho conhecidas; o texto do `Bash` e de
  outros campos livres não é lido.
- Aprovações e conjunto `pending` só em memória; o `pending` não expira.
- A decisão de aprovar com prazo (`UiApprovalGate`) mora no app e vale por conversa e
  ferramenta, não por parâmetros: chamadas seguintes da mesma ferramenta passam com
  **parâmetros diferentes** durante o prazo (a aprovação "pelo prazo" não está presa ao
  hash). Está documentado e restrito a ferramentas sem efeito externo. Exceções: tecla
  destrutiva fica presa à janela e `launch_app` ao programa (`grant_key`), e o classificador
  de entradas veta o prazo em terminal, administrador e apps sensíveis.
- `type_text` e `press_keys` são L1 em programa comum (Fase 3 de `PLANO-AUTONOMIA.md`); o
  classificador olha só o programa da janela, não o conteúdo (página de login no navegador
  não conta como app sensível). No macOS não identifica a janela e por isso sempre pede.
- `ultron-voice::VoiceProfileStore::path_for` usa o `id` como nome de arquivo (`../`
  escaparia). Não é usado no app.
- `McpServer` loopback: 404 e 413 antes da checagem de token; `approval_server` lê o corpo
  antes de checar o token. Ambos só em loopback.
- `ultron_core::HookIngestor` não redige `tool_input`.
- `csp: null` no `tauri.conf.json` (sem Content Security Policy).
- Inferência (não testada): as variáveis `ULTRON_APPROVAL_URL`/`TOKEN` são herdadas por
  todo processo que o Claude Code abrir; quem as lê poderia enviar pedidos de aprovação
  ao modal (só pedir; quem decide é o humano).
- A chave de API é lida de variável de ambiente; não há integração com Credential Manager,
  Keychain ou Secret Service.

### Robustez e dados

- `Store`: canal de jobs sem limite; sem paginação; leitura e escrita na mesma thread.
- `list_events()` carrega todos os eventos; `timeline` e `audit` o fazem a cada chamada.
- `rebuild` do vault ignora em silêncio arquivos ilegíveis; reconstrução completa a cada
  inicialização (custo cresce com o vault); `resolve_all_links` é linear a cada `sync_file`.
- `NativeEngine`: repetir exatamente a mesma chamada (mesma ferramenta e mesmos parâmetros)
  no mesmo turno **aborta o turno** com `CycleDetected`. A verificação roda antes da
  política, então chamadas negadas também contam. Exceção: as ferramentas de
  `NativeConfig::repeatable_tools` (no app, `tools::REPEATABLE_TOOLS`: `screenshot`,
  `list_windows`, `list_processes`) podem se repetir, porque a tela muda entre uma chamada e
  outra; para elas vale só o limite de iterações.
- Turno com falha no `ChatService` (`AgentEvent::Failed`) não zera o slot nem interrompe a
  sessão (ao contrário de cancelar e morrer).
- `undo_last_change`: só em memória, 20 entradas, 8 MiB.
- `add_mcp_server` pela interface divide o comando por espaços.
- `ULTRON_STT_CMD`/`ULTRON_TTS_CMD` inválidos são ignorados em silêncio.
- `ULTRON_NATIVE_API=ollama` sem modelo deixa o modelo vazio.

### Interface

- Chat com proveniência: o campo `sources` existe e é renderizado, mas **nada o preenche**
  (`MessageDto` não tem fontes); também não há indicação de qual cérebro respondeu cada
  mensagem.
- `PendingApproval.risk` é sempre `L2`; `externalEffect` nunca chega do Core (o modal mostra
  "—"); `AuditEvent.risk` nunca é preenchido no modo Core.
- Das 11 áreas de navegação do plano (§11.1), existem 4 abas e dois popovers: faltam
  Overview, Projects, Desktop e Providers como telas; Agents, Memory, Tasks e Approvals são
  parciais.
- Transcrição revisável antes do envio e transcrição parcial em tela: ausentes.
- A cena 3D e o `hud.css` não foram lidos por inteiro.

### Plataforma

- macOS: janelas, cliques, digitação e atalhos não funcionam (dependem de `list_windows`).
- Linux: sem mover janela; captura de janela só em X11; precisa de `wmctrl`/`xdotool`.
- Instalação automática de `whisper-cli` e Piper só no Windows x64.
- Captura de tela do Windows junta todos os monitores numa imagem.
- Brilho só em tela de notebook (WMI).

## 5. Divergências entre documentação/comentários e código

| Onde | Diz | O código faz |
| ---- | --- | ------------ |
| `README.md` (tabela "Arquivos") | "Ler é livre; escrever pede aprovação" | `write_file` é **L1**: não pede aprovação (fica auditado, com cópia para desfazer). Ver teste `native_turn_writes_the_file_without_asking_and_audits_it` |
| `tools.rs` (descrição enviada ao modelo) de `write_file`, `trash_file`, `undo_last_change` | "Pede aprovação" | As três são L1 |
| `README.md` (MCP Server, fim) | Transporte em loopback com token "fica para a Fase 5" | `LoopbackMcpServer` já existe e é usado |
| `README.md` e `ultron-bridge.rs` | Interface em `http://localhost:1420` | `vite.config.ts` e `tauri.conf.json` usam **1430** |
| `ultron-core/src/lib.rs` (comentário) | Core não depende de provedores | `Cargo.toml` depende de `ultron-providers` e `ultron-security` |
| `tools.rs` (cabeçalho) e `PolicyRequest::parse` | Caminhos "sob a raiz do projeto" | O escopo é a pasta pessoal + extras (`parse_in` com `FileScope`) |
| `app.rs` (comentário acima de `grantable_tools`) | Descreve as regras do Claude Code | Pertence a `claude_tool_rules` |
| `main.rs` (Tauri) | Comentário "Onde procurar o `ultron-hook`…" sobre `notify_agenda` | Pertence a `find_hook` |
| `ultron-mcp::project_context` | Sessões "do projeto" | Lista **todas** as sessões; o projeto é só rótulo |
| `Specs-plan.md` §11.5 | Whisper por `whisper-rs`, captura por `cpal`, saída por `rodio` | `whisper-cli` por subprocesso, gravação no navegador, `CommandTts` |
| `Specs-plan.md` §6.2.1 | Watcher `notify` | Inexistente |
| `Specs-plan.md` §13 | Configuração em TOML | `config.json` |
| `Specs-plan.md` §3.2 | Crates `ultron-orchestrator`, `ultron-knowledge`, `ultron-audit`, `ultron-tauri` | Não existem; a cola está em `ultron-app` |
| `Specs-plan.md` §10.5 | Credenciais no Credential Manager | Variável de ambiente |
| `README.md` | "Fases 1 a 10 concluídas" | As fases 1-10 do **backend** têm contratos e testes, mas parte do que elas entregam não é chamada pelo app (seção 3) |

## 6. Como conferir cada afirmação

```powershell
# Item "não usado pelo app": zero resultados = só contrato/teste
rg "MultiAgentCoordinator|HookIngestor|ProcessObserver" crates/ultron-app/src
# Dependências ausentes do plano
rg "notify|sqlite-vec|keyring|cpal|whisper-rs" --glob "**/Cargo.toml"
# Ferramentas e níveis
rg "rule\(" crates/ultron-app/src/tools.rs
# Logging do Core nunca iniciado
rg "logging::init|json_subscriber" crates apps --glob "*.rs"
```
