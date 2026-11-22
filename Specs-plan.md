# **ULTRON-REQUESTS**

## **Plano diretor de produto, arquitetura e especificações técnicas**

Product Architecture

Rust + Tauri v2

AI Agent Platform

Open Source

Minha proposta é transformar o Ultron-Requests em uma plataforma desktop de inteligência pessoal, supervisão de agentes e automação do sistema operacional.

O projeto terá uma característica central: **não depender de um único modelo, fornecedor, agente de programação ou mecanismo de armazenamento.**

Isso significa que Claude Code, Kiro, OpenCode, APIs de LLM, modelos locais, SQLite e um vault Markdown (Obsidian) poderão coexistir, cada um com uma responsabilidade específica.

Vou estabelecer uma arquitetura-base com decisões recomendadas, requisitos funcionais, módulos, contratos e fases de implementação. Ela será a referência para as futuras specs de desenvolvimento.

# **1. Visão do produto**

# **ULTRON-REQUESTS**

Personal AI Operating Layer

Uma camada inteligente entre o usuário, seus agentes de IA e seu sistema operacional.

[Jarvis AI Assistant — A private AI command center for your desktop.](https://images.openai.com/static-rsc-4/ojIsg3SwoL7NiY4rFhwmEqSz6U9fp8cDFz_gyRRhXogD8edq0TI1DYblKU2WBh9cSHi0DwVQXA4yA8Oi0oyZZlt08rQBhm8kY7oTBRb1CS-O6aic2mxSc_E0wReIGn5Dk0Ga2rYEensajbiV_Q79aEkHuuW3pYQhJLz_06DpfUI?purpose=inline)

[jarvis.institute](https://jarvis.institute/?utm_source=chatgpt.com)

**Inteligência**

LLMs, agentes e planejamento.

**Memória**

Conhecimento persistente e contextual.

**Operação**

Controle e observação do desktop.

**Supervisão**

Políticas, aprovações e auditoria.

### **Objetivo principal**

Construir um agente que consiga:

1. Conversar naturalmente com o usuário.
2. Raciocinar usando APIs de LLM ou agentes externos.
3. Utilizar Claude Code e, futuramente, Kiro como provedores de agentes, por integrações oficialmente suportadas.
4. Acompanhar outros agentes que estejam trabalhando independentemente.
5. Controlar o computador utilizando mouse, teclado, tela, janelas e sistema de arquivos.
6. Manter memória persistente e contextual.
7. Pesquisar, recuperar e consolidar conhecimento.
8. Executar tarefas autônomas com políticas de segurança.
9. Coordenar múltiplos agentes e projetos.
10. Manter histórico auditável das suas atividades.

### **O que o Ultron não deve ser**

Não quero que a arquitetura dependa de um agente monolítico que concentra todas as responsabilidades.

Também não quero que ele seja apenas:

- Um chatbot com acesso ao terminal.
- Uma interface alternativa para Claude Code.
- Um sistema que depende exclusivamente de computer-use.
- Um wrapper de APIs de LLM.
- Um RAG simples que armazena embeddings.

A proposta é um sistema modular com núcleo próprio, memória independente e integrações intercambiáveis.

## **2. Os seis pilares funcionais**

[The Vertical AI - AI-Native Enterprise OS for Conversations](https://images.openai.com/static-rsc-4/_ApatfrxKl-f8cttl43W2OeHxQn_eGjZlvp_nJqAn1noePembSrW93DuLHc120Vy9UkAKV9eHc8kXCWRrsft1NuzjDYREUCOLk-wwreXz2CzKARpee6p8XZkY6Zn-91GyoIAS40oq91dSp5r3Hdc1vwFVbh0Zw_fvPr1EDc3a8k?purpose=inline)

**01. Intelligence Engine**

Camada de inteligência responsável por raciocínio, planejamento, seleção de provedores, processamento de contexto e utilização de ferramentas.

[SharedMemory — Your Agents Don't Just Remember. They Decide.](https://images.openai.com/static-rsc-4/JKWhaP_A-5o1NfQtce4C75xQwocoDaedXTd2M23RuPBfhu-dgdv7DldiesPeWMYMT6C9RXS21vP-LC_S2VnjcBamev2zZ7I_3jk4F2N9yim98V7iq_HIlth0I8Ku_Z1xu73EjFvVVQBRVV8qyp-AmEyGX6xXP3a_xpCRwOVm24o?purpose=inline)

**02. Memory Engine**

Sistema de memória de longo prazo, episódica, semântica e procedural, integrando SQLite e um vault Markdown (Obsidian).

[Codex Windows Computer Use 指南 | Mason AI Lab](https://images.openai.com/static-rsc-4/3EHW9ZcVOrSJ-PJqr86nsWFrOrOcYXELd1jhFg5WpggIWTDsMizpy0uPy2HwNWHEqddXEdWAVetwTG_3TPPE6v7WpZFZ9650LsMxbPWEZvw1nL6EblScA5QMuzX7i-23ucOtoXgvQntRTY8lCJFblI91y_4XShzF1KYSY-C9h1E?purpose=inline)

**03. Desktop Engine**

Interface com o sistema operacional, automação visual, captura de tela, arquivos, janelas, mouse, teclado e aplicações.

[AI Digital Intelligence Education - Bixing Technology](https://images.openai.com/static-rsc-4/UoG1FtL7PcjiApM64_rRN7FUKfZe2v1zXTOtqDEczurDJD81f5q-Yv0aNzfcE4PJ5T4IixNj2ZFXWFYRDafbsBaA5YhmCpi9yWRmt30QS-8lIXux1A1s-v_Xyk3CInbk7v0NrfdG3SECjZAsKTaiFqa9dy9Gdg412Ywwr1tydII?purpose=inline)

**04. Agent Ecosystem**

Integração, gerenciamento, observação, supervisão e coordenação de agentes externos.

[Neon Shield: Futuristic Cybersecurity Interface - Free AI Stock Photo | PromptsZone](https://images.openai.com/static-rsc-4/h5iCZ1I0SeGSEZNLQ4UG8qYvfDJrj8GwG-DSzr5dcOCwAV130JSGoVv41pw_CMO371gxWYVbstgJbFC5bROccXlF8YFmzHMtk08A16kE5pPksQN-pKmA0Bb5pre5CQ1Y4MhOFCQ471j-wLjeRp5rTQHjc-fzS1AVPtK-oUbyk5Y?purpose=inline)

**05. Security Engine**

Manifesto, permissões, aprovação humana, isolamento de execução, auditoria e controle de riscos.

[2026 Chatbot Comparison: How AI Is Becoming Workflow Software for Windows | Windows Forum](https://images.openai.com/static-rsc-4/yRoztK6U_lcHQaKRKYES75Ml4iQG1iBR-6aNRBMqT3acKAAQ4PmCSnR3KL2QbucB-CRuHGx6n5G9LRaX9dqd6mWJfoN5LY88x8FE5PIam1EEIP9cOr1IWIpV8d8nhtxwL6qpX8ko5vkiwjTpC3oSkgrGdN1c8jeHOkpqURhra-E?purpose=inline)

**06. User Experience**

Dashboard, chat, interface de voz, Floating Companion, monitoramento, notificações e interface de administração.

# **3. Arquitetura geral do sistema**

Minha decisão seria utilizar uma arquitetura modular orientada a eventos, com um núcleo Rust responsável pelas regras de negócio.

O sistema terá quatro fronteiras principais:

- Desktop Application: apresentação e interação.
- Ultron Core: coordenação e regras de negócio.
- Provider Layer: comunicação com sistemas externos.
- Data Layer: armazenamento, recuperação e persistência.

### **3.1 Diagrama arquitetural**

## **ULTRON DESKTOP**

**Tauri v2 + React + TypeScript**

Dashboard · Chat · Voice · Floating Companion · Notifications

## **ULTRON CORE**

Rust · Tokio · Application Services

**Orchestrator**

Planejamento e coordenação

**Provider Manager**

LLMs e agentes

**Memory Engine**

Recuperação contextual

**Policy Engine**

Segurança e autorização

**Tool Runtime**

Execução de ferramentas

**Event Bus**

Eventos e comunicação

**Session Manager**

Sessões e conversas

**Audit Manager**

Histórico e rastreabilidade

**Provider Layer**

Claude Code · Kiro · APIs · Ollama · MCP · ACP

**Desktop Layer**

Computer Use · Filesystem · Windows · Processes

**SQLite**

Estado

**Vault (Obsidian)**

Conhecimento

A principal característica é que nenhum desses módulos precisa conhecer a implementação interna dos outros. Eles se comunicam por contratos tipados e serviços definidos pelo Core.

### **3.2 Divisão dos módulos Rust**

Eu organizaria o backend em crates internos, mesmo que inicialmente todos estejam no mesmo workspace.

| Crate                 | Responsabilidade                     |
| --------------------- | ------------------------------------ |
| `ultron-core`         | Estado e regras centrais             |
| `ultron-orchestrator` | Planejamento e execução de tarefas   |
| `ultron-providers`    | Interfaces e registro dos provedores |
| `ultron-memory`       | Abstração unificada de memória       |
| `ultron-storage`      | Persistência SQLite e repositórios   |
| `ultron-knowledge`    | Vault, FTS5, grafo e recuperação     |
| `ultron-desktop`      | Automação e integração com o sistema |
| `ultron-voice`        | Captura, transcrição e síntese de voz |
| `ultron-security`     | Manifesto e políticas                |
| `ultron-events`       | Eventos e comunicação interna        |
| `ultron-mcp`          | Servidor e cliente MCP               |
| `ultron-audit`        | Auditoria e registros                |
| `ultron-tauri`        | Integração entre Core e interface    |

Não significa que todos precisam ser crates independentes desde o primeiro commit. A separação define fronteiras e evita acoplamento prematuro.

### **3.3 Infraestrutura interna**

Decisões propostas:

- Rust Edition estável disponível na implementação.
- Tokio para concorrência assíncrona.
- `serde` para contratos e serialização.
- `tracing` para observabilidade.
- `sqlx` ou outra camada SQL tipada para SQLite.
- `reqwest` para comunicação HTTP.
- `tokio::sync` para canais internos.
- Migrações versionadas.
- Testes unitários, integração e testes de contrato.

Não colocaria LangChainRust ou outro framework de agentes como dependência obrigatória. O Ultron precisa controlar seu próprio ciclo de execução e não depender de uma abstração que talvez não represente adequadamente os diferentes provedores.

# **4. Provider Management System**

Este é um dos subsistemas mais importantes.

O Ultron terá dois tipos de provedores, e essa distinção precisa existir até nos contratos do Rust.

## **4.1 LLM Providers — provedores de modelos**

O Ultron controla o loop de agente. O provedor fornece o modelo que realiza o raciocínio.

## **LLM Provider Registry**

[image](https://www.google.com/s2/favicons?domain=https://www.anthropic.com\&sz=32)

**Anthropic API**

Claude models

[image](https://www.google.com/s2/favicons?domain=https://openai.com\&sz=32)

**OpenAI API**

GPT models

[image](https://www.google.com/s2/favicons?domain=https://ai.google.dev\&sz=32)

**Google AI**

Gemini models

[image](https://www.google.com/s2/favicons?domain=https://ollama.com\&sz=32)

**Ollama**

Modelos locais

**OpenAI-compatible**

Endpoints customizados

### **Funcionalidades obrigatórias**

- Registro de múltiplos provedores.
- Configuração de chaves e credenciais.
- Seleção de modelo por tarefa.
- Streaming de respostas.
- Suporte a ferramentas quando disponível.
- Suporte a imagens quando disponível.
- Limites de contexto.
- Timeout e retries.
- Cancelamento de geração.
- Consulta de status.
- Identificação de capacidades.
- Registro de uso e custos quando o provedor fornecer esses dados.

O Registry não pode assumir que todos os modelos suportam as mesmas funcionalidades.

Por isso, cada provedor deve declarar suas capacidades.

Exemplo conceitual:

```
pub struct ModelCapabilities {
    pub streaming: bool,
    pub tool_calling: bool,
    pub vision: bool,
    pub structured_output: bool,
    pub reasoning_effort: bool,
    pub context_window: Option<u64>,
}
```

## **4.2 Agent Providers — agentes completos**

Aqui entram os runtimes que possuem seu próprio loop, ferramentas e contexto.

[image](https://www.google.com/s2/favicons?domain=https://claude.ai\&sz=32)

**Claude Code**

Integração prioritária

Agent SDK / CLI oficial / hooks

[image](https://www.google.com/s2/favicons?domain=https://kiro.dev\&sz=32)

**Kiro**

Fase futura

ACP / headless oficialmente suportado

[image](https://www.google.com/s2/favicons?domain=https://opencode.ai\&sz=32)

**OpenCode**

SDK / CLI / eventos

### **Contrato AgentProvider**

O contrato interno deve ser independente do protocolo utilizado pelo agente.

```
#[async_trait]
pub trait AgentProvider: Send + Sync {
    async fn initialize(&self) -> ProviderResult<()>;

    async fn capabilities(
        &self,
    ) -> ProviderResult<AgentCapabilities>;

    async fn create_session(
        &self,
        config: SessionConfig,
    ) -> ProviderResult<AgentSession>;

    async fn send_message(
        &self,
        session_id: &str,
        message: AgentMessage,
    ) -> ProviderResult<()>;

    async fn cancel(
        &self,
        session_id: &str,
    ) -> ProviderResult<()>;

    async fn resume(
        &self,
        session_id: &str,
    ) -> ProviderResult<AgentSession>;

    async fn shutdown(&self) -> ProviderResult<()>;
}
```

Os eventos seriam recebidos por um canal assíncrono padronizado, não por retornos contendo apenas texto.

### **Capacidades de cada agente**

```
pub struct AgentCapabilities {
    pub streaming: bool,
    pub session_resume: bool,
    pub interactive_input: bool,
    pub permission_requests: bool,
    pub structured_events: bool,
    pub image_input: bool,
    pub tool_observation: bool,
    pub hooks: bool,
    pub mcp_support: bool,
}
```

Essa lista pode crescer. O contrato precisa contemplar capacidades opcionais, não tornar todas obrigatórias.

### **4.3 Particularidades do Claude Code**

O Claude Agent SDK oferece funcionalidades do runtime do Claude Code, incluindo ferramentas, sessões, hooks, permissões, MCP e subagentes. Sua implementação oficial está disponível em Python e TypeScript. Para o Core Rust, a documentação também prevê a execução do CLI como subprocesso com saída JSON estruturada.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://code.claude.com\&sz=32)

Claude Code Docs+1



Minha escolha seria:

**Primeira implementação:** adaptador Rust que gerencia o processo oficial do Claude Code e consome sua saída estruturada.

**Implementação avançada:** integração com Agent SDK por uma ponte TypeScript, somente quando uma funcionalidade não estiver adequadamente exposta pelo CLI.

Não faria uma implementação própria do protocolo interno do Claude.

Um cuidado jurídico e operacional: a Anthropic estabelece condições específicas para executar Claude Code dentro de produtos de terceiros. O binário não deve ser modificado, as autenticações devem seguir os fluxos oficiais e o uso precisa respeitar as condições comerciais aplicáveis. O Ultron não deve capturar ou intermediar credenciais OAuth da conta Claude.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://code.claude.com\&sz=32)

Claude Code Docs+1



Assim, a arquitetura pode suportar tanto o uso de credenciais API próprias quanto a execução do CLI oficial com autenticação nativa do usuário, quando permitida pelas condições aplicáveis.

### **4.4 Particularidades do Kiro**

Eu deixaria Kiro planejado desde agora, mas não o trataria como uma integração genérica de CLI.

A melhor interface técnica é o **Agent Client Protocol (ACP)**.

O Kiro CLI disponibiliza `kiro-cli acp`, comunicando-se por JSON-RPC 2.0 via stdin/stdout. O ACP permite estabelecer sessões, enviar prompts, receber atualizações e encaminhar solicitações de permissão. O Kiro também documenta integrações personalizadas que implementam o papel de cliente ACP.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://kiro.dev\&sz=32)

Kiro+2



Eu criaria:

```
providers/agents/kiro/
├── acp_client.rs
├── initialization.rs
├── sessions.rs
├── prompts.rs
├── updates.rs
├── permissions.rs
├── capabilities.rs
└── errors.rs
```

O adaptador deve negociar capacidades em tempo de execução, sem assumir que todas as extensões específicas do Kiro estejam disponíveis.

Há uma ressalva: a Kiro permite sua assinatura em interfaces nativas e clientes ACP compatíveis, mas proíbe o uso por harnesses de automação de terceiros que desviem solicitações para fora das interfaces nativas. Portanto, o Ultron precisará atuar como cliente ACP genuíno, com uma interface própria para a interação e sem transformar a assinatura em um serviço intermediado. A modalidade de autenticação e distribuição precisa ser validada antes da implementação pública.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://kiro.dev\&sz=32)

Kiro+1



O modo headless com API key será uma alternativa para automações de desenvolvimento autorizadas, mas não deve ser confundido com uma sessão interativa: a documentação atual informa que ele não permite entrada adicional do usuário no meio da execução.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://kiro.dev\&sz=32)

Kiro+1



### **4.5 Modos de operação dos provedores**

O Provider Manager precisa diferenciar três situações:

| Modo      | Comportamento                                                            |
| --------- | ------------------------------------------------------------------------ |
| Managed   | Ultron inicia e controla a sessão                                        |
| Connected | Ultron se conecta a uma sessão suportada                                 |
| Observed  | Ultron acompanha uma sessão externa, inicialmente sem controle garantido |

Isso resolve um problema importante: uma sessão iniciada dentro do Ultron e uma sessão iniciada manualmente no terminal não têm necessariamente as mesmas possibilidades de interação.

**Regra:** não apresentar uma integração como controlável quando ela só oferece observabilidade.

# **5. Agent Ecosystem — integração e coordenação**

Além do Provider Manager, teremos um sistema específico de supervisão.

O objetivo é permitir que o Ultron acompanhe os agentes que você já utiliza no computador, mesmo quando eles não foram iniciados por ele.

### **5.1 Funcionalidades**

| ID     | Funcionalidade                               |
| ------ | -------------------------------------------- |
| AG-001 | Detectar agentes instalados                  |
| AG-002 | Identificar processos ativos                 |
| AG-003 | Criar sessões gerenciadas                    |
| AG-004 | Observar sessões externas                    |
| AG-005 | Identificar projeto e diretório              |
| AG-006 | Receber eventos e alterações                 |
| AG-007 | Acompanhar ferramentas utilizadas            |
| AG-008 | Monitorar conclusão e erros                  |
| AG-009 | Recuperar contexto por sessão                |
| AG-010 | Enviar orientação ao agente quando suportado |
| AG-011 | Solicitar aprovação                          |
| AG-012 | Manter histórico independente por sessão     |
| AG-013 | Visualizar múltiplos agentes simultaneamente |
| AG-014 | Encerrar ou cancelar sessões gerenciadas     |

### **5.2 Integração bidirecional**

O Ultron disponibilizará ferramentas via MCP.

Ao mesmo tempo, utilizará hooks, ACP, SDKs e APIs dos agentes para receber informações.

É importante entender a divisão:

- ACP: conexão entre o Ultron, como cliente, e um agente como Kiro.
- MCP: conexão entre um agente e ferramentas ou dados disponibilizados pelo Ultron.
- Hooks: pontos de observação e intervenção no ciclo de execução, quando disponíveis.
- SDK: interface programática específica do runtime.
- CLI: execução e gerenciamento de processos.

A documentação do Kiro diferencia explicitamente ACP e MCP: ACP conecta o cliente ao agente, enquanto MCP conecta o runtime a ferramentas e fontes de dados.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://kiro.dev\&sz=32)

Kiro+1



### **5.3 MCP Server do Ultron**

Ferramentas previstas:

| Ferramenta MCP         | Finalidade                    |
| ---------------------- | ----------------------------- |
| `memory_search`        | Pesquisar memória             |
| `memory_read`          | Recuperar registro específico |
| `memory_propose`       | Propor uma nova memória       |
| `memory_write`         | Registrar memória autorizada  |
| `project_context`      | Consultar contexto do projeto |
| `task_get`             | Consultar tarefas             |
| `task_update`          | Atualizar estado de tarefa    |
| `desktop_status`       | Consultar estado do desktop   |
| `approval_request`     | Solicitar autorização         |
| `agent_session_status` | Consultar estado de sessão    |

Eu não liberaria todas as ferramentas para todos os agentes.

O MCP Server precisa aplicar autenticação local, escopo por projeto e permissões por ferramenta.

Por exemplo, um agente pode ter acesso de leitura à memória do AMOTIF sem ter permissão para consultar dados de outros projetos.

# **6. Memory Engine — armazenamento, recuperação e conhecimento**

Aqui consolidamos os mecanismos de armazenamento sem tratá-los como concorrentes.

Minha decisão:

**SQLite**

Base operacional e índice

Fonte de verdade dos registros estruturados do Ultron e índice reconstruível do vault (FTS5 + grafo de links).

**Vault Markdown (Obsidian)**

Conhecimento

Fonte de verdade do conhecimento: notas legíveis, editáveis e navegáveis pelos agentes.

O projeto não utiliza banco vetorial. A navegação de informações é feita por busca textual (FTS5) e pelo grafo de links do vault. Busca vetorial poderá ser adicionada no futuro como uma tabela `sqlite-vec` no mesmo banco, sem servidor adicional (ver 6.2.5).

## **6.1 SQLite — dados estruturados**

Responsabilidades:

- Usuários e configurações.
- Projetos.
- Tarefas.
- Conversas.
- Sessões de agentes.
- Execuções.
- Aprovações.
- Permissões.
- Eventos de auditoria.
- Registros de memória.
- Relações entre memórias.
- Histórico de sincronização.
- Estado dos provedores.

### **Tabelas iniciais**

```
providers
provider_capabilities
projects
tasks
conversations
messages
agent_sessions
agent_runs
agent_events
approvals
permissions
memory_items
memory_chunks
memory_relations
notes
note_headings
note_tags
graph_nodes
graph_edges
notes_fts
index_jobs
audit_events
```

Eu utilizaria migrações versionadas e transações explícitas.

Para buscas textuais, utilizaria SQLite FTS5. Dessa forma, o sistema recupera informações por termos exatos sem depender de embeddings.

## **6.2 Índice do vault — FTS5 e grafo de conhecimento**

O vault é uma pasta de arquivos `.md`. O Ultron não depende do Obsidian instalado: ele lê e indexa arquivos, e o Obsidian é apenas a interface humana de edição.

O agente não percorre o vault abrindo arquivos às cegas. Ele navega pelo índice no SQLite e lê do disco apenas o trecho necessário.

### **6.2.1 Indexação**

Um watcher (crate `notify`) acompanha o vault. Cada arquivo alterado é identificado por hash de conteúdo e reprocessado incrementalmente.

```
notes         (id, path, title, project_id, type, hash, updated_at)
note_headings (note_id, level, text, start_line, end_line)
note_tags     (note_id, tag)
graph_nodes   (id, kind, ref, source)          -- source: vault | graphify
graph_edges   (from_node, to_node, relation, provenance)
notes_fts     (FTS5: title, aliases, headings, body)
```

- Tokenizer FTS5 `unicode61 remove_diacritics 2`, para que "autenticação" e "autenticacao" sejam equivalentes.
- Frontmatter YAML (`memory_id`, `project`, `type`, `aliases`, `tags`) é indexado junto ao corpo.
- Wikilinks `[[...]]` geram arestas com `provenance = explicit`. Relações sugeridas por LLM geram arestas com `provenance = inferred`.
- O índice é derivado do vault e pode ser reconstruído a qualquer momento.

### **6.2.2 Ferramentas de navegação**

Expostas pelo Tool Runtime (Native Mode) e pelo MCP Server (Claude Code, Kiro e demais agentes):

| Ferramenta                      | Retorno                                          |
| ------------------------------- | ------------------------------------------------ |
| `vault_search(query, project?)` | Top N notas com trecho e heading correspondente  |
| `vault_outline(path)`           | Árvore de headings, sem corpo                    |
| `vault_read(path, heading?)`    | Nota inteira ou apenas uma seção                 |
| `vault_links(path)`             | Links de saída e backlinks                       |
| `vault_list(dir)`               | Notas de uma pasta, com título e tipo            |

Todas aplicam escopo por projeto e registram as leituras em `audit_events`.

### **6.2.3 Estratégia de navegação**

Revelação progressiva: buscar, ver trechos, ler a seção, seguir links.

Exemplo, para uma alteração de autenticação no AMOTIF:

1. O Core injeta `Projects/AMOTIF/Overview.md` como contexto inicial do projeto.
2. O agente chama `vault_search("autenticação", project=amotif)`.
3. Lê apenas a seção relevante com `vault_read("Decisions.md", heading="Auth")`.
4. Segue `[[Fastify Plugins]]` com `vault_links` até o procedimento relacionado.

Nas sessões gerenciadas do Claude Code, um hook `PreToolUse` antes de Glob/Grep pode sugerir a consulta ao índice do vault primeiro.

### **6.2.4 Integração com graphify**

Para repositórios de código, o Ultron não reimplementa a extração de grafo. Quando existir um `graph.json` gerado pelo graphify, ele é importado para `graph_nodes` e `graph_edges` com `source = graphify`. Assim, código e conhecimento são navegados pelas mesmas ferramentas.

### **6.2.5 Limitações e evolução**

Busca textual não cobre consultas em que as palavras não coincidem com o texto da nota. Mitigações:

- Expansão de consulta pelo LLM (sinônimos, termos em PT/EN) antes de `vault_search`.
- `aliases` e `tags` no frontmatter.
- Navegação pelo grafo a partir de notas próximas.

Se isso se mostrar insuficiente, a evolução prevista é uma tabela `sqlite-vec` no mesmo banco, com embeddings gerados dentro do processo. Isso não exige servidor adicional nem altera a divisão de responsabilidades.

## **6.3 Obsidian — integração humana**

O Obsidian será a interface humana do vault, não uma dependência do sistema.

Através dele, o usuário poderá:

- Ler memórias.
- Editar conhecimentos.
- Consultar decisões.
- Criar novas notas.
- Importar documentação.
- Revisar informações propostas pelo Ultron.

Estrutura sugerida:

```
Ultron-Vault/
├── User/
│   ├── Context.md
│   └── Preferences.md
│
├── Projects/
│   ├── AMOTIF/
│   │   ├── Overview.md
│   │   ├── Architecture.md
│   │   └── Decisions.md
│   └── AutoHarness-3D/
│
├── Knowledge/
│   ├── Technical/
│   └── General/
│
├── Procedures/
│
├── Ultron/
│   ├── Agents/
│   ├── Journal/
│   └── Episodes/
│
└── Inbox/
```

### **Propriedade por pasta**

Não haverá sincronização bidirecional. Cada pasta tem um único dono:

| Pasta                                             | Dono          | Comportamento do Ultron                              |
| ------------------------------------------------- | ------------- | ---------------------------------------------------- |
| `User/`, `Projects/`, `Knowledge/`, `Procedures/` | Usuário       | Somente leitura e indexação                          |
| `Ultron/`                                         | Ultron        | Escrita; o usuário apenas lê                         |
| `Inbox/`                                          | Ultron propõe | Cria a nota; o usuário revisa e move para sua pasta  |

Quando o Ultron precisa registrar conhecimento consolidado, ele cria uma proposta em `Inbox/`. Quando o usuário move ou edita a nota, ela é reindexada.

Isso também implementa a proveniência: conteúdo nas pastas do usuário é validado; conteúdo em `Inbox/` é inferido.

**Regra essencial:** o Ultron nunca escreve em pastas pertencentes ao usuário. Não há resolução de conflitos porque não há escrita concorrente.

## **7. Memória cognitiva: como o Ultron vai aprender com as experiências**

Não quero limitar o Memory Engine a simplesmente armazenar conversas.

Ele precisa conseguir transformar experiências em conhecimento útil.

Eu adotaria quatro categorias.

### **7.1 Working Memory — memória de trabalho**

Contexto temporário da atividade atual.

Exemplos:

- Qual é a tarefa atual?
- Qual agente está trabalhando?
- Quais arquivos estão envolvidos?
- Quais decisões foram tomadas durante esta sessão?
- Quais informações ainda estão pendentes?

Essa memória deve ter ciclo de vida associado à sessão.

### **7.2 Episodic Memory — memória episódica**

Registra acontecimentos e experiências.

Exemplos:

- Claude Code implementou uma funcionalidade no AMOTIF.
- O agente encontrou uma falha em um teste.
- O Kiro propôs uma abordagem diferente.
- O usuário rejeitou uma implementação.
- Um determinado procedimento causou um erro.

Cada episódio deve ter data, origem, projeto, sessão e resultado.

### **7.3 Semantic Memory — memória semântica**

Conhecimento consolidado e reutilizável.

Exemplos:

- Arquitetura do AMOTIF.
- Preferências de implementação.
- Tecnologias utilizadas.
- Decisões arquiteturais.
- Convenções de código.
- Informações técnicas validadas.

É a categoria que mais se beneficia do vault e do grafo de links.

### **7.4 Procedural Memory — memória procedural**

Conhecimento sobre como executar determinadas atividades.

Exemplos:

- Como iniciar testes no projeto.
- Como realizar uma migração de banco.
- Como organizar plugins Fastify.
- Como preparar o ambiente de desenvolvimento.
- Como executar procedimentos recorrentes no computador.

Pode armazenar procedimentos estruturados e templates reutilizáveis.

### **7.5 Ciclo de consolidação**

**Experiência**

Mensagens · Eventos · Ações · Resultados

**Extração**

Identificar fatos, decisões, preferências e procedimentos.

**Validação**

Proveniência, confiança, duplicidade e relevância.

**Consolidação**

Transformar episódios em conhecimento reutilizável.

**Persistência**

SQLite + vault, conforme configuração.

O sistema deve distinguir:

- Informação fornecida pelo usuário.
- Informação observada.
- Informação inferida pelo LLM.
- Informação validada.
- Informação desatualizada.

Isso evita que uma hipótese gerada pelo agente se transforme automaticamente em uma verdade permanente.

### **7.6 Recuperação contextual**

Quando uma tarefa começar, o Ultron deve executar uma recuperação contextual.

Exemplo:

O usuário solicita uma alteração no AMOTIF.

O Memory Engine consulta:

1. Conhecimento geral relevante.
2. Memórias específicas do AMOTIF.
3. Decisões arquiteturais.
4. Experiências anteriores com Claude Code.
5. Procedimentos de execução.
6. Tarefas pendentes relacionadas.

Depois, constrói um pacote de contexto com prioridade e limites de tamanho.

O pacote será encaminhado ao LLM ou agente executor.

**Regra:** memória recuperada é contexto de referência, não uma instrução capaz de sobrepor políticas de segurança ou o pedido atual do usuário.

# **8. Intelligence Engine e Orchestrator**

Aqui fica a inteligência central do Ultron.

É importante não confundir o Intelligence Engine com o Agent Provider.

O primeiro administra o comportamento do Ultron. O segundo pode delegar o raciocínio e execução para um agente externo.

### **8.1 Modos de inteligência**

Eu definiria quatro modos:

**Native Mode**

Modo principal

O Ultron utiliza diretamente uma API de LLM ou modelo local. Ele controla o loop, as ferramentas, a memória e o planejamento.

**Agent Provider Mode**

O Ultron utiliza um runtime externo, como Claude Code, como provedor de agente para processar solicitações.

**Supervisor Mode**

O Ultron acompanha um ou mais agentes que estão trabalhando independentemente.

**Hybrid Mode**

O Ultron utiliza uma API para raciocínio próprio, delega implementação para agentes e acompanha as execuções.

### **8.2 Fluxo do Orchestrator**

O ciclo de execução deverá ser:

```
RECEIVE REQUEST
      |
      v
UNDERSTAND INTENT
      |
      v
LOAD CONTEXT
      |
      v
SELECT INTELLIGENCE
      |
      v
DRAFT TASK
      |
      v
GENERATE PLAN
      |
      v
VALIDATE POLICIES
      |
      v
HUMAN APPROVAL (if required)
      |
      v
SELECT EXECUTOR
      |
      v
EXECUTE
      |
      v
OBSERVE EVENTS
      |
      v
VERIFY RESULT
      |
      v
CONSOLIDATE MEMORY
      |
      v
AUDIT AND RESPOND
```

Nem toda mensagem precisa passar por todas as etapas.

Uma pergunta simples pode ser respondida sem planejamento. Uma tarefa com alteração de arquivos pode exigir plano, aprovação e verificação.

### **8.3 Planejamento de tarefas**

O Orchestrator deve criar uma representação estruturada de tarefa.

Exemplo:

```
{
  "task_id": "uuid",
  "objective": "Implementar autenticação",
  "project_id": "amotif",
  "scope": [
    "src/plugins/auth",
    "tests/auth"
  ],
  "out_of_scope": [
    "database migrations"
  ],
  "executor": {
    "provider": "claude-code"
  },
  "steps": [
    {
      "id": "step-1",
      "description": "Analisar arquitetura existente",
      "status": "pending"
    },
    {
      "id": "step-2",
      "description": "Implementar autenticação",
      "status": "pending"
    },
    {
      "id": "step-3",
      "description": "Executar testes",
      "status": "pending"
    }
  ]
}
```

O plano precisa ser visível e revisável pelo usuário.

Aprová-lo não concede autorização ilimitada: cada operação sensível ainda passa pelo Policy Engine.

### **8.4 Multi-agent orchestration**

Futuramente, o Ultron poderá coordenar mais de um agente.

Exemplo:

- Claude Code analisa a arquitetura.
- OpenCode desenvolve uma implementação.
- Kiro realiza uma revisão especializada, quando habilitado.
- Ultron consolida os resultados.

Entretanto, eu não começaria com execução paralela irrestrita.

Cada agente deve possuir:

- Sessão independente.
- Objetivo delimitado.
- Contexto controlado.
- Diretório de trabalho identificado.
- Permissões específicas.
- Resultado verificável.

Modificações simultâneas no mesmo repositório precisarão de estratégias de isolamento, como worktrees Git, para evitar conflitos.

# **9. Desktop Engine — controle real do computador**

Este módulo será responsável pela operação do sistema operacional.

A biblioteca `computer-use-rs` será avaliada como implementação principal das primitivas, mas manteria uma abstração interna para que outra implementação possa ser adicionada caso surjam limitações por plataforma.

### **9.1 Capacidades**

| ID     | Capacidade                         | Prioridade |
| ------ | ---------------------------------- | ---------- |
| DE-001 | Capturar tela                      | Alta       |
| DE-002 | Mover mouse                        | Alta       |
| DE-003 | Cliques                            | Alta       |
| DE-004 | Digitar texto                      | Alta       |
| DE-005 | Scroll                             | Alta       |
| DE-006 | Identificar janelas                | Alta       |
| DE-007 | Ativar e alternar janelas          | Alta       |
| DE-008 | Capturar árvore de acessibilidade  | Média      |
| DE-009 | Ler arquivos autorizados           | Alta       |
| DE-010 | Criar e modificar arquivos         | Alta       |
| DE-011 | Gerenciar processos                | Média      |
| DE-012 | Executar aplicações                | Média      |
| DE-013 | Operar múltiplos monitores         | Média      |
| DE-014 | Reconhecimento visual de elementos | Média      |
| DE-015 | Gerenciamento de clipboard         | Média      |

### **9.2 Computer Use**

O fluxo visual será:

```
SCREEN CAPTURE
      |
      v
IMAGE PROCESSING
      |
      v
MULTIMODAL LLM
      |
      v
ACTION PROPOSAL
      |
      v
POLICY VALIDATION
      |
      v
APPROVAL (if necessary)
      |
      v
COMPUTER-USE-RS
      |
      v
ACTION RESULT
      |
      v
SCREEN VERIFICATION
```

Uma ação visual não deve ser considerada concluída apenas porque o clique foi enviado. O Ultron deverá verificar o resultado na tela ou pela árvore de acessibilidade.

### **9.3 Estratégia de implementação**

Eu separaria a automação em três níveis:

- Accessibility-first: utilizar árvore de acessibilidade e identificadores semânticos quando disponíveis.
- Visual automation: interpretar screenshots e localizar elementos.
- Direct input: coordenadas, teclado e mouse como mecanismos de execução.

Isso tende a ser mais robusto do que depender exclusivamente de coordenadas.

# **10. Security Engine — segurança, permissões e supervisão humana**

Essa camada é transversal. Nenhum módulo deve conseguir realizar uma operação privilegiada sem passar pelas políticas definidas no Core.

## **10.1 Níveis de autorização**

Eu adotaria quatro níveis.

| Nível | Política                | Exemplo                                       |
| ----- | ----------------------- | --------------------------------------------- |
| L0    | Permitido               | Consultar uma memória autorizada              |
| L1    | Permitido com auditoria | Ler arquivos do projeto                       |
| L2    | Aprovação humana        | Excluir arquivos, executar comandos sensíveis |
| L3    | Negado                  | Acessar credenciais explicitamente proibidas  |

As políticas serão configuráveis por:

- Agente.
- Provedor.
- Projeto.
- Diretório.
- Ferramenta.
- Tipo de operação.
- Sessão.
- Perfil de autonomia.

### **10.2 Perfis de autonomia**

Uma configuração importante seria permitir que o usuário escolha o nível de autonomia do Ultron.

**Observer**

Conservador

O Ultron observa, registra e consulta informações, sem executar ações no computador.

**Assisted**

Pode executar tarefas simples e solicitar aprovações para operações sensíveis.

**Trusted Project**

Permite autonomia ampliada em diretórios e projetos previamente autorizados, mantendo restrições globais.

**Autonomous Sandbox**

Avançado

Pode executar sequências de tarefas dentro de um ambiente isolado com limites específicos.

O perfil Autonomous Sandbox não significa acesso irrestrito à máquina. Ele deve funcionar com diretório de trabalho, permissões, limites de processo e recursos explicitamente delimitados.

### **10.3 Aprovações**

Cada solicitação de aprovação deve apresentar:

- Quem está solicitando.
- Qual operação será realizada.
- Qual recurso será afetado.
- Por que a operação é necessária.
- Qual será seu impacto.
- Qual é o risco identificado.
- Qual sessão originou a solicitação.

Exemplo:

```
APPROVAL REQUEST

Agent: Claude Code
Project: AMOTIF

Action:
Delete file

Resource:
src/plugins/auth/legacy.ts

Reason:
File is no longer referenced.

Risk:
Potential loss of existing implementation.

Options:
[Approve Once]
[Deny]
[Cancel Session]
```

As autorizações precisam ser vinculadas aos parâmetros exatos da operação, com validade limitada. Uma aprovação para excluir um arquivo não deve autorizar outro comando ou recurso diferente.

### **10.4 Segurança na integração de agentes**

Há um aspecto que precisa estar muito bem documentado:

O Ultron pode observar um agente sem ter autoridade para bloquear suas ações.

Por isso, teremos duas situações:

1. Enforcement: integração que permite interceptar e bloquear uma operação antes da execução.
2. Monitoring: integração que apenas informa o que aconteceu.

Os hooks `PreToolUse` do Claude Code permitem controlar chamadas antes da execução; eventos posteriores servem para acompanhamento. Há também limitações de cobertura que precisam ser consideradas, como referências de arquivos inseridas diretamente no prompt.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://code.claude.com\&sz=32)

Claude Code Docs



O Policy Engine deve deixar explícito quando uma política pode ser efetivamente imposta e quando existe apenas monitoramento.

### **10.5 Proteção de credenciais**

Credenciais de provedores jamais devem ser registradas no banco de dados como texto simples.

A proposta:

- Windows Credential Manager.
- macOS Keychain.
- Linux Secret Service, quando disponível.
- Tokens temporários em memória.
- Redação de segredos nos logs.
- Configurações TOML sem valores secretos.

Além disso, o Ultron deverá tratar saídas de agentes, conteúdo de arquivos, páginas da web e resultados de ferramentas como dados potencialmente não confiáveis.

Nenhum conteúdo recuperado da memória pode modificar políticas de segurança.

### **10.6 Segurança da aplicação Tauri**

As permissões do Tauri devem seguir o princípio de menor privilégio. A documentação oferece um sistema de capabilities por janela e WebView, mas essas capabilities não substituem as verificações de autorização implementadas pelo backend Rust.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://v2.tauri.app\&sz=32)

Tauri+1



# **11. User Experience — interface e experiência do usuário**

A interface precisa representar a complexidade do sistema sem obrigar o usuário a lidar com ela constantemente.

Eu dividiria a experiência em duas interfaces principais.

## **11.1 Dashboard**

[AriaOS Architecture - Governed AI with Context Kernel & Recovery | AriaOS](https://images.openai.com/static-rsc-4/pK8mXTUsSnCaQWTvgAdGuCDTgf4qifGO0DgClKsLvCdAlZtDg5FybvQdUbKYDH6kcv-CjO3DrHAgmQAlNe3rNiWJoe5blxYPRE6aZnpBxS18YrPxI9IQ5ncMeoKWt7-L1V33e4YcKsHKuJgdZ8qXEkCO4Npi24-woxWppD4XKME?purpose=inline)

[ariaos.dev](https://ariaos.dev/architecture?utm_source=chatgpt.com)

Estrutura de navegação:

| Área      | Conteúdo                       |
| --------- | ------------------------------ |
| Overview  | Estado geral do Ultron         |
| Chat      | Conversação principal          |
| Agents    | Provedores e sessões           |
| Projects  | Projetos e contextos           |
| Memory    | Memória e conhecimento         |
| Tasks     | Tarefas e planos               |
| Activity  | Histórico de ações             |
| Approvals | Aprovações pendentes           |
| Desktop   | Estado e controle do PC        |
| Providers | Configuração de LLMs e agentes |
| Settings  | Configurações globais          |

### **11.2 Floating Companion**

[VYRO - AI Desktop Companion for Windows](https://images.openai.com/static-rsc-4/OIWpYbmLEZIKoDYLT7vnGazk8VaWOLKps2VFGC6x_dpoHzjlSNA2oZ2jKvWSSwzffXDK4MBAMukIOvNbDt-sw_Y0u4HgjsLCFqybJzDlprIuKxSrOn_x15w8eKms5KjJNZq-dNnUQltXz4x-cIwzQzF8siAVUwdihpN9FJ3hCpY?purpose=inline)

[vyrodesk.com](https://vyrodesk.com/?utm_source=chatgpt.com)

Uma janela pequena, independente do dashboard.

Funcionalidades:

- Sempre disponível na área de trabalho.
- Atalho global configurável.
- Chat compacto.
- Indicador de atividade dos agentes.
- Notificações.
- Aprovações rápidas.
- Captura de tela sob solicitação.
- Acesso ao contexto da janela ativa.

O usuário poderá conversar com o Ultron sem precisar sair do VS Code, do terminal ou de qualquer outra aplicação.

### **11.3 Monitor de agentes**

[Claude Code Agent Monitor - real-time dashboard for Claude Code](https://images.openai.com/static-rsc-4/FE81etGmwgbEayvnbERGPiVt7CbMOnHwIdEusrFy87DotU7YJ6OEglc8UTHMXsR54YrF2StynSC-lrIekRngAtWpwRSH6PI6rRgmD2wqw-WMapsqf1M4j7DcMPdXsjRoZEZHvEMf6qpgIbKnZWkDOxnHcLiU-zDHTWAxADXyAqI?purpose=inline)

[hoangsonww.github.io](https://hoangsonww.github.io/Claude-Code-Agent-Monitor/?utm_source=chatgpt.com)

Essa será uma das telas mais importantes.

Ela mostrará:

- Agentes conectados.
- Sessões gerenciadas.
- Sessões observadas.
- Projeto em execução.
- Tempo da sessão.
- Estado atual.
- Última atividade.
- Ferramentas utilizadas.
- Erros identificados.
- Aprovações pendentes.

Eu também acrescentaria uma timeline unificada para visualizar atividades de múltiplos agentes.

### **11.4 Chat inteligente**

O chat será a interface principal de comando.

Mas precisará apresentar visualmente quando uma operação estiver sendo realizada por:

- Ultron Native.
- Claude Code.
- Kiro.
- OpenCode.
- Outro provedor configurado.

O usuário também poderá selecionar um provedor específico ou deixar o Ultron decidir, conforme uma política configurada.

## **11.5 Interface de voz**

O usuário poderá falar com o Ultron e ouvir as respostas com uma voz personalizada.

A voz é uma modalidade de entrada e saída do chat, não um módulo de inteligência: o texto transcrito entra no mesmo fluxo do Orchestrator que uma mensagem digitada.

### **Fluxo**

```
MICROPHONE (push-to-talk)
      |
      v
AUDIO CAPTURE (cpal)
      |
      v
VAD (detecção de fala)
      |
      v
STT PROVIDER
      |
      v
TRANSCRIPT (revisável antes do envio, opcional)
      |
      v
ORCHESTRATOR
      |
      v
RESPONSE TEXT
      |
      v
TTS PROVIDER (voice profile)
      |
      v
AUDIO PLAYBACK (rodio)
```

### **Entrada — Speech-to-Text**

- Ativação por atalho global (push-to-talk) no dashboard e no Floating Companion.
- Escuta contínua desativada por padrão. Wake word fica como extensão futura.
- Provider padrão local: whisper.cpp via crate `whisper-rs`, com suporte a português e aceleração por GPU quando disponível.
- Providers por API (OpenAI-compatible) como alternativa opt-in.
- Modelo carregado sob demanda e descarregado após período ocioso, para manter o consumo de RAM baixo.
- Transcrição parcial exibida no chat enquanto o usuário fala.
- Áudio bruto não é persistido por padrão; apenas a transcrição é salva em `messages`.

### **Saída — Text-to-Speech com voz personalizada**

A voz do Ultron será criada pelo usuário na ferramenta de voz instalada localmente (Voice Studio), salva e registrada no Ultron como um **voice profile**.

O Ultron não treina nem gera vozes. Ele apenas invoca o motor configurado com o perfil escolhido, quando o usuário quiser.

Contrato:

```
#[async_trait]
pub trait TtsProvider: Send + Sync {
    async fn capabilities(&self) -> ProviderResult<TtsCapabilities>;

    async fn list_voices(&self) -> ProviderResult<Vec<VoiceProfile>>;

    async fn synthesize(
        &self,
        text: &str,
        voice_id: &str,
    ) -> ProviderResult<AudioStream>;

    async fn cancel(&self) -> ProviderResult<()>;
}
```

Adaptadores previstos:

| Adaptador    | Integração                                                             |
| ------------ | ---------------------------------------------------------------------- |
| `local_cli`  | Executa o motor local por linha de comando com template de argumentos  |
| `local_http` | Chama um endpoint HTTP local exposto pela ferramenta de voz            |
| `voice_file` | Usa um modelo de voz salvo em disco com um runtime compatível          |
| `cloud_api`  | Provedor externo, opt-in                                               |

O adaptador definitivo será escolhido na Fase 0, conforme a interface que o Voice Studio expõe.

Funcionalidades:

- Múltiplos voice profiles, com seleção por contexto (ex.: voz do Ultron para respostas curtas, voz neutra para leituras longas).
- Síntese por sentença, iniciando a reprodução antes de a resposta completa terminar.
- Interrupção imediata ao falar ou pressionar o atalho (barge-in).
- Modos de saída: somente texto, voz sob demanda e voz automática.
- Código, tabelas e respostas longas não são lidos integralmente; o Ultron lê um resumo.

### **Segurança da voz**

- Um comando por voz tem o mesmo nível de autorização de uma mensagem digitada. Operações L2 continuam exigindo aprovação explícita na interface, nunca por voz.
- O microfone só é aberto por ação do usuário, com indicador visual permanente durante a captura.
- Voice profiles são assets locais do usuário e não são distribuídos com o projeto open source.

# **12. Event System — comunicação e rastreabilidade**

O Core será orientado a eventos.

Eu criaria eventos tipados, com identificadores e timestamps.

### **Eventos centrais**

```
system.started
system.stopped

provider.registered
provider.connected
provider.disconnected
provider.error

session.created
session.started
session.updated
session.completed
session.failed

agent.tool_started
agent.tool_completed
agent.tool_denied

task.created
task.planned
task.approved
task.started
task.completed
task.failed

approval.requested
approval.approved
approval.denied
approval.expired

memory.created
memory.updated
memory.retrieved
memory.consolidated

desktop.screen_captured
desktop.action_requested
desktop.action_executed

voice.capture_started
voice.transcribed
voice.speech_started
voice.speech_interrupted

security.policy_violation
security.permission_denied
```

Eventos podem conter:

```
pub struct UltronEvent<T> {
    pub event_id: Uuid,
    pub event_type: String,
    pub timestamp: DateTime<Utc>,
    pub correlation_id: Uuid,
    pub causation_id: Option<Uuid>,
    pub source: EventSource,
    pub payload: T,
}
```

O `correlation_id` permite acompanhar uma tarefa inteira através de vários módulos e provedores.

### **Regras do Event System**

- Eventos não devem depender da interface React.
- Eventos importantes devem ser persistidos.
- Falhas de consumidores não podem interromper indiscriminadamente o Core.
- Eventos duplicados precisam ser tratados.
- Consumidores devem ser desacoplados.
- Operações críticas devem ter estados persistentes.
- O sistema deve recuperar tarefas interrompidas.

A UI receberá atualizações por eventos Tauri, enquanto o banco armazenará os registros que precisam sobreviver ao encerramento da aplicação.

# **13. Configuração geral do Ultron**

Eu criaria um sistema de configuração central por arquivo TOML, com configurações adicionais mantidas no banco de dados.

Exemplo conceitual:

```
[application]
name = "Ultron-Requests"
version = "0.1.0"
autostart = false
tray_enabled = true

[core]
max_concurrent_tasks = 3
event_history = true

[providers]
default_mode = "native"
automatic_selection = false

[providers.llm]
default = "anthropic"
fallback = "ollama"

[providers.agents]
default = "claude-code"

[memory]
enabled = true
operational_backend = "sqlite"
search = "fts5"

[memory.vault]
enabled = false
path = "~/Ultron-Vault"
watch = true
graphify_import = true

[desktop]
computer_use_enabled = false
screen_capture_enabled = true

[voice]
input_enabled = false
push_to_talk_shortcut = "Ctrl+Space"
stt_provider = "whisper-local"
stt_model = "configured-model"
stt_language = "pt"
output_mode = "on_demand"
tts_provider = "local_cli"
voice_profile = "ultron"

[security]
default_policy = "assisted"
deny_unlisted_actions = true
approval_expiration_seconds = 300

[agents.claude_code]
enabled = true
integration = "official_cli"

[agents.kiro]
enabled = false
integration = "acp"
```

Esse arquivo é uma configuração-base ilustrativa. Os campos definitivos deverão ser versionados com schema e validação.

Não permitiria que uma alteração no arquivo de configuração contornasse políticas globais de segurança.

# **14. Especificações oficiais do projeto — SPEC Architecture**

Agora precisamos transformar as ideias em documentos de engenharia independentes.

Minha sugestão é manter uma pasta `/specs` no repositório.

**Estrutura de documentação**

Proposta-base

```
specs/
│
├── 00-product/
│   ├── PRODUCT_VISION.md
│   ├── PRODUCT_REQUIREMENTS.md
│   └── GLOSSARY.md
│
├── 01-architecture/
│   ├── SYSTEM_ARCHITECTURE.md
│   ├── MODULE_BOUNDARIES.md
│   ├── EVENT_SYSTEM.md
│   └── DATA_FLOW.md
│
├── 02-core/
│   ├── APPLICATION_CORE.md
│   ├── ORCHESTRATOR.md
│   └── SESSION_MANAGER.md
│
├── 03-providers/
│   ├── PROVIDER_SYSTEM.md
│   ├── LLM_PROVIDERS.md
│   ├── AGENT_PROVIDERS.md
│   ├── CLAUDE_CODE.md
│   ├── KIRO_ACP.md
│   └── OPENCODE.md
│
├── 04-memory/
│   ├── MEMORY_ENGINE.md
│   ├── SQLITE_STORAGE.md
│   ├── VAULT_INDEX.md
│   ├── OBSIDIAN_CONNECTOR.md
│   ├── KNOWLEDGE_GRAPH.md
│   └── MEMORY_LIFECYCLE.md
│
├── 05-integration/
│   ├── MCP_SERVER.md
│   ├── ACP_CLIENT.md
│   └── AGENT_HOOKS.md
│
├── 06-desktop/
│   ├── COMPUTER_USE.md
│   ├── WINDOW_MANAGER.md
│   └── FILESYSTEM.md
│
├── 07-security/
│   ├── SECURITY_MODEL.md
│   ├── PERMISSION_MANIFEST.md
│   ├── APPROVAL_FLOW.md
│   └── THREAT_MODEL.md
│
├── 08-interface/
│   ├── DASHBOARD.md
│   ├── CHAT.md
│   ├── COMPANION.md
│   ├── VOICE.md
│   └── AGENT_MONITOR.md
│
├── 09-quality/
│   ├── TEST_STRATEGY.md
│   ├── PERFORMANCE.md
│   └── ACCEPTANCE_CRITERIA.md
│
└── 10-roadmap/
    ├── IMPLEMENTATION_PHASES.md
    └── FUTURE_FEATURES.md
```

### **14.1 O que cada SPEC precisa conter**

Nenhuma SPEC deve ser apenas uma descrição conceitual.

Todas devem ter uma estrutura consistente:

| Seção               | Conteúdo                         |
| ------------------- | -------------------------------- |
| Purpose             | Objetivo                         |
| Scope               | Escopo                           |
| Non-goals           | O que não será implementado      |
| Responsibilities    | Responsabilidades                |
| Architecture        | Estrutura técnica                |
| Interfaces          | Contratos e APIs                 |
| Data Models         | Entidades e estruturas           |
| Workflows           | Fluxos de execução               |
| Security            | Requisitos de segurança          |
| Failure Handling    | Tratamento de falhas             |
| Testing             | Estratégia de testes             |
| Acceptance Criteria | Critérios objetivos de conclusão |
| Dependencies        | Dependências externas            |
| Future Extensions   | Possibilidades futuras           |

### **14.2 Contrato de versionamento**

Cada SPEC deve possuir:

```
spec_id: ULTRON-MEMORY-001
title: Memory Engine
version: 1.0.0
status: draft
created_at: 2026-11-21
updated_at: 2026-11-21
dependencies:
  - ULTRON-CORE-001
  - ULTRON-STORAGE-001
```

Eu utilizaria estados:

- `draft`
- `review`
- `approved`
- `implemented`
- `deprecated`

Uma mudança que altere contratos entre módulos deverá atualizar as specs dependentes.

# **15. Requisitos funcionais e não funcionais**

Precisamos estabelecer critérios para que o projeto não cresça sem uma definição clara de quando está pronto.

## **15.1 Requisitos funcionais**

Organizaria os requisitos por subsistema.

| ID     | Requisito                        | Prioridade |
| ------ | -------------------------------- | ---------- |
| FR-001 | Conversação com LLMs             | P0         |
| FR-002 | Registro de múltiplos provedores | P0         |
| FR-003 | Gerenciamento de sessões         | P0         |
| FR-004 | Integração inicial Claude Code   | P0         |
| FR-005 | Memória operacional SQLite       | P0         |
| FR-006 | Recuperação de sessões           | P0         |
| FR-007 | Planos de execução               | P1         |
| FR-008 | Aprovação de operações           | P1         |
| FR-009 | Indexação do vault (FTS5)        | P1         |
| FR-010 | Navegação por grafo de links     | P1         |
| FR-011 | Servidor MCP                     | P1         |
| FR-012 | Observação via hooks             | P1         |
| FR-013 | Monitor de agentes               | P1         |
| FR-014 | Obsidian Connector               | P1         |
| FR-015 | Integração Kiro via ACP          | P2         |
| FR-016 | Computer Use                     | P2         |
| FR-017 | Floating Companion               | P2         |
| FR-018 | Coordenação multiagente          | P2         |
| FR-019 | Memória procedural               | P3         |
| FR-020 | Autonomia avançada               | P3         |
| FR-021 | Entrada por voz (STT)            | P2         |
| FR-022 | Saída por voz personalizada (TTS)| P2         |

Legenda:

- P0: fundação indispensável.
- P1: primeira versão funcional completa.
- P2: expansão de capacidades.
- P3: funcionalidades avançadas.

## **15.2 Requisitos não funcionais**

| ID      | Requisito       | Critério                                                   |
| ------- | --------------- | ---------------------------------------------------------- |
| NFR-001 | Segurança       | Negação por padrão para operações não autorizadas          |
| NFR-002 | Persistência    | Sessões e estados recuperáveis após reinicialização        |
| NFR-003 | Modularidade    | Provedores substituíveis sem alterar o Core                |
| NFR-004 | Observabilidade | Eventos correlacionáveis e logs estruturados               |
| NFR-005 | Privacidade     | Armazenamento local por padrão                             |
| NFR-006 | Resiliência     | Falha de um provedor não derruba todo o sistema            |
| NFR-007 | Portabilidade   | Abstração das operações específicas do sistema operacional |
| NFR-008 | Performance     | Operações locais não devem bloquear a interface            |
| NFR-009 | Extensibilidade | Novos adaptadores não exigem alterações no Orchestrator    |
| NFR-010 | Integridade     | Migrações, backups e recuperação consistentes              |
| NFR-011 | Auditabilidade  | Registro de operações relevantes e autorizações            |
| NFR-012 | Compatibilidade | Capacidades dos agentes negociadas em tempo de execução    |

### **Critérios mínimos de aceitação do MVP**

O primeiro MVP só será considerado funcional quando conseguir:

1. Inicializar sem depender de um provedor externo.
2. Criar e recuperar uma sessão.
3. Conversar com pelo menos um provedor de LLM via API.
4. Utilizar Claude Code por uma integração oficialmente suportada.
5. Registrar eventos no SQLite.
6. Recuperar contexto persistente de um projeto.
7. Aplicar uma política de autorização antes de uma operação controlada.
8. Exibir sessões, eventos e estado na interface.
9. Recuperar o estado após encerramento inesperado.
10. Funcionar sem o vault habilitado.

Os demais sistemas de memória serão extensões, não pré-requisitos para iniciar a aplicação.

# **16. Storage Profiles — opções de armazenamento**

O usuário precisa conseguir escolher como deseja utilizar a memória.

O vault não será obrigatório.

**Perfil 1 — Local Core**

Essencial

SQLite

Ativo

Armazenamento estruturado, histórico e busca textual sobre os registros de memória.

**Perfil 2 — Knowledge Vault**

Recomendado

SQLite

Ativo

Vault (Obsidian)

Ativo

Memória estruturada, notas Markdown indexadas (FTS5) e grafo de links navegável pelos agentes.

**Minha recomendação é o Perfil 2, com o vault desacoplado do Core.**

Isso permite ao usuário começar somente com SQLite e habilitar o vault posteriormente.

Uma regra de integridade: o SQLite do Ultron é a fonte de verdade operacional; o vault é a fonte de verdade do conhecimento; o índice FTS5 e o grafo no SQLite são derivados do vault e reconstruíveis.

# **17. Roadmap completo de implementação**

Não tentaria implementar todos os módulos simultaneamente. O ideal é desenvolver em fases, sempre entregando uma parte utilizável.

## **Fases de desenvolvimento**

1. **Fase 0 — Architecture Validation**

   Preparação
   - Validar integração Claude Code.
   - Provar comunicação com ACP do Kiro.
   - Validar watcher e indexação FTS5 do vault.
   - Verificar cobertura de `computer-use-rs`.
   - Validar STT em PT-BR e a integração com o Voice Studio.
   - Definir contratos dos providers.
   - Fechar threat model e permissões.

   Entrega: spikes técnicos e decisões arquiteturais documentadas.
2. **Fase 1 — Core Foundation**
   - Workspace Rust.
   - Tauri v2 + React.
   - Application Core.
   - Event Bus.
   - SQLite.
   - Session Manager.
   - Logging e testes.

   Entrega: aplicação funcional com persistência.
3. **Fase 2 — Intelligence Engine**
   - LLM Provider Registry.
   - Integração Anthropic API.
   - Integração OpenAI API.
   - Ollama.
   - Streaming.
   - Tool calling.
   - Orchestrator básico.

   Entrega: Ultron conversacional com raciocínio próprio.
4. **Fase 3 — Claude Code Provider**
   - Agent Provider interface.
   - Gerenciamento de processo.
   - Sessões programáticas.
   - Saídas estruturadas.
   - Streaming.
   - Cancelamento.
   - Recuperação de sessão.
   - Integração com contexto.

   Entrega: Ultron utilizando Claude Code como agente executor e provedor.
5. **Fase 4 — Memory Engine**
   - Memory Manager.
   - Memória de trabalho.
   - Memória episódica.
   - SQLite repositories.
   - Indexação do vault (watcher + FTS5).
   - Grafo de links.
   - Busca textual + navegação por grafo.
   - Recuperação contextual.

   Entrega: memória persistente e navegável.
6. **Fase 5 — Agent Ecosystem**
   - Observação de processos.
   - Hooks do Claude Code.
   - Monitor de sessões.
   - Eventos tipados.
   - MCP Server.
   - Comunicação bidirecional.

   Entrega: Ultron supervisionando agentes externos.
7. **Fase 6 — Knowledge Integration**
   - Obsidian Connector.
   - Propriedade por pasta e fluxo de Inbox.
   - Importação do graphify.
   - Hook de navegação nas sessões do Claude Code.
   - Consolidação de conhecimento.

   Entrega: integração com um cofre de conhecimento editável.
8. **Fase 7 — Desktop Operator**
   - computer-use-rs.
   - Captura de tela.
   - Mouse e teclado.
   - Gerenciamento de janelas.
   - File operations.
   - Policy Engine.
   - Human-in-the-loop.

   Entrega: controle real do sistema operacional.
9. **Fase 8 — Voice Interface**
   - Captura de áudio e push-to-talk global.
   - VAD.
   - STT local (whisper.cpp).
   - Integração da transcrição com o chat.
   - TtsProvider e voice profiles.
   - Adaptador do Voice Studio.
   - Reprodução por sentença e interrupção.

   Entrega: conversa por voz com a voz personalizada do Ultron.
10. **Fase 9 — Kiro Provider**
    - Cliente ACP.
    - Negociação de capacidades.
    - Sessões e streaming.
    - Tratamento de permissões.
    - Integração com Memory Engine.
    - Verificação das condições oficiais de utilização.

    Entrega: Kiro integrado como provedor de agente.
11. **Fase 10 — Advanced Intelligence**
     - Multi-agent orchestration.
     - Memória procedural.
     - Consolidação automática.
     - Delegação.
     - Planejamento avançado.
     - Floating Companion.

     Entrega: plataforma integrada de inteligência pessoal.

A ordem não é aleatória. Por exemplo, desenvolver a interface de monitoramento antes de existir um modelo consistente de eventos tende a gerar retrabalho. Da mesma forma, implementar memória sem uma identidade clara de sessões e projetos resulta em registros pouco úteis.

# **18. Organização do repositório**

Uma estrutura que considero adequada para começar:

```
ultron-requests/
│
├── apps/
│   └── desktop/
│       ├── src/
│       │   ├── components/
│       │   ├── features/
│       │   ├── stores/
│       │   └── routes/
│       └── src-tauri/
│
├── crates/
│   ├── ultron-core/
│   ├── ultron-orchestrator/
│   ├── ultron-events/
│   ├── ultron-providers/
│   ├── ultron-memory/
│   ├── ultron-storage/
│   ├── ultron-knowledge/
│   ├── ultron-desktop/
│   ├── ultron-voice/
│   ├── ultron-security/
│   ├── ultron-mcp/
│   └── ultron-audit/
│
├── adapters/
│   ├── claude-code/
│   ├── kiro-acp/
│   ├── opencode/
│   ├── llm-anthropic/
│   ├── llm-openai/
│   ├── llm-ollama/
│   ├── vault/
│   ├── stt-whisper/
│   ├── tts-local/
│   └── computer-use/
│
├── resources/
│   ├── schemas/
│   ├── defaults/
│   └── migrations/
│
├── specs/
│
├── tests/
│   ├── integration/
│   ├── contracts/
│   ├── security/
│   └── e2e/
│
├── Cargo.toml
└── README.md
```

Os adaptadores podem começar como módulos dentro dos crates. Eu não criaria um processo separado para cada um automaticamente. Processos independentes serão utilizados quando existir uma razão técnica, como isolamento, compatibilidade de SDK ou execução de serviços externos.

O Core deverá continuar independente do Tauri. Isso deixa aberta a possibilidade de futuramente executar o Ultron como serviço local, sem interface gráfica.

# **19. Estratégia de testes e qualidade**

Não quero que o projeto tenha apenas testes de funções isoladas. Precisamos testar principalmente a comunicação entre os módulos.

### **Testes por categoria**

| Categoria         | O que validar                           |
| ----------------- | --------------------------------------- |
| Unitários         | Regras e operações individuais          |
| Contract tests    | Compatibilidade dos providers           |
| Integration tests | SQLite, vault, MCP e processos          |
| Security tests    | Permissões, caminhos e autorização      |
| Recovery tests    | Reinicialização e sessões interrompidas |
| E2E               | Fluxos completos da aplicação           |
| Compatibility     | Diferentes versões dos agentes          |

### **Cenários críticos**

1. Claude Code encerra inesperadamente durante uma tarefa.
2. A pasta do vault fica inacessível enquanto uma conversa está ativa.
3. Uma chave API é inválida.
4. Um agente solicita uma operação não autorizada.
5. O usuário fecha o dashboard durante uma execução.
6. Uma sessão é retomada após reinicialização.
7. Duas sessões tentam acessar o mesmo contexto.
8. Uma nota é alterada externamente pelo Obsidian durante a indexação.
9. Um provedor deixa de oferecer uma capacidade anteriormente disponível.
10. Um agente retorna conteúdo malicioso ou instruções que tentam alterar as políticas.
11. Um áudio reproduzido por outra fonte tenta disparar um comando por voz.

O sistema precisa falhar de maneira controlada. Por exemplo, a indisponibilidade do vault não deve impedir a recuperação das sessões no SQLite.

Também exigiria testes específicos de concorrência e integridade para o SQLite: modo WAL, um único escritor (task dedicada no Core) e reconstrução completa do índice do vault a partir dos arquivos.

# **20. Decisões arquiteturais que considero consolidadas**

Estas seriam minhas decisões recomendadas para a primeira versão da especificação.

| Decisão                 | Escolha                                  |
| ----------------------- | ---------------------------------------- |
| Produto                 | Agente pessoal e supervisor de desktop   |
| Linguagem principal     | Rust                                     |
| Desktop                 | Tauri v2                                 |
| Frontend                | React + TypeScript                       |
| Runtime assíncrono      | Tokio                                    |
| Arquitetura             | Modular + Event-driven                   |
| Orquestração            | Core próprio                             |
| LLMs                    | APIs e modelos locais                    |
| Agentes externos        | Agent Provider System                    |
| Claude Code             | Prioridade de integração                 |
| Kiro                    | Integração futura via ACP                |
| OpenCode                | Provider adicional                       |
| Memória operacional     | SQLite                                   |
| Busca                   | FTS5 + grafo de links                    |
| Conhecimento            | Vault Markdown (Obsidian)                |
| Embeddings              | Fora do MVP (sqlite-vec futuro)          |
| Comunicação com agentes | MCP + ACP + Hooks + SDK                  |
| Desktop automation      | computer-use-rs                          |
| Voz                     | whisper.cpp (STT) + TTS local plugável   |
| Segurança               | Policy Engine determinístico             |
| Interface               | Dashboard + Floating Companion           |
| Persistência            | Local-first                              |
| Testes                  | Unitários + integração + contratos + E2E |

### **Cinco princípios que não devem ser quebrados**

**1. Nenhum provedor deve ser obrigatório.**

O Ultron deve continuar funcional mesmo que Claude Code, Kiro, OpenCode ou um provedor de LLM esteja indisponível.

**2. Cada dado tem uma única fonte de verdade.**

O SQLite é a fonte de verdade operacional; o vault é a fonte de verdade do conhecimento. Índices são derivados e reconstruíveis.

**3. A interface não deve controlar diretamente o sistema operacional.**

Todo acesso passa pelo Core Rust e suas políticas.

**4. O LLM não é o responsável pela própria autorização.**

A decisão de permitir ou bloquear uma operação pertence ao Policy Engine.

**5. O Ultron deve funcionar tanto como agente quanto como supervisor.**

Ele pode trabalhar independentemente e também acompanhar outros agentes em execução.

# **21. Pontos que precisam de validação técnica antes da implementação**

Não considero estas decisões impeditivas para a arquitetura, mas devem virar experimentos específicos na Fase 0.

| Ponto        | O que precisa ser validado                                                    |
| ------------ | ----------------------------------------------------------------------------- |
| Claude Code  | Modalidade oficial de execução e autenticação no aplicativo                   |
| Kiro         | Integração ACP como aplicação cliente e condições de utilização da assinatura |
| Vault        | Watcher e indexação incremental em vaults grandes                             |
| Computer Use | Cobertura real de captura, acessibilidade e input no Windows                  |
| Voz          | Latência de STT/TTS em PT-BR e interface exposta pelo Voice Studio            |
| SQLite       | Estratégia de concorrência, migrações e recuperação                           |
| Obsidian     | Fluxo de Inbox e propriedade por pasta                                        |
| Tauri        | Gerenciamento de processos e permissões por plataforma                        |
| MCP          | Controle de acesso e isolamento contextual por projeto                        |

Duas questões merecem atenção especial:

- A Anthropic diferencia o uso do Agent SDK e a distribuição do binário oficial Claude Code em produtos. A primeira deve utilizar autenticação API apropriada; a segunda possui condições específicas para hospedagem e autenticação nativa dos usuários. Não devemos implementar um mecanismo próprio de reaproveitamento de credenciais.&#x20;

  [image](https://www.google.com/s2/favicons?domain=https://code.claude.com\&sz=32)

  Claude Code Docs+1

- A Kiro documenta ACP para aplicações e integrações personalizadas, mas também restringe harnesses de terceiros que intermedeiem solicitações fora de suas interfaces nativas. A integração futura deve respeitar rigorosamente esse limite.&#x20;

  [image](https://www.google.com/s2/favicons?domain=https://kiro.dev\&sz=32)

  Kiro+1



# **22. Minha recomendação: começar por uma prova vertical completa**

Apesar de todo esse planejamento, não começaria desenvolvendo vinte módulos em paralelo.

Eu construiria primeiro uma experiência pequena, mas que já represente a arquitetura definitiva:

## **Ultron-Requests · Primeiro MVP**

Objetivo da primeira entrega

1. **Abrir a aplicação**

   Tauri + React + Core Rust.
2. **Configurar um provedor**

   Anthropic API e Claude Code.
3. **Conversar com o Ultron**

   Chat com streaming e sessões persistentes.
4. **Delegar uma tarefa**

   Ultron solicita ao Claude Code a análise de um projeto.
5. **Consultar a memória**

   Recupera informações do projeto via SQLite (FTS5) e vault.
6. **Monitorar o agente**

   Apresenta eventos, arquivos acessados e resultados disponíveis.
7. **Consolidar conhecimento**

   Registra uma decisão importante com origem e proveniência.
8. **Retomar a sessão**

   Reiniciar o aplicativo sem perder o histórico operacional.

**Resultado esperado**

Uma aplicação desktop que conversa, delega tarefas a um agente externo, recupera memória e monitora o trabalho em uma experiência unificada.

O Kiro ficará previsto no contrato de providers desde o primeiro dia, mas será implementado em sua fase própria, utilizando ACP e as condições oficiais de integração.

## **23. Referências técnicas oficiais**

Estas são as principais referências que devem acompanhar as specs:

| Tecnologia         | Documentação                                                                                              |
| ------------------ | --------------------------------------------------------------------------------------------------------- |
| Claude Agent SDK   | [Agent SDK](https://code.claude.com/docs/en/agent-sdk/overview?utm_source=chatgpt.com)                    |
| Claude Code Hooks  | [Hooks](https://code.claude.com/docs/en/hooks?utm_source=chatgpt.com)                                     |
| Claude Code Legal  | [Legal and Compliance](https://code.claude.com/docs/en/legal-and-compliance?utm_source=chatgpt.com)       |
| Kiro ACP           | [ACP Integrations](https://kiro.dev/docs/acp/?utm_source=chatgpt.com)                                     |
| Kiro Headless      | [Headless Mode](https://kiro.dev/docs/cli/headless/?utm_source=chatgpt.com)                               |
| Kiro FAQ           | [Frequently Asked Questions](https://kiro.dev/faq/?utm_source=chatgpt.com)                                |
| MCP                | [Protocol Specification](https://modelcontextprotocol.io/specification/2026-07-28?utm_source=chatgpt.com) |
| SQLite FTS5        | [FTS5](https://www.sqlite.org/fts5.html)                                                                  |
| graphify           | [graphify](https://github.com/safishamsi/graphify)                                                        |
| whisper.cpp        | [whisper.cpp](https://github.com/ggml-org/whisper.cpp)                                                    |
| Tauri              | [Tauri v2](https://v2.tauri.app/?utm_source=chatgpt.com)                                                  |

# **24. A direção que eu seguiria**

O Ultron-Requests terá três características que considero essenciais:

**Independência de inteligência:** pode usar um LLM via API, um modelo local ou um runtime de agente como Claude Code e Kiro, sem acoplar seu núcleo a nenhum deles.

**Memória persistente e contextual:** utiliza SQLite para gerenciar seu estado e indexar o conhecimento, e um vault Markdown (Obsidian) como camada humana de edição, organização e navegação pelos agentes.

**Capacidade operacional:** consegue observar e operar o computador, acompanhar sessões de agentes e executar suas próprias tarefas sob políticas de segurança.

O mais importante é não começar pelo visual nem pelo mouse. A fundação precisa ser o Core, os contratos e o sistema de eventos. Isso permitirá adicionar capacidades sem precisar reconstruir a aplicação a cada nova integração.

## **Próximo documento de engenharia**

**SPEC-00 — Product Vision & System Architecture**

Deve consolidar a visão, os princípios, os modos de operação, os limites do sistema, os módulos, os contratos entre camadas e as decisões arquiteturais deste plano.

Em seguida, a SPEC-01 deve detalhar o Application Core e o Event System, antes de começar a implementação.

Ordem recomendada

Minha recomendação é tratar este documento como o **Plano Diretor v1 do Ultron-Requests**. Depois, cada subsistema terá sua própria SPEC detalhada, com contratos verificáveis e critérios de aceitação, para que Claude Code e Kiro possam trabalhar no desenvolvimento sem precisar interpretar decisões arquiteturais espalhadas por conversas.
