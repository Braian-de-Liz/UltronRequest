# 00. Visão geral

## O que é

UltronRequest é uma camada pessoal de IA para desktop (Rust + Tauri v2, interface
React 19 + TypeScript + Three.js). O Ultron é **o agente**. Claude Code,
Antigravity e Kiro são "cérebros" externos intercambiáveis, e o **motor Nativo**
chama diretamente uma API de LLM. Qualquer ação de qualquer cérebro passa pelo
Policy Engine do Ultron, que audita e, quando necessário, pede aprovação no modal
da interface.

O que o app faz hoje, em uma lista:

- Conversa com um dos quatro cérebros, com streaming, histórico persistido no
  SQLite e retomada de sessão após reiniciar.
- Opera o computador (Windows nativo): lista, foca, move e fecha janelas, clica
  por nome de elemento ou coordenada, digita, pressiona atalhos, tira screenshots,
  abre programas, controla volume, brilho, área de transferência, Lixeira e energia.
- Lê, busca e escreve arquivos na pasta pessoal e nas pastas extras liberadas,
  com cópia para desfazer.
- Mantém memória de longo prazo em um vault Markdown (próprio ou o seu do Obsidian),
  com busca FTS5, grafo de links e resumos automáticos de conversas.
- Agenda lembretes e tarefas, inclusive recorrentes, com notificação do sistema.
- Grava e repete procedimentos (sequências de ações).
- Fala e ouve: transcrição local com whisper.cpp, voz do sistema ou Piper, conversa
  contínua, palavra de ativação "Ultron" e atalho global.
- Conecta servidores MCP externos (GitHub, Gmail etc.) valendo para todos os cérebros.
- Mostra tudo numa interface 3D (núcleo de partículas, grafo de conhecimento,
  linha do tempo do dia, auditoria da política).

## Mapa do repositório

```
UltronRequest/
├── Cargo.toml                workspace (edição 2024, resolver 3, unsafe proibido)
├── crates/
│   ├── ultron-events         UltronEvent + EventBus
│   ├── ultron-storage        SQLite WAL, escritor único, migrações
│   ├── ultron-core           Sessões, ChatService, NativeEngine, portas
│   ├── ultron-providers      AgentProvider/LlmProvider, Claude Code, ACP, HTTP+SSE
│   ├── ultron-security       PolicyEngine, aprovações, caminhos, auditoria, ultron-hook
│   ├── ultron-mcp            Servidor MCP (stdio e loopback HTTP) e McpClient
│   ├── ultron-memory         Índice do vault (FTS5), grafo, escritor com propriedade
│   ├── ultron-desktop        OsOperator, SystemControl, browser local, procedimentos
│   ├── ultron-win            Chamadas nativas do Windows (único crate com unsafe)
│   ├── ultron-voice          Contratos de voz (PTT, VAD, STT, TTS, perfis)
│   ├── ultron-app            Cola tudo: UltronApp, ferramentas, gateway, config, ponte
│   └── ultron-testkit        Fakes, fake-claude, fake-acp, fake-mcp
├── apps/desktop              Interface React + Tauri (src-tauri)
├── resources/migrations      SQL versionado (0001, 0002)
├── resources/voice           Script de TTS do Voice Studio (ultron-speak.py)
├── docs/                     Esta documentação (+ cli-anything.md)
├── Specs-plan.md, TDD.md     Plano Diretor e estratégia de testes (intenção)
└── graphify-out/             Grafo antigo (defasado)
```

Dependências entre crates (de baixo para cima):
`events` → `storage` → `core` (também usa `providers` e `security`) → `app`.
`app` usa ainda `mcp`, `memory`, `desktop`, `win` (via `desktop`) e `voice`.
`ultron-core` não depende de Tauri nem de rede, mas depende dos contratos de
`ultron-providers` (o comentário de `ultron-core/src/lib.rs` diz o contrário; ver
`09-ESTADO-REAL.md`).

## Fluxo de um turno

```mermaid
sequenceDiagram
  participant UI as Interface
  participant CMD as commands::invoke
  participant APP as UltronApp::send
  participant BR as Cérebro (Claude/ACP/Nativo)
  participant POL as PolicyEngine + modal
  participant TL as Ferramenta
  UI->>CMD: send_message {sessionId, providerId, text}
  CMD->>APP: send()
  APP->>BR: mensagem (ChatService ou NativeEngine)
  BR-->>UI: agent.text_delta (eventos em streaming)
  BR->>POL: quer usar uma ferramenta
  POL-->>UI: approval.requested (se L2)
  UI->>POL: resolve_approval {approved}
  POL->>TL: executa só com Allow auditado
  TL-->>BR: resultado
  BR-->>APP: fim do turno
  APP-->>UI: message.created (resposta gravada)
```

Passos reais, por cérebro:

1. A interface chama o comando `send_message` (`ultron-app/src/commands.rs`), que
   chama `UltronApp::send` (`ultron-app/src/app.rs`).
2. **Nativo** (`provider_id == "native-engine"`): `NativeEngine::send_cancellable`
   (`ultron-core/src/native.rs`) faz o loop de LLM + ferramentas.
3. **Agentes externos**: `ChatService::send` (`ultron-core/src/chat.rs`) grava a
   mensagem, abre ou retoma a sessão no provedor e traduz os `AgentEvent` em eventos
   do Ultron. O turno fica registrado em `ActiveTurns` para o gateway MCP saber a
   qual conversa pertence cada chamada de ferramenta.
4. Toda ferramenta passa pelo `PolicyEngine`: no Nativo dentro de
   `evaluate_and_run_tool`; no Claude Code pelo hook `ultron-hook pretooluse`; nos
   agentes ACP por `AcpPolicy` (permissões) e `ToolGate` (ferramentas do Ultron via
   MCP). Detalhes em `02-PROVEDORES.md` e `03-SEGURANCA.md`.
5. A resposta é gravada em `messages` e o evento `message.created` faz a interface
   recarregar a conversa.

## Quatro cérebros

| `provider_id` | Como roda | Estado padrão |
| ------------- | --------- | ------------- |
| `claude-code` | Processo `claude -p` por turno, com hook e MCP do Ultron | Ligado se `claude` estiver no PATH e o `ultron-hook` for da versão certa |
| `antigravity-acp` | `agy acp` (ACP v1) | Ligado por padrão; indisponível se `agy` não existir |
| `kiro-acp` | `kiro-cli acp` (ACP v1) | **Desligado** por padrão; liga com `kiro.enabled` ou `ULTRON_KIRO_BIN` |
| `native-engine` | API HTTP (Anthropic ou OpenAI-compatível/Ollama) | Só com `ANTHROPIC_API_KEY` ou `ULTRON_NATIVE_API` |

A interface escolhe o primeiro disponível na ordem `claude-code`, `native-engine`,
`antigravity-acp`, `kiro-acp` (`PROVIDER_PREFERENCE` em
`apps/desktop/src/stores/useCoreStore.ts`).

## Princípios de projeto observados no código

- **Fail-closed**: sem regra, erro interno, prazo estourado ou auditoria que não
  grava resulta em negação (`ultron-security/src/engine.rs`).
- **O LLM não autoriza a si mesmo**: quem decide é o `PolicyEngine`, determinístico.
- **Conteúdo recebido é dado, não instrução**: descrições de ferramentas MCP e
  saídas de ferramentas nunca alteram política.
- **Local-first**: dados em SQLite e arquivos locais; a transcrição de voz é local.
- **Testes determinísticos e offline**: `ultron-testkit` oferece relógio manual,
  ids sequenciais e agentes/LLMs roteirizados.
- **`unsafe` só em `ultron-win`**, com `// SAFETY:` obrigatório (lint do clippy).
