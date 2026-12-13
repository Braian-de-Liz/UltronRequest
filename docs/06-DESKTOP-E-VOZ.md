# 06. Operador de desktop e voz

Código: `crates/ultron-win` (chamadas nativas do Windows), `crates/ultron-desktop`
(`OsOperator`, `SystemControl`, captura, browser local, procedimentos), `crates/ultron-voice`
(contratos) e, em `ultron-app/src`, `voice.rs`, `voice_setup.rs`, `piper_setup.rs`, `process.rs`.

## 1. Camadas do operador

```
AppTools (ultron-app/tools.rs)
   └── OsOperator / SystemControl (traits em ultron-desktop)
         ├── NativeOsOperator  ── Windows: ultron-win │ Linux: wmctrl, xdotool, AT-SPI │ macOS: System Events
         ├── FakeOsOperator    ── testes
         └── SystemOsOperator  ── é um FakeOsOperator embrulhado (não opera janelas reais)
```

O app usa `NativeOsOperator` e `NativeSystemControl`. `SystemOsOperator` **não** é o
operador real, apesar do nome.

### `OsOperator` (`ultron-desktop/src/os.rs`)

`list_windows`, `focus_window`, `click_element`, `move_window`, `close_window`,
`type_text`, `list_processes`, `launch_app`, `press_keys`, `capture_screen`,
`capture_window`. Os métodos opcionais têm implementação padrão `Unsupported`.

### Suporte por sistema

| Capacidade | Windows | Linux (X11) | macOS |
| ---------- | ------- | ----------- | ----- |
| Listar janelas | `EnumWindows` (nativo) | `wmctrl -l` | **não suportado** |
| Focar | nativo (`SetForegroundWindow` + plano B) | `wmctrl -i -a` | **não** |
| Mover/redimensionar | nativo | **não** | **não** |
| Fechar janela | `WM_CLOSE` | `wmctrl -i -c` | **não** |
| Clicar por nome | UI Automation | AT-SPI (script Python `pyatspi`; `ULTRON_ATSPI_PYTHON`) | código de System Events existe, mas **inalcançável** (ver nota) |
| Clicar em `x,y` | `SendInput` | `xdotool mousemove … click 1` | — |
| Digitar | `SendInput` Unicode | `xdotool type` | código de System Events existe, mas **inalcançável** (ver nota) |
| Atalhos de teclado | `SendInput` | `xdotool key` | **não** |
| Processos | ToolHelp | `ps -eo pid=,comm=` | `ps` |
| Abrir programa | `Command`, depois `ShellExecuteExW`, depois apps do menu Iniciar | `Command` | `Command` |
| Screenshot (tela) | GDI `BitBlt` | `import`/`maim`/`scrot`/`gnome-screenshot` (X11); `grim`/`gnome-screenshot`/`spectacle` (Wayland) | `screencapture` |
| Screenshot (janela) | `PrintWindow` | `import`/`maim` (só X11) | **não** |

Nota macOS: `click_element`, `type_text` e `capture_window` começam resolvendo
a janela por `list_windows` (`NativeOsOperator::window`), que no macOS devolve
`Unsupported`. Por isso os trechos de System Events (`MAC_CLICK`, `MAC_TYPE`) existem no
código, mas o fluxo para antes de chegar neles; `press_keys` cai em "atalhos de teclado neste
sistema" (`Unsupported`). No macOS funcionam, na prática: listar processos, abrir programa,
screenshot da tela inteira e os controles de sistema.

Comandos auxiliares (`xdotool`, `wmctrl`…) têm timeout de 60 s e nunca passam por shell:
texto e nomes vão como argumento ou variável de ambiente.

## 2. `ultron-win` (Windows nativo)

Único crate com `unsafe`. Lints: `unsafe_op_in_unsafe_fn = deny`,
`undocumented_unsafe_blocks = deny` (todo bloco precisa de `// SAFETY:`),
`multiple_unsafe_ops_per_block = warn`. Fora do Windows, `stub.rs` devolve
`ErrorKind::Unsupported` ("disponível só no Windows"); a lógica pura (`parse_keys`,
`typing_plan`, `best_match`, ids) funciona e é testada em qualquer sistema.

**Modelo de execução**: cada operação roda numa **thread própria** com DPI por monitor
(`PER_MONITOR_AWARE_V2`: coordenadas em pixels físicos) e, se usa COM, com COM
inicializado e finalizado nessa mesma thread. Handles são fechados por RAII.

| Função | Como funciona |
| ------ | ------------- |
| `list_windows` | `EnumWindows`; só janelas visíveis, com título, sem `WS_EX_TOOLWINDOW` e não "cloaked" pelo DWM (apps da Store suspensos). O id é o HWND em hex (`0x1A2B`) |
| `focus` | recusa as janelas do próprio Ultron; restaura se minimizada; Alt sintético + `SetForegroundWindow`; plano B com `AttachThreadInput` (sempre em par) e `BringWindowToTop`; espera até 20 × 25 ms; senão `Blocked` |
| `place` | recusa as janelas do próprio Ultron; foca (exceto ao minimizar); `ShowWindow` (maximize/minimize/restore) e `SetWindowPos` sem trocar o foco; maximizada ou minimizada volta ao normal antes de mover |
| `close` | `PostMessageW(WM_CLOSE)`; recusa janelas do Ultron |
| `click_point` | recusa as janelas do próprio Ultron; `ClientToScreen` e depois `click_screen`: as janelas do Ultron que estão "sempre no topo" (modo flutuante) descem para o fundo durante o clique (`OwnTopmostLowered`, assíncrono) e voltam ao topo sem roubar o foco; foca o alvo e confere com `WindowFromPoint` + `GetAncestor(GA_ROOT)` que o ponto cai nele ou noutra janela do mesmo processo (menu, lista suspensa, diálogo), nunca no Ultron; se não cair, tenta focar mais uma vez e, persistindo, devolve `Blocked` dizendo quem cobre o ponto, **sem clicar**. Clique **esquerdo simples** (down/up) |
| `type_text` | recusa as janelas do próprio Ultron; `typing_plan` converte para unidades UTF-16 (`KEYEVENTF_UNICODE`); `\n`/`\r` viram Enter, tab vira Tab; blocos de 64 eventos com 10 ms entre eles |
| `press_keys` | recusa as janelas do próprio Ultron; sem janela, recusa se a janela da frente for o Ultron. `parse_keys`: combinações separadas por espaço ou vírgula, `+` junta; até 32; modificadores `ctrl`, `shift`, `alt`, `win` (e sinônimos); letras, dígitos, F1-F24, setas, Home/End/PgUp/PgDn, Insert/Delete, PrintScreen, CapsLock, Menu e teclas de mídia/volume |
| `click_element` | recusa as janelas do próprio Ultron. UI Automation: busca exata por `Name`, depois sem diferenciar maiúsculas ou por parte do nome (`best_match`: igual visível, contém visível, igual fora da tela, contém fora da tela); ação por padrão: Invoke → Toggle → SelectionItem → ExpandCollapse; sem padrão, clica no centro do retângulo pelo mesmo `click_screen` verificado. Timeouts: 45 s para achar, 5 s para o `Invoke` (um diálogo modal pode prendê-lo; o clique já ocorreu) |
| `capture_screen` | desktop virtual inteiro (todos os monitores numa só imagem), `BitBlt` com `CAPTUREBLT`, BGRA |
| `capture_window` | só a área interna (client); `PrintWindow` com `PW_CLIENTONLY \| PW_RENDERFULLCONTENT` (pega GPU, funciona com a janela coberta), com `BitBlt` de reserva; recusa janela minimizada; lado máximo 16.384 px |
| `shell_open` / `start_menu_apps` / `open_start_app` | `ShellExecuteExW` e enumeração de `shell:AppsFolder` |
| `set_volume` | Core Audio (`IAudioEndpointVolume`); nível 0,0 a 1,0 e mudo |
| `lock_workstation` | `LockWorkStation` |

**Elevação (`ensure_reachable`)**: se o Ultron não roda como administrador e a janela
pertence a um processo elevado (ou que não pode ser aberto), as operações de mover,
fechar, clicar, digitar e teclar são recusadas com `Blocked` e uma explicação (UIPI). **`focus`
e as capturas não passam por essa checagem.**

## 3. Captura e visão (`ultron-desktop/src/screen.rs`, `tools.rs::screenshot`)

`screenshot` devolve um PNG ao modelo, reduzido para até **1568 px** no lado maior e cerca
de **1,15 megapixel**. Depois de capturar uma janela, `click_element` aceita `"x,y"` nas
coordenadas **da imagem** e converte para a janela real (a escala fica em `captures`). A
imagem vale só para a rodada em que foi tirada: o histórico guarda um aviso textual.
Quem "enxerga" é o modelo multimodal; **não há OCR nem detecção de elementos no código**.

## 4. Controles do sistema (`ultron-desktop/src/system.rs`)

`NativeSystemControl` (trait `SystemControl`): área de transferência (`arboard`; no Linux
mantém o dono aberto), volume (Windows Core Audio; Linux `wpctl`/`pactl`; macOS `osascript`),
brilho (Windows via WMI/PowerShell, falha em monitor externo; Linux `brightnessctl`),
bloqueio de tela, energia (`shutdown /s /r`, suspensão por `SetSuspendState`; macOS
`osascript`; Linux `systemctl`), abrir no gerenciador de arquivos (`explorer /select,`),
Lixeira (`trash`). `FakeSystemControl` é o fake dos testes. Brilho **não** está em
`ultron-win`.

## 5. Código do `ultron-desktop` que o app não usa

- `select_rung` / `ActionRung` / `ActionObjective` (`ladder.rs`): escada "API nativa → MCP →
  DOM do navegador → UI Automation → visão". Só enum e seletor testado.
- `LocalBrowserEngine` (`browser.rs`): executa ações sobre **HTML estático local** sob o
  `PolicyEngine` (sanitiza comentários, `<script>`, `<style>` e elementos ocultos). Não
  navega, não tem DOM real nem JavaScript; click/fill/send só registram a intenção.
- `ProcedureRecorder` / `replay_procedure` / `save_to_inbox`.
- `system_tool_rules` e `validate_system_tool_call` (nomes `fs.*`, `proc.*`, `win.*`,
  `app.launch`).

## 6. Voz — visão do fluxo

```
Microfone (WebView, getUserMedia)        ── interface (apps/desktop/src/services/recorder.ts)
   └─ VAD por energia + WAV 16 kHz base64
        └─ comando `transcribe` ──► UltronApp::transcribe (interrompe a fala: barge-in)
             └─ CommandStt: WAV temporário → `whisper-cli … -f {input}` → texto
                  └─ texto entra no chat como mensagem normal ──► turno do cérebro
Resposta em streaming ──► SentenceStream (interface) ──► comando `speak` por frase
   └─ UltronApp::speak → CommandTts (voz do sistema ou Piper), interrompível
```

**A voz é só mais uma entrada do chat**: o texto transcrito segue o mesmo caminho do
digitado e a mesma política. **Aprovações nunca são respondidas por voz** (a conversa só
diz "Preciso da sua aprovação na tela.").

### Entrada

- **Gravação no navegador** (`recorder.ts`): `getUserMedia` + `ScriptProcessor` (4096
  amostras), reamostra para 16 kHz, WAV 16-bit em base64. O VAD (`VoiceActivity`) usa
  energia com piso de ruído adaptativo (limiar `max(0.012, piso × 3,5)`), fala mínima 180
  ms, silêncio de encerramento 900 ms, limite de 30 s e pré-roll de 4 blocos.
- **Transcrição** (`voice.rs::CommandStt`): valida o clipe (`validate_audio_vad`: vazio,
  pico < 500, > 60 s), grava `voice-tmp/ptt-<uuid>.wav`, executa o comando substituindo
  `{input}`, junta as linhas do stdout e apaga o WAV. É `whisper-cli` como **subprocesso**,
  uma vez por frase (não há biblioteca embutida, `cpal` nem `whisper-rs`).
- **Instalação automática** (`voice_setup.rs`): ao tocar em *Conversar* (ou *Instalar voz*),
  baixa o modelo `ggml-<tamanho>.bin` do Hugging Face (`ggerganov/whisper.cpp`; padrão
  `base`, ≈150 MB; `tiny`/`base`/`small`/`medium`; `voice.model` ou `ULTRON_WHISPER_SIZE`),
  conferido por SHA-256 (modelo adulterado é rejeitado), e, **só no Windows x64**, o
  `whisper-bin-x64.zip` da última versão do whisper.cpp (API do GitHub; versão fixa v1.7.6
  se a API falhar) procurando `whisper-cli.exe` ou `main.exe`. Em Linux/macOS o programa é o
  do sistema (`brew install whisper-cpp`) e só o modelo é baixado. Progresso por
  `voice.install_progress`/`voice.install_done`. Quem já tem whisper pode usar
  `ULTRON_WHISPER_MODEL` + `whisper-cli` no PATH, ou `voice.stt_command`/`ULTRON_STT_CMD`.
- **Palavra de ativação** (`wakeWord`, preferência em `localStorage`, chave
  `ultron.wakeWord`): com a conversa desligada e o app ocioso, a interface grava frases
  curtas (silêncio de 700 ms), transcreve localmente e só reage se a frase começa com
  "Ultron" (`speech.ts::wakeCommand` aceita variantes: "Ultrom", "Ultrão", "ei/oi/olá
  Ultron"); só o nome responde "Sim?" e liga a conversa; o resto é descartado. Precisa do
  app aberto (pode estar na bandeja). Se o microfone falha, tenta de novo em 10 s.
- **Conversa contínua**: o botão *Conversar* mantém o microfone aberto, detecta o fim da
  fala, responde falando e volta a ouvir; falar ou tocar no microfone enquanto o Ultron fala
  o interrompe. Ruído sem fala só volta a ouvir.

### Saída

- `voice.rs::CommandTts`: uma frase por vez, `{text}` e a variável `ULTRON_TTS_TEXT`;
  interrompível (`interrupt()` mata a **árvore** de processos). Padrões (`detect_tts`):
  macOS `say -v Luciana`; Windows SAPI via PowerShell (prefere voz `pt-BR` instalada,
  `Rate = 1`); Linux `espeak-ng`/`espeak -v pt-br`. `voice.tts_command`/`ULTRON_TTS_CMD`
  substitui tudo.
- **Piper** (voz neural local, `voice.engine = "piper"` ou `ULTRON_TTS_ENGINE`): a frase
  entra pelo **stdin** (UTF-8) e o WAV sai em `{wav}`; o app toca o WAV depois. Voz padrão
  `pt_BR-faber-medium` (`rhasspy/piper-voices`, revisão `v1.0.0`, SHA-256). Instalação
  automática (≈85 MB) **só no Windows x64** (`piper_windows_amd64.zip`, versão
  2023.11.14-2); nos outros sistemas, `pip install piper-tts`. Pasta com acento no
  caminho (ex.: `Usuário`) quebra o Piper, então os arquivos vão para um caminho ASCII
  (`piper_setup::safe_data_dir`, já aplicado no `main.rs` do Tauri). Se o Piper falhar, a
  fala cai para a voz do sistema. Troca de motor vale na hora (`set_tts_engine`).
  Medido pelo autor no Windows: ≈0,5 s por frase, pico ≈140 MB de RAM.
- `speak_blocking` usa `TtsPlayer` (`ultron-voice`): síntese por frase com `split_sentences`
  (não corta `plano.md`, `github.com`, `R$ 1.500,00`, `v2.0`; respeita abreviações) e
  interrupção **entre frases**; o corte imediato da frase em curso vem do `interrupt()`.
- Sem voz de saída no Core, a interface usa a voz do navegador (`speechSynthesis`, `pt-BR`).
- `speakable()` (`speech.ts`) tira markdown, código ("o código está na tela") e links antes de
  falar. Dá para desligar nas Configurações ("Ler respostas em voz alta").
- **Voice Studio**: `resources/voice/ultron-speak.py` fala pela voz clonada se o Voice
  Studio estiver aberto (`ULTRON_VOICE_URL`, padrão `http://127.0.0.1:3900`;
  `ULTRON_VOICE_PROFILE`, padrão `ultron`); com ele fechado cai na voz do sistema. Ativa-se
  por `ULTRON_TTS_CMD='["python","…/ultron-speak.py","{text}"]'`.

## 7. `ultron-voice` (contratos): o que o app usa e o que não usa

| Item | Status |
| ---- | ------ |
| `AudioClip`, `validate_audio_vad`, `SttEngine`, `VoiceError` | **Implementado** (usados por `CommandStt`) |
| `TtsEngine`, `TtsPlayer`, `split_sentences`, `FALLBACK_VOICE` | **Implementado** (o app ignora o parâmetro de voz: `CommandTts::synthesize(_voice, …)`) |
| `PushToTalk` (máquina Idle/Recording/Transcribing) | **Só contrato/teste** (a interface tem a própria lógica) |
| `route_voice_command`, `confirm_l2_approval_by_voice` (Cenário Crítico 11) | **Só contrato/teste**; no produto a voz entra pelo mesmo caminho do texto e não há confirmação por voz |
| `VoiceProfileStore`, `authorize_reference_audio_upload` | **Só contrato/teste**; sem clonagem nem upload; `id` usado como nome de arquivo sem validação |
| `word_error_rate` | **Só teste** (limites de taxa de erro em PT-BR) |
| `ScriptedStt`, `RecordingTts` | fakes |
| VAD "de verdade" (WebRTC/Silero) | **Ausente**: o do crate é um limiar de pico; o do produto é por energia no navegador |
