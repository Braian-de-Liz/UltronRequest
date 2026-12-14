# 08. Configuração

Fonte: `crates/ultron-app/src/config.rs` (`AppConfig`, `apply_env`). O Ultron lê
`config.json` da **pasta de dados** e aplica as variáveis de ambiente **por cima**
(o ambiente vence o arquivo).

- Pasta de dados: no app Tauri, `app_data_dir()` (Windows: `%APPDATA%\dev.ultron.requests`);
  na ponte de desenvolvimento, `--data-dir` (padrão `.ultron-dev`).
- O arquivo e todos os blocos usam `#[serde(default, deny_unknown_fields)]`: **chave
  desconhecida invalida o arquivo inteiro** (erro `config.json inválido`). No app Tauri,
  `AppConfig::load(...)?` em `setup` propaga o erro, e o app não abre; confira a grafia.
- **Nenhum segredo vai para o arquivo.** A chave de API fica numa variável de ambiente; o
  arquivo guarda só o nome dela (`api_key_env`).
- Edições feitas pela interface (pastas, servidores MCP, motor de voz) gravam só o campo
  correspondente, preservando o resto do arquivo como você escreveu
  (`save_extra_folders`, `save_mcp_servers`, `save_voice_field`).
- Mudanças no `config.json` valem **ao reiniciar**, exceto as feitas pela interface
  (pastas, perfil, motor de voz), que valem na hora.

## 1. `config.json`

```json
{
  "project_name": "default",
  "project_root": "C:\\Users\\eu",
  "extra_folders": ["D:\\Projetos"],
  "profile": "assisted",
  "vault_root": "C:\\Users\\eu\\Obsidian\\Vault",
  "claude":      { "enabled": true, "executable": null, "hook_executable": null,
                   "mcp": true, "turn_timeout_secs": 600, "env": {} },
  "kiro":        { "enabled": false, "binary": null, "args": [] },
  "antigravity": { "enabled": true,  "binary": null, "args": [] },
  "native": {
    "api": "anthropic",
    "model": "claude-sonnet-5-5",
    "base_url": null,
    "api_key_env": "ANTHROPIC_API_KEY",
    "max_tokens": null
  },
  "voice": {
    "stt_command": ["whisper-cli", "-m", "ggml-small.bin", "-l", "pt", "-nt", "-f", "{input}"],
    "tts_command": ["espeak-ng", "-v", "pt-br", "{text}"],
    "model": "base",
    "model_url": null,
    "engine": "system",
    "piper_voice": "pt_BR-faber-medium",
    "piper_dir": null
  },
  "mcp_servers": [
    { "name": "github", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"],
      "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": "${GITHUB_TOKEN}" } },
    { "name": "spotify", "url": "https://exemplo.com/mcp",
      "headers": { "Authorization": "Bearer ${SPOTIFY_MCP_TOKEN}" }, "allow": ["search"] }
  ],
  "hotkey": "Super+Alt+U",
  "memory_idle_secs": 600,
  "desktop": {
    "sensitive_apps": ["keepass", "keepassxc", "1password", "bitwarden", "lastpass",
      "dashlane", "enpass", "nordpass", "roboform", "proton pass",
      "credentialuibroker", "consent", "logonui", "lockapp"]
  }
}
```

(Todos os campos são opcionais; o exemplo mostra o conjunto completo.)

| Chave | Tipo | Padrão | Efeito |
| ----- | ---- | ------ | ------ |
| `project_name` | texto | `"default"` | Nome do projeto na auditoria e no MCP |
| `project_root` | caminho | pasta pessoal | **Pasta de trabalho**: onde os agentes começam e de onde partem caminhos relativos. Não limita arquivos |
| `extra_folders` | lista de caminhos | `[]` | Pastas liberadas além da pessoal (outro disco…) |
| `profile` | `observer` \| `assisted` \| `trusted_project` \| `autonomous_sandbox` | `assisted` | Perfil de autonomia inicial (mudável na interface) |
| `vault_root` | caminho | pasta `memoria` dos dados | Vault Markdown/Obsidian |
| `claude.enabled` | bool | `true` | Procura o `claude` no PATH |
| `claude.executable` | caminho | PATH | Caminho explícito inexistente **não** cai no PATH |
| `claude.hook_executable` | caminho | ao lado do app / PATH | `ultron-hook` |
| `claude.mcp` | bool | `true` | Expõe as ferramentas do Ultron por MCP ao Claude Code |
| `claude.turn_timeout_secs` | inteiro | 600 | Teto de um turno (mínimo efetivo 30); também vira o `turn_timeout` do Core |
| `claude.env` | mapa | `{}` | Variáveis extras do processo (sem segredos) |
| `kiro.*` | — | desligado | `enabled`, `binary` (padrão `kiro-cli`), `args` (padrão `acp`) |
| `antigravity.*` | — | **ligado** | `enabled`, `binary` (padrão `agy`), `args` (padrão `acp`) |
| `native` | objeto ou `null` | `null` | `api`: `anthropic` \| `openai_compatible`; `model`; `base_url`; `api_key_env`; `max_tokens` |
| `voice.stt_command` | lista | — | Comando de transcrição; `{input}` vira o WAV 16 kHz |
| `voice.tts_command` | lista | — | Comando que fala; `{text}` vira a frase. **Vence** o Piper e trava a troca de motor |
| `voice.model` | `tiny`/`base`/`small`/`medium` | `base` | Modelo do whisper.cpp baixado sozinho |
| `voice.model_url` | URL | Hugging Face oficial | De onde baixar os modelos |
| `voice.engine` | `system` \| `piper` | `system` | Voz de saída |
| `voice.piper_voice` | texto | `pt_BR-faber-medium` | Voz do Piper |
| `voice.piper_dir` | caminho | pasta de dados | Preenchido sozinho se o caminho tiver acento |
| `mcp_servers[]` | lista | `[]` | Ver abaixo |
| `hotkey` | texto | `Super+Alt+U` | Atalho global; vazio desliga |
| `memory_idle_secs` | inteiro | 600 | Segundos de conversa parada até o resumo; `0` desliga |
| `desktop.sensitive_apps` | lista de textos | gerenciadores de senha, `credentialuibroker`, `consent` (UAC), `logonui`, `lockapp` | Programas (nome do executável, sem `.exe`, sem diferenciar maiúsculas) em que digitar e teclar **sempre** pedem aprovação, sem "Aprovar por 15 min". Substitui a lista padrão. Terminais, a caixa Executar e programas como administrador pedem sempre, fora desta lista (`03-SEGURANCA.md`, seção 3.1) |

### `mcp_servers[]` (`McpServerSettings`)

`name` (letras, números, `-`, `_`; entra no nome das ferramentas), `enabled` (padrão
`true`), `command` + `args` + `env` (processo local por stdio) **ou** `url` + `headers`
(HTTP; só `https`, ou `http` em `127.0.0.1`), `allow` (ferramentas só de leitura que podem
rodar sem aprovação, auditadas). `${VARIAVEL}` em `env` e `headers` vem do ambiente.
Pela interface, o campo `command` é dividido por espaços (argumentos com espaço só pelo
arquivo) e `token` vira `Authorization: Bearer <token>`.

## 2. Variáveis de ambiente

Aplicadas por `AppConfig::apply_env` (valores vazios são ignorados, exceto `ULTRON_HOTKEY`):

| Variável | Efeito |
| -------- | ------ |
| `ULTRON_PROJECT_ROOT` | `project_root` |
| `ULTRON_PROJECT_NAME` | `project_name` |
| `ULTRON_EXTRA_FOLDERS` | Pastas extras separadas como o PATH (`;` no Windows). **Não são persistidas** |
| `ULTRON_VAULT` | `vault_root` |
| `ULTRON_CLAUDE_BIN` | `claude.executable` |
| `ULTRON_HOOK_BIN` | `claude.hook_executable` |
| `ULTRON_KIRO_BIN` | Liga o Kiro e define `kiro.binary` |
| `ULTRON_AGY_BIN` | `antigravity.binary` |
| `ULTRON_NATIVE_API` | `anthropic`, `openai_compatible`, `openai` ou `ollama` |
| `ULTRON_NATIVE_MODEL` | Modelo (obrigatório para Ollama; a Anthropic tem padrão) |
| `ULTRON_NATIVE_BASE_URL` | Raiz da API (Ollama: `http://localhost:11434/v1`) |
| `ULTRON_NATIVE_KEY_ENV` | Nome da variável que guarda a chave |
| `ANTHROPIC_API_KEY` | Sem `native` configurado, liga o Nativo com a Anthropic e o modelo padrão |
| `ULTRON_STT_CMD`, `ULTRON_TTS_CMD` | JSON com a lista de argumentos (JSON inválido é **ignorado em silêncio**) |
| `ULTRON_WHISPER_SIZE` | `voice.model` |
| `ULTRON_WHISPER_MODEL_URL` | `voice.model_url` |
| `ULTRON_TTS_ENGINE` | `voice.engine` (`system`/`piper`) |
| `ULTRON_PIPER_VOICE` | `voice.piper_voice` |
| `ULTRON_HOTKEY` | `hotkey` (vazio desliga) |
| `ULTRON_MEMORY_IDLE_SECS` | `memory_idle_secs` |

Lidas fora do `AppConfig`:

| Variável | Onde | Efeito |
| -------- | ---- | ------ |
| `ULTRON_WHISPER_MODEL` | `app.rs` | Caminho de um modelo whisper próprio; com `whisper-cli` no PATH monta o comando de transcrição |
| `ULTRON_CLI_ANYTHING` | `cli_anything::enabled_by_env` | `off` desliga a descoberta de `cli-anything-*` |
| `ULTRON_ATSPI_PYTHON` | `native_os.rs` | Python com `pyatspi` (Linux) |
| `ULTRON_BRIDGE_TOKEN` | `ultron-bridge` | Token da ponte (≥ 16 caracteres) |
| `ULTRON_VOICE_URL`, `ULTRON_VOICE_PROFILE` | `resources/voice/ultron-speak.py` | Endereço e perfil do Voice Studio |
| `USERPROFILE` / `HOME` | `scope::home_dir` | Define a pasta pessoal |

Variáveis **internas** (o Ultron define para os processos filhos; não configure):
`ULTRON_SESSION_ID`, `ULTRON_APPROVAL_URL`, `ULTRON_APPROVAL_TOKEN`,
`ULTRON_APPROVAL_TIMEOUT_SECS`, `ULTRON_PROJECT_ROOT` (no Claude Code), `ULTRON_MCP_TOKEN`
(ponte stdio), `ULTRON_TTS_TEXT` (frase em cada comando de voz). Nos testes:
`ULTRON_FAKE_CLAUDE_SCRIPT`, `ULTRON_FAKE_CLAUDE_LOG`.

## 3. Como cada peça é ligada

| Peça | O que precisa |
| ---- | ------------- |
| Claude Code | `claude` no PATH e `ultron-hook` da versão certa (`cargo build -p ultron-security --bin ultron-hook`). Sem o hook roda com as permissões do próprio Claude; com hook de outra versão fica **desligado** |
| Antigravity | `agy` 1.5+ no PATH, logado uma vez com `agy acp --login`; desligar com `"antigravity": {"enabled": false}` |
| Kiro | `kiro-cli` no PATH + `kiro.enabled` (ou `ULTRON_KIRO_BIN`) |
| Nativo | `ANTHROPIC_API_KEY`, ou `ULTRON_NATIVE_API=ollama` + `ULTRON_NATIVE_MODEL` |
| Memória | Nada (pasta própria); `ULTRON_VAULT` para usar o seu vault |
| Voz (entrada) | Nada na primeira vez no Windows (baixa sozinho); Linux/macOS: `whisper-cli` instalado |
| Voz (saída) | Windows: voz pt-BR do sistema; macOS: `say`; Linux: `espeak-ng`; Piper opcional |
| Janelas e teclado | Windows: nada; Linux: `wmctrl`, `xdotool` (+ `python3-pyatspi`); ver `06-DESKTOP-E-VOZ.md` |
| CLI-Anything | CLIs `cli-anything-*` no PATH; ver `cli-anything.md` |

O que faltar aparece em Configurações → status, com o motivo, em vez de derrubar o app.

## 4. Comandos de desenvolvimento

```powershell
cargo test --workspace                          # suíte Rust (determinística, offline)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
bun --cwd apps/desktop install                  # dependências da interface (uma vez)
bun --cwd apps/desktop run test                 # testes da interface (bun:test + jsdom)
bun --cwd apps/desktop run build                # tsc + Vite
bun --cwd apps/desktop run tauri dev            # app desktop (compila o ultron-hook antes)
cargo build -p ultron-security --bin ultron-hook
cargo run -p ultron-app --bin ultron-bridge     # ponte para o navegador (veja 07, porta)
```

Testes que usam modelo ou CLI de verdade são opt-in (`#[ignore]` em `ultron-app/tests/live.rs`):
`cargo test -p ultron-app --test live native -- --ignored --nocapture` (com
`ANTHROPIC_API_KEY`) e `… live claude …` (com o CLI `claude` logado). `.config/nextest.toml`
existe para o `cargo-nextest`.
