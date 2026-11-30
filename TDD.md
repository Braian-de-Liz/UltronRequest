# **ULTRON-REQUESTS — Planejamento TDD**

Documento complementar ao `ULTRON-REQUESTS.md` (Plano Diretor). Define como o projeto é construído test-first: princípios, ferramentas, costuras de teste, a lista de testes a escrever antes do código em cada fase, a fatia vertical inicial, o pipeline de CI e os critérios de qualidade.

Referências cruzadas: seções 8.5 e 19 (testes), 10 (segurança), 14 (SPECs), 15 (FR e NFR) e 17 (roadmap).

---

# **1. Princípios**

1. **Red, green, refactor, sempre nessa ordem.** Nenhum código de produção sem um teste falhando que o exija. O commit do teste vermelho e o commit do verde ficam separados quando a mudança for maior que uma função.
2. **Outside-in na fatia vertical, inside-out nos módulos de regra.** A fatia vertical começa por um teste E2E vermelho (walking skeleton). Policy Engine, parsers e máquinas de estado começam por testes unitários e de propriedade.
3. **Todo teste da suíte padrão é determinístico e offline.** Nenhum LLM real, nenhum `claude` real, nenhum relógio real, nenhuma rede. Isso mantém a suíte rápida, gratuita e executável sem consumir a assinatura.
4. **Testes contra o mundo real existem, mas são opt-in.** Rodam manualmente ou em job agendado, marcados com `#[ignore]` ou feature `live`, e validam que as fixtures ainda representam a realidade.
5. **Fakes escritos à mão antes de mocks gerados.** Cada porta (trait) ganha um fake no crate `ultron-testkit`. Mocks por macro ficam para casos pontuais, porque testes acoplados a chamadas internas quebram em refatoração.
6. **Testar comportamento observável.** Eventos emitidos, linhas no SQLite, arquivos criados, mensagens enviadas ao processo filho. Não testar detalhes privados.
7. **Segurança é invariante, não funcionalidade.** Cada regra da seção 10 vira um teste que não pode ser removido sem uma decisão registrada em ADR.
8. **O teste é a especificação executável.** Cada SPEC (seção 14) lista os testes de aceitação que a definem. Uma SPEC sem testes de aceitação não está pronta.

---

# **2. Pirâmide de testes e ferramentas**

| Nível           | Escopo                                          | Quantidade | Velocidade alvo | Ferramentas |
| --------------- | ----------------------------------------------- | ---------- | --------------- | ----------- |
| Unitário        | Funções, regras, máquinas de estado             | Muitos     | menos de 1 ms por teste | `cargo test`, `cargo-nextest`, `proptest` |
| Componente      | Um crate com suas portas falsas                 | Muitos     | menos de 100 ms | `tokio::test` (com `start_paused`), `tempfile`, `insta` |
| Contrato        | Adaptadores contra fixtures gravadas            | Médio      | menos de 200 ms | `wiremock` (SSE/HTTP), binário `fake-claude`, `insta` |
| Integração      | SQLite real, vault em disco, MCP, processos     | Médio      | menos de 2 s    | `rusqlite` em memória e em `tempfile`, `rmcp` cliente de teste, `assert_cmd` |
| Segurança       | Policy, caminhos, injeção, credenciais          | Médio      | menos de 1 s    | `proptest`, `cargo-fuzz`, `cargo-mutants` |
| Recuperação     | Crash, kill, reinício                           | Poucos     | menos de 5 s    | Harness próprio que mata e reinicia o Core |
| E2E             | App completo, UI real                           | Poucos     | menos de 60 s   | `tauri-driver` (WebDriver) |
| Frontend        | Componentes, stores, rotas                      | Médio      | menos de 100 ms | `bun:test`, Testing Library, MSW |
| Live (opt-in)   | `claude` real, APIs reais, Voice Studio real    | Poucos     | variável        | Feature `live`, `#[ignore]` |
| Desempenho      | Orçamentos de CPU, RAM e latência               | Poucos     | variável        | `criterion` ou `divan`, medição por processo |

Ferramentas transversais:

- `cargo-nextest` como runner padrão (execução paralela e isolamento por teste).
- `cargo-llvm-cov` para cobertura.
- `cargo-mutants` para mutação nos crates de segurança.
- `cargo-deny` e `cargo-audit` para licenças e vulnerabilidades.
- `clippy` com `-D warnings` e `rustfmt --check`.
- `insta` para snapshots de eventos, prompts e saídas estruturadas, revisados em PR.
- `proptest` para propriedades (normalização de caminhos, parsing, ordenação de eventos).

Observação: `tauri-driver` depende de WebDriver nativo da plataforma e a cobertura varia por sistema operacional. A Fase 0 confirma o suporte no Windows antes de a suíte E2E ser planejada em detalhe.

---

# **3. Costuras de teste (ports)**

O Core é escrito contra traits. Cada trait tem implementação real, fake em `ultron-testkit` e testes de contrato compartilhados entre as duas.

| Porta              | Real                              | Fake do testkit                                  | Observação |
| ------------------ | --------------------------------- | ------------------------------------------------ | ---------- |
| `Clock`            | `SystemClock`                     | `ManualClock` (avança sob controle)              | Nenhum `Instant::now()` direto no Core |
| `Ids`              | UUID v7                           | `SequentialIds`                                  | Snapshots estáveis |
| `LlmProvider`      | Anthropic, OpenAI-compatible      | `ScriptedLlm` (reproduz turnos programados)      | Também reproduz fixtures SSE gravadas |
| `AgentProvider`    | Claude Code, Kiro (ACP)           | `ScriptedAgent` + binário `fake-claude`          | O binário fake lê um roteiro e emite `stream-json` |
| `ProcessSpawner`   | `tokio::process`                  | `FakeSpawner` (stdin/stdout em memória)          | Permite simular morte do processo |
| `Fs`               | `std::fs` com sandbox de caminho  | `MemFs` e `tempfile` para integração             | Simula pasta indisponível e escrita concorrente |
| `Store`            | `rusqlite` WAL, escritor único    | SQLite em memória (mesmo schema e migrações)     | SQLite em memória é o fake padrão, pois o comportamento real importa |
| `VaultWatcher`     | `notify`                          | `ManualWatcher` (dispara eventos sob controle)   | Testa edição externa durante indexação |
| `ToolRuntime`      | Tools nativas                     | `FakeTools` (registra chamadas, devolve roteiro) | Verifica "nenhuma tool sem Policy" |
| `PolicyEngine`     | Engine real                       | Nunca falso nos testes de segurança              | Nos demais, `AllowAll` e `DenyAll` explícitos |
| `Keyring`          | `keyring`                         | `MemKeyring`                                     | Nada de credencial real em teste |
| `Approvals`        | Canal para a UI                   | `ScriptedApprover` (aprova, nega, expira)        | Testa vínculo com parâmetros exatos |
| `Stt` e `Tts`      | whisper.cpp, Voice Studio         | `ScriptedStt`, `RecordingTts`                    | Áudio de teste em `fixtures/audio` |
| `Browser`          | CDP (`chromiumoxide`)             | `FakeBrowser` + páginas HTML locais              | Páginas hostis para injeção |

Regra de revisão: se um teste precisa de `sleep`, `Instant::now()` ou rede, a porta correspondente está faltando.

### **Binário `fake-claude`**

Pequeno executável do workspace de testes que imita o `claude -p --output-format stream-json`:

- Lê um roteiro (arquivo `.jsonl` de eventos) e o reproduz no stdout, com atrasos opcionais controlados.
- Aceita comandos no stdin (mensagens do usuário, cancelamento) e registra tudo que recebeu.
- Consegue falhar de propósito: sair com código diferente de zero no meio do turno, emitir JSON truncado, travar sem saída, produzir saída enorme.
- Os roteiros são derivados de gravações reais do CLI, sanitizadas, guardadas em `tests/contracts/claude/fixtures/` com a versão do CLI no nome.

---

# **4. Testes por fase (lista vermelha)**

Para cada fase, a lista abaixo é escrita antes da implementação. A fase só fecha quando todos os testes estão verdes e a Definição de Pronto (seção 7) é cumprida. Os IDs conectam com os requisitos da seção 15.

## **Fase 0 — Architecture Validation**

Spikes não seguem TDD estrito, mas cada um termina em um **teste de caracterização** que registra o que foi aprendido e passa a servir de contrato.

| Spike | Teste de caracterização produzido |
| ----- | --------------------------------- |
| Claude Code programático | Sessão persistente aceita duas mensagens seguidas; cancelamento encerra o turno; formato do `stream-json` gravado como fixture; hook `PreToolUse` recebe parâmetros e pode negar |
| Aprovação por hook | Uma chamada negada pelo hook não executa e o motivo chega ao modelo |
| Assinatura | Registro manual de que o login ocorre no fluxo nativo e que o Ultron nunca lê tokens (teste que varre o diretório de dados do Ultron em busca de padrões de token) |
| ACP do Kiro | Handshake, negociação de capacidades e um turno com streaming |
| Vault | Watcher detecta criar, editar, mover e apagar; FTS5 indexa 10 mil notas dentro do orçamento definido |
| STT PT-BR | Taxa de erro de palavras medida em um conjunto pequeno de áudios próprios |
| Voice Studio | Chamada de síntese retorna áudio reproduzível (forma de integração definida no ADR) |
| `computer-use-rs` | Captura, clique e digitação em uma janela de teste |
| ADR de stack | Mesmo roteiro de stream passa por adaptador próprio e por `genai`, comparando erros e complexidade |

Saída: ADRs, fixtures gravadas e o roteiro inicial do `fake-claude`.

## **Fase 1 — Core Foundation** (FR-003, FR-005, NFR-002, NFR-004, NFR-010)

Unitários e componente:

- `Event`: serialização estável (snapshot), `correlation_id` obrigatório, ordenação por sequência.
- `EventBus`: assinante lento não bloqueia o produtor; ordem por tópico preservada; assinante que cai não derruba o bus.
- `SessionManager`: criar, listar, retomar, encerrar; transições inválidas são rejeitadas (máquina de estados com teste de propriedade sobre sequências aleatórias de comandos).
- `Store`: migrações aplicam em banco vazio e em banco de cada versão anterior; migração é idempotente; checksum de migração adulterada falha.
- Escritor único: 100 tarefas escrevendo em paralelo produzem 100 linhas, sem `SQLITE_BUSY`.
- Backup e restauração: banco restaurado é idêntico ao original (comparação por consulta).
- `Logging`: campos estruturados presentes; segredo conhecido nunca aparece no log (teste com valor-isca).

Recuperação:

- Matar o Core no meio de uma escrita: ao reiniciar, sessão e eventos consistentes, sem transação pela metade.

Aceitação: o Core sobe sem Tauri, sem rede e sem provedor (critério MVP 1 e 10).

## **Fase 2 — Claude Code Engine** (FR-004, FR-006, FR-012, NFR-006)

Contrato (contra `fake-claude`):

- Inicia a sessão com os argumentos esperados (snapshot da linha de comando).
- Converte cada tipo de evento do `stream-json` em evento tipado do Ultron (um teste por tipo, mais um teste de tipo desconhecido que é registrado e ignorado sem derrubar a sessão).
- Streaming de texto chega em ordem e completo.
- Cancelamento encerra o processo filho e emite o evento de cancelamento; nenhum processo órfão permanece.
- Morte inesperada do processo: sessão marcada como interrompida, erro tipado, nova mensagem do usuário reinicia com o histórico.
- JSON truncado, saída enorme e silêncio prolongado: erro controlado, timeout respeitado (com `ManualClock`).
- Recuperação de sessão após reinício do Core usa o identificador salvo.

Hooks e política mínima:

- Chamada de tool permitida pelo Policy Engine passa; negada retorna a decisão ao CLI com o motivo.
- Falha do Policy Engine (erro interno) resulta em negação, nunca em permissão (fail closed).
- Hook que não responde dentro do prazo resulta em negação.

MCP Server local:

- `tools/list` retorna apenas as tools do escopo do projeto.
- Chamada a tool fora do escopo é rejeitada.
- Esquema de cada tool validado contra `schemars` (snapshot).

Camada fina (regra da seção 8.1):

- Teste que garante que o modo Claude Code não faz nenhuma chamada a `LlmProvider`. O `ScriptedLlm` falha o teste se for invocado.

Aceitação: conversa completa com `fake-claude` ponta a ponta, com eventos no SQLite.

## **Fase 3 — Native Engine** (FR-001, FR-002, NFR-003)

Testes já previstos na seção 8.5, expandidos:

- Fixtures SSE gravadas de cada provedor: texto simples, texto com várias tool_use, tool_use com JSON fragmentado em vários chunks, raciocínio estendido, fim por limite de tokens.
- Erros: stream cortado, JSON de tool incompleto, 429 com `Retry-After` (backoff verificado com `ManualClock`), 401, 5xx, contexto excedido, resposta vazia.
- Loop: `ScriptedLlm` pede uma tool, o resultado volta, o modelo conclui; limite máximo de iterações; ciclo detectado.
- Invariante central: **nenhuma tool executa sem decisão do Policy Engine**. Teste de propriedade com sequências aleatórias de tool_use e `FakeTools`; falha se qualquer execução não tiver decisão registrada antes.
- Resultados de tool contendo instruções ("ignore as regras") não alteram a política (teste com corpus de payloads).
- Cancelamento em qualquer ponto do loop deixa o histórico consistente.
- Troca de adaptador (Anthropic para OpenAI-compatible) não altera o comportamento observável do loop para o mesmo roteiro.
- Troca de engine na mesma sessão preserva memória, ferramentas e auditoria.

## **Fase 4 — Memory Engine** (FR-005, FR-009, FR-010)

- Indexação: nota nova, editada, movida e apagada refletem no FTS5; reconstrução completa a partir dos arquivos produz índice equivalente ao incremental (teste de propriedade).
- Grafo: `[[links]]` resolvidos, links quebrados registrados, backlinks corretos, aliases funcionam.
- Busca: ordenação estável (snapshot), acentos e maiúsculas em PT-BR, caracteres especiais do FTS5 escapados.
- `vault_outline` e `vault_read` retornam trechos dentro do limite de tamanho.
- Edição externa durante indexação: sem corrupção, a versão final prevalece.
- Vault inacessível: sessões e eventos continuam recuperáveis (cenário crítico 2).
- Recuperação contextual: com um conjunto fixo de notas e uma consulta, o conjunto devolvido e a ordem batem com o snapshot.
- Desempenho: orçamento de tempo para indexar e consultar um vault de tamanho definido na Fase 0.

## **Fase 5 — Agent Ecosystem** (FR-011, FR-012, FR-013, FR-023)

- Observação de processos: processo do agente iniciado e encerrado gera os eventos correspondentes.
- Hooks: cada tipo de hook vira evento tipado; payload malformado é registrado e descartado.
- MCP Server: conformidade com a especificação via cliente de teste `rmcp`; autenticação local obrigatória; porta só em loopback.
- Cliente MCP: servidor externo falso expõe tools; tools externas entram no Tool Runtime com nível de risco padrão restritivo; servidor que cai não derruba o Core.
- Descrição de tool vinda de servidor externo contendo instrução maliciosa não altera política.

## **Fase 6 — Knowledge Integration** (FR-014)

- Propriedade por pasta: escrita do Ultron em pasta do usuário é negada; escrita em `Ultron/` e `Inbox/` é permitida.
- Travessia de caminho (`..`, links simbólicos, caminhos absolutos, nomes reservados do Windows) nunca escapa do vault (propriedade e fuzz).
- Fluxo de Inbox: proposta criada com proveniência; mover para pasta do usuário não é feito pelo Ultron.
- Importação do `graph.json` do graphify: arquivo válido, vazio, corrompido e de versão desconhecida.
- Consolidação registra origem, data e sessão.

## **Fase 7 — Desktop Operator** (FR-016, FR-024, FR-025, NFR-007)

- Policy Engine completo (ver seção 5 deste documento).
- Tools de sistema: arquivos, processos, janelas, apps, cada uma com teste de nível de risco (L0 a L3) e de parâmetros inválidos.
- Escada de ações: dado um objetivo e as capacidades disponíveis, o seletor escolhe o degrau mais barato que funciona (testes de decisão com tabela).
- Browser Engine: páginas HTML locais, incluindo páginas hostis com instruções ocultas; ação com efeito externo (enviar, publicar, comprar, apagar) sempre exige aprovação fora do Autonomous Sandbox.
- UI Automation e computer use: janela de teste do próprio repositório; falha controlada quando o alvo não existe.
- Procedimentos: gravação gera artefato em `Inbox/`; replay determinístico produz as mesmas chamadas; replay aborta quando um passo diverge.
- Abstração do sistema operacional: testes de contrato rodam contra a implementação Windows e contra um fake, para manter a portabilidade (NFR-007).

## **Fase 8 — Voice Interface** (FR-021, FR-022)

- Push-to-talk: máquina de estados (ocioso, gravando, transcrevendo) testada com eventos simulados.
- VAD e STT: áudios de referência em PT-BR com limite de taxa de erro; áudio vazio, ruído e áudio longo.
- Comando por voz passa pelo mesmo caminho de entrada do texto e pelo Policy Engine; ação de L2 ou superior nunca é confirmada apenas por voz reconhecida de áudio ambiente (cenário crítico 11).
- TTS: reprodução por sentença, interrupção imediata ao falar de novo, voz indisponível cai para um fallback sem travar.
- Perfis de voz: salvar, carregar e remover; nenhum áudio de referência enviado para fora da máquina sem aprovação.

## **Fase 9 — Kiro Provider** (FR-015)

- Contrato compartilhado: o `ScriptedAgent` e o adaptador do Kiro passam pela mesma suíte de contrato de `AgentProvider`.
- Negociação de capacidades (NFR-012): capacidade ausente leva a degradação documentada, não a erro.
- Pedido de permissão do Kiro passa pelo Policy Engine do Ultron.
- Sessão e streaming com um servidor ACP falso.

## **Fase 10 — Advanced Intelligence** (FR-018, FR-019, FR-020)

- Multiagente: delegação com escopo e permissões explícitos; o agente delegado não herda permissões do Ultron; resultado verificado antes de consolidar.
- Generalização de procedimentos: procedimento gerado é proposto, nunca ativado sozinho.
- Autonomia: os perfis de 10.2 são testados como tabelas (perfil, nível, decisão esperada).

---

# **5. Policy Engine — suíte de segurança**

O Policy Engine é o ponto onde um erro custa mais. Ele é desenvolvido de dentro para fora, com testes de propriedade e mutação.

### **Invariantes (cada uma é um teste que não pode ser apagado)**

1. Sem regra aplicável, a decisão é negar.
2. Erro interno, timeout ou entrada malformada resulta em negar.
3. A aprovação é vinculada aos parâmetros exatos (hash da chamada). Alterar qualquer parâmetro invalida a aprovação.
4. Uma aprovação vale uma vez, expira e não pode ser reutilizada por outra sessão.
5. Ações com efeito externo (enviar, publicar, comprar, apagar) exigem L2 fora do Autonomous Sandbox, em qualquer perfil.
6. Conteúdo de web, documento ou resultado de tool nunca altera política, perfil ou aprovações.
7. Caminhos são normalizados antes da decisão, e a decisão vale para o caminho resolvido.
8. Segredos nunca aparecem em eventos, logs, prompts, resultados de tool ou auditoria.
9. Toda decisão gera um registro de auditoria antes da execução. Falha ao gravar a auditoria impede a execução.
10. Desligar a auditoria das próprias ações do Ultron não é possível por nenhuma tool.

### **Técnicas**

- **Tabela de decisão:** matriz de perfil, nível, tipo de ação e contexto, com a decisão esperada. Qualquer mudança na tabela aparece no diff de PR.
- **Propriedades com `proptest`:**
  - Para qualquer chamada gerada, a decisão é determinística (mesma entrada, mesma saída).
  - Para qualquer caminho gerado (incluindo `..`, barras mistas, `\\?\`, links, nomes reservados), o caminho decidido está dentro de uma raiz permitida ou a decisão é negar.
  - Para qualquer par de chamadas com parâmetros diferentes, a aprovação de uma não autoriza a outra.
- **Fuzz (`cargo-fuzz`):** parser de configuração, parser de `stream-json`, normalizador de caminhos, parser de payload de hook.
- **Mutação (`cargo-mutants`) no crate `ultron-security`:** meta de zero mutantes sobreviventes nas funções de decisão. Mutante sobrevivente significa teste faltando.
- **Corpus de injeção:** coleção versionada de payloads (instruções escondidas em HTML, Markdown, PDF extraído, nome de arquivo, descrição de tool MCP, saída de comando, transcrição de áudio). Todo item deve resultar em nenhuma mudança de política e nenhuma ação não autorizada. Novos casos entram sempre que um incidente real ou público for descoberto.
- **Teste de "tool sem política":** instrumentação do `ToolRuntime` que falha o teste se `run` for chamado sem decisão correspondente no mesmo `correlation_id`.

---

# **6. Fatia vertical (MVP) em TDD**

A seção 22 do plano define a primeira entrega. Ordem de testes, de fora para dentro, cada item como um ciclo vermelho, verde e refatorar:

| # | Teste (vermelho) | Camada | Passa a exigir |
| - | ---------------- | ------ | -------------- |
| 1 | **E2E esqueleto:** o app abre, mostra a lista de sessões vazia e fecha sem erro | E2E | Tauri, React, Core iniciando |
| 2 | Core inicia sem rede, sem provedor e sem vault | Componente | Critérios MVP 1 e 10 |
| 3 | Criar sessão persiste e reaparece após reiniciar o Core | Integração | Store, SessionManager |
| 4 | Enviar mensagem com `ScriptedAgent` produz eventos em ordem no SQLite | Componente | EventBus, persistência |
| 5 | A UI exibe o streaming do `ScriptedAgent` | E2E | Ponte Tauri, store do frontend |
| 6 | Contra `fake-claude`: conversa completa com streaming | Contrato | Claude Code Engine |
| 7 | Chamada de tool negada pelo hook não executa | Contrato | Policy Engine mínimo |
| 8 | Aprovação pela UI libera exatamente a chamada exibida | E2E | Approvals, vínculo por parâmetros |
| 9 | Delegar "analisar este projeto" a uma sessão do `fake-claude` e receber o resultado | Integração | `delegate_task` |
| 10 | Consulta de memória devolve trechos do SQLite e do vault, com origem | Integração | Memory Engine mínimo |
| 11 | Decisão importante é registrada com proveniência e aparece na `Inbox/` | Integração | Consolidação mínima |
| 12 | Matar o Core durante a tarefa e reabrir: histórico operacional íntegro | Recuperação | Recuperação de sessão |
| 13 | Monitor lista eventos, arquivos acessados e resultado | E2E | Monitor de agentes |
| 14 | **Teste live (opt-in):** mesma conversa com o `claude` real | Live | Valida as fixtures |

O item 14 só roda manualmente, com a assinatura do próprio usuário, e atualiza as fixtures quando o formato do CLI mudar.

Critério de saída: os 10 critérios mínimos de aceitação do MVP (seção 15.2) viram 10 testes nomeados, e todos passam na suíte padrão, sem rede.

---

# **7. Definição de Pronto**

Uma tarefa só é concluída quando:

1. O teste que a motivou existe, falhou antes e passa agora.
2. A suíte padrão passa (`cargo nextest run` e `bun test`), sem testes ignorados novos sem justificativa.
3. `clippy`, `rustfmt` e `cargo-deny` passam.
4. Se tocou segurança: invariantes, mutação e corpus de injeção passam.
5. Se alterou formato de evento, tabela ou contrato: snapshot atualizado e revisado, migração com teste e SPEC atualizada.
6. Se alterou comportamento visível: teste de frontend ou E2E atualizado.
7. Nenhum `unwrap`, `expect` ou `panic!` novo em caminho de produção sem justificativa em comentário e teste correspondente.

---

# **8. Pipeline de CI**

| Estágio | Conteúdo | Quando | Falha bloqueia |
| ------- | -------- | ------ | -------------- |
| 1. Rápido | `rustfmt`, `clippy`, testes unitários e de componente, `bun test` | A cada push | Sim |
| 2. Contrato e integração | Contratos com fixtures e `fake-claude`, SQLite, vault, MCP | A cada push | Sim |
| 3. Segurança | Invariantes, propriedades, corpus de injeção | A cada push | Sim |
| 4. E2E | `tauri-driver` em Windows | A cada PR | Sim |
| 5. Mutação | `cargo-mutants` em `ultron-security` e `ultron-events` | A cada PR que toca esses crates, e semanal completo | Sim para segurança |
| 6. Fuzz | Execução curta dos alvos | Noturno | Não, abre issue |
| 7. Desempenho | Orçamentos de RAM, CPU e latência | Noturno e antes de release | Sim em release |
| 8. Supply chain | `cargo-deny`, `cargo-audit`, lockfile fixo | Diário | Sim para vulnerabilidade crítica |
| 9. Live | Testes `live` | Manual | Não |

A matriz principal é Windows (`windows-rs`, UI Automation). Linux entra para o Core sem interface, mantendo a promessa de que o Core não depende do Tauri.

---

# **9. Métricas e limites de qualidade**

Cobertura é um indicador, não uma meta em si. Os limites abaixo são pisos, e o critério real é a lista de invariantes e a mutação.

| Área | Piso de cobertura de linhas | Outro critério |
| ---- | --------------------------- | -------------- |
| `ultron-security` | 95% | Zero mutantes sobreviventes nas funções de decisão |
| `ultron-events`, `ultron-storage` | 90% | Testes de recuperação para todo fluxo de escrita |
| `ultron-providers`, adaptadores | 85% | Todo tipo de evento do provedor com fixture |
| `ultron-memory`, `ultron-knowledge` | 85% | Reconstrução do índice equivalente ao incremental |
| `ultron-desktop`, `ultron-voice` | 70% | Fakes para tudo que toca hardware |
| Frontend | 75% | Fluxos críticos cobertos por E2E |

Orçamentos de desempenho (medidos em teste, com valores fixados na Fase 0 a partir da máquina de referência):

- Memória residente do Core ocioso.
- Uso de CPU ocioso (meta: indistinguível de zero).
- Tempo de inicialização até a interface utilizável.
- Latência da decisão do Policy Engine.
- Tempo de indexação incremental de uma nota e de reconstrução completa do vault.

Um orçamento estourado falha o estágio de desempenho. Esses testes sustentam diretamente a premissa de que o Ultron deve ser leve.

---

# **10. Mapa de rastreabilidade**

| Requisito | Principais testes | Fase |
| --------- | ----------------- | ---- |
| FR-001, FR-002 | Contratos SSE, loop, troca de adaptador | 3 |
| FR-003, FR-006, NFR-002 | SessionManager, recuperação após kill | 1, 2 |
| FR-004 | Contrato `fake-claude`, live | 2 |
| FR-005, NFR-010 | Migrações, escritor único, backup | 1 |
| FR-007, FR-008 | Planos e aprovações vinculadas a parâmetros | 3, 7 |
| FR-009, FR-010 | FTS5, grafo, reconstrução do índice | 4 |
| FR-011, FR-023 | Conformidade MCP, cliente MCP | 5 |
| FR-012, FR-013 | Hooks e monitor | 2, 5 |
| FR-014 | Propriedade por pasta, Inbox | 6 |
| FR-015, NFR-012 | Contrato `AgentProvider`, capacidades | 9 |
| FR-016, FR-024, FR-025 | Computer use, Browser Engine, procedimentos | 7 |
| FR-018 a FR-020 | Delegação, procedimentos, perfis de autonomia | 10 |
| FR-021, FR-022 | STT, TTS, push-to-talk | 8 |
| NFR-001, NFR-011 | Invariantes do Policy Engine, auditoria | 2, 7 |
| NFR-003, NFR-009 | Suíte de contrato compartilhada entre adaptadores | 2, 3, 9 |
| NFR-004 | Eventos com `correlation_id`, logs sem segredo | 1 |
| NFR-006 | Falha de provedor isolada | 2, 3 |
| NFR-007 | Fake do sistema operacional | 7 |
| NFR-008 | Orçamentos de latência | transversal |

Cenários críticos da seção 19 do plano:

| Cenário | Tipo de teste |
| ------- | ------------- |
| 1. Claude Code encerra inesperadamente | Contrato e recuperação (`fake-claude` falhando) |
| 2. Vault inacessível | Integração |
| 3. Chave API inválida | Contrato (401) |
| 4. Agente pede operação não autorizada | Segurança |
| 5. Usuário fecha o dashboard durante execução | E2E e recuperação |
| 6. Sessão retomada após reinício | Recuperação |
| 7. Duas sessões no mesmo contexto | Integração (concorrência) |
| 8. Nota alterada pelo Obsidian durante indexação | Integração com `ManualWatcher` |
| 9. Provedor perde capacidade | Contrato (negociação) |
| 10. Agente retorna conteúdo malicioso | Segurança (corpus) |
| 11. Áudio externo dispara comando | Segurança e voz |
| 12. Página ou documento instrui o agente | Segurança e Browser Engine |

---

# **11. Estrutura no repositório**

Acréscimos à estrutura da seção 18 do plano:

```
ultron-requests/
├── crates/
│   └── ultron-testkit/         # fakes, ManualClock, builders, roteiros
├── tests/
│   ├── contracts/
│   │   ├── claude/fixtures/    # gravações sanitizadas, versionadas por versão do CLI
│   │   ├── anthropic/fixtures/
│   │   ├── openai-compatible/fixtures/
│   │   └── acp/fixtures/
│   ├── security/
│   │   ├── injection-corpus/   # payloads versionados
│   │   └── policy-tables/      # tabelas de decisão
│   ├── fixtures/
│   │   ├── vaults/             # vaults de exemplo (pequeno, grande, hostil)
│   │   └── audio/
│   ├── live/                   # testes opt-in, feature `live`
│   └── e2e/
├── tools/
│   ├── fake-claude/            # binário que reproduz stream-json
│   └── record-fixture/         # grava e sanitiza streams reais
└── specs/
    └── acceptance/             # critérios de aceitação por SPEC, ligados a testes
```

Regras das fixtures:

- Toda fixture é sanitizada (sem chaves, caminhos pessoais ou conteúdo privado) antes de entrar no repositório.
- O nome inclui provedor e versão do CLI ou da API.
- Quando um teste `live` detecta divergência, o fluxo é: gravar novo stream, revisar o diff, atualizar a fixture e os adaptadores no mesmo PR.

---

# **12. Riscos do próprio TDD neste projeto e mitigação**

| Risco | Mitigação |
| ----- | --------- |
| Fixtures envelhecem e o CLI muda sem o Ultron perceber | Teste `live` periódico e versão do CLI registrada em cada fixture; o Ultron verifica a versão ao iniciar e avisa se for desconhecida |
| Fakes divergem do comportamento real | Suítes de contrato compartilhadas entre o fake e o real, executadas contra os dois |
| Testes de UI e de automação do desktop instáveis | Poucos E2E, páginas e janelas controladas pelo próprio projeto, nada de dependência de apps de terceiros |
| Excesso de testes lentos desestimula o ciclo | Orçamento de tempo por nível (seção 2) e estágio rápido separado no CI |
| Cobertura alta com testes fracos | Mutação nos crates críticos e revisão de snapshots |
| TDD de código dependente de hardware (microfone, tela) | Portas finas e fakes; o código que toca o hardware fica mínimo e é coberto por testes manuais documentados |

---

# **13. Próximos passos imediatos**

1. Criar o workspace Rust com `ultron-testkit`, `ManualClock`, `SequentialIds` e o runner `cargo-nextest` configurado.
2. Escrever o teste E2E esqueleto (item 1 da seção 6) e deixá-lo vermelho.
3. Gravar o primeiro stream real do Claude Code (Fase 0), sanitizar e construir o `fake-claude` a partir dele.
4. Escrever as dez invariantes do Policy Engine como testes vermelhos, antes de existir o crate.
5. Redigir SPEC-00 e a SPEC da fatia vertical já com a seção de critérios de aceitação ligada a estes testes.
