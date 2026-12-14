# Plano: Ultron sem janela (modo `ultron listen`)

Status: **primeira versão implementada (Fases B a D, parte da E).** A parada de emergência
(pré-requisito) já existia.

## Andamento

Feito:
- `crates/ultron-voice/src/listen.rs`: detector de voz, recorte de frases com pré-roll,
  mistura para mono e reamostragem para 16 kHz, palavra de ativação (`wake_command`), pedido
  de parada por voz (`is_stop_command`), ruído do whisper (`[BLANK_AUDIO]`) e `speakable`.
  São portas de `recorder.ts` e `speech.ts`, com testes.
- `crates/ultron-cli` (binário `ultron`): captura de microfone com `cpal` numa thread própria,
  `listen`, `status`, `say`, `halt`, `stop` e `devices`. O controle passa pela porta de
  loopback com token, e porta, token e pid ficam em `listen.json` na pasta de dados. Esse
  arquivo é também a trava de instância única.
- `UltronApp::transcribe_ambient`: transcreve sem cortar a fala. O microfone do `cpal` não tem
  cancelamento de eco, então a palavra de ativação é quem decide interromper (barge-in).
  Enquanto o Ultron fala, frases sem "Ultron" são ignoradas.
- Aprovações: com terminal, `Aprovar? [s/N]` (prazo de 2 min, depois nega). Sem terminal,
  nega e avisa em voz. A voz nunca aprova; "Ultron, para" aciona a parada de emergência.
- Usa a mesma pasta de dados do app (`%APPDATA%\dev.ultron.requests`), com os mesmos ajustes
  de `piper_dir`, `project_root` e `ultron-hook`. Se a transcrição não estiver instalada, o
  `listen` baixa sozinho.

Verificado: testes unitários (`ultron-voice` listen, `ultron-cli` controle) e um teste real
numa pasta de dados temporária: microfone aberto, `status`, recusa de segunda instância,
`say` com resposta do Claude Code e `stop`. Sem terminal, um `launch_app` pedido pelo Claude
Code foi negado com aviso e nada abriu; o hook do Ultron estava ativo. **Não verificado:** um
ciclo falado completo (voz → whisper → agente → voz), que é manual. Também falta confirmar com
som alto que a própria fala ("Estou ouvindo.", "Sim?") nunca vira pedido: frases gravadas
enquanto o Ultron fala, mais 600 ms de folga, só valem com "Ultron" no começo.

Pendente:
- Notificação do Windows com Aprovar/Negar (item 12) e iniciar com o Windows (item 9).
- Atalho global de emergência no modo sem janela (exige `RegisterHotKey` em `ultron-win`).
  Hoje a parada sem janela é por "Ultron, para", `ultron halt`, `ultron stop` ou Ctrl+C.
- Indicador na bandeja (item 15); hoje o aviso é o terminal e a frase "Ultron ouvindo".
- A trava só impede dois `ultron listen`. O app desktop não a respeita: não rode os dois
  ao mesmo tempo na mesma pasta de dados.
- Com a Fase 3 de autonomia, `type_text` e `press_keys` em programas comuns não pedem
  mais aprovação; em terminal, administrador, apps sensíveis e teclas destrutivas, e em
  `launch_app`, pedem (no modo sem janela: terminal ou negar com aviso).

## Objetivo

Ligar o Ultron por um comando de terminal, sem abrir interface, e ele passa a ouvir o usuário
de forma contínua, acionado pela palavra "Ultron", e a responder em voz.

## Decisões do usuário

- **Ativação:** escuta contínua com a palavra "Ultron".
- **Aprovações:** não escolhida entre as três opções; foi adotada a recomendada (ver
  "Aprovações sem janela"). Ajustar se preferir outra.

## O que já existe

- `UltronApp` (`crates/ultron-app`) não depende do Tauri. O binário `ultron-bridge`
  (`crates/ultron-app/src/bin/ultron-bridge.rs`) já o sobe sem interface e expõe os comandos
  por HTTP em loopback, com token. Hoje é só para desenvolvimento.
- Transcrição e fala rodam no Rust: `UltronApp::transcribe` e `UltronApp::speak`
  (`app.rs`), com `CommandStt` (whisper-cli) e `CommandTts` (Piper ou voz do sistema).
- O app já vive na bandeja (`build_tray` em `apps/desktop/src-tauri/src/main.rs`).

## Lacunas

1. **Microfone só na interface.** A captura usa `getUserMedia` (`apps/desktop/src/services/recorder.ts`);
   o VAD por energia e a palavra de ativação (`speech.ts::wakeCommand`) também estão em
   TypeScript. Não há `cpal` nem captura de áudio no Rust.
2. **Aprovações dependem do modal.** O app nunca aprova por voz (regra do projeto).
3. **Não há comando de terminal** para ligar, parar e consultar.

## Plano

### Fase A: pré-requisito
- Concluir a Fase 3 de `PLANO-AUTONOMIA.md`, **parada de emergência primeiro**. Sem janela,
  não há onde clicar para interromper.

### Fase B: áudio no Rust
1. Captura de microfone com `cpal` (crate nova em `ultron-voice` ou crate dedicada),
   16 kHz mono, 16-bit, reamostrando como `recorder.ts` faz.
2. VAD por energia com piso de ruído adaptativo, mesmos parâmetros do TypeScript: limiar
   `max(0.012, piso × 3,5)`, fala mínima 180 ms, silêncio de encerramento 900 ms, limite de
   30 s e pré-roll de 4 blocos. Em modo palavra de ativação: silêncio de 700 ms.
3. Palavra de ativação em Rust: a frase transcrita precisa começar com "Ultron" (aceitar as
   variantes de `wakeCommand`: "Ultrom", "Ultrão", "ei/oi/olá Ultron"). O resto é descartado.
4. Barge-in: falar enquanto o Ultron fala interrompe a fala (`UltronApp::speak` já interrompe).
5. Reaproveitar `UltronApp::transcribe` e `UltronApp::speak`; a validação `validate_audio_vad`
   e a instalação automática do whisper e do Piper (`voice_setup`, `piper_setup`) continuam.

### Fase C: binário e comandos
6. Novo binário `ultron` com subcomandos:
   - `ultron listen [--foreground]`: sobe `UltronApp`, abre o microfone e escuta.
   - `ultron status`: informa se está ouvindo, qual cérebro e quantas aprovações pendentes.
   - `ultron stop`: encerra com limpeza (cancela turnos, solta microfone).
   - `ultron say "texto"`: envia uma mensagem de texto ao agente (útil para testar).
7. Controle por porta local em loopback com token (reaproveitar o esquema do
   `ultron-bridge` e `approval_server`). Uma única instância por pasta de dados (arquivo de
   trava), para dois processos não escreverem no mesmo `ultron.db`.
8. Resposta falada de cada turno; resumo curto em texto no terminal.
9. Opção de iniciar com o Windows (tarefa agendada ou entrada de inicialização), desligada
   por padrão.

### Fase D: aprovações sem janela
10. Padrão: **negar ações que exigem aprovação (L2) e avisar em voz** ("Preciso da sua
    aprovação, abra o Ultron" ou equivalente). Coerente com "voz nunca aprova".
11. Quando houver terminal em primeiro plano, perguntar `Aprovar? [s/N]`.
12. Notificação do Windows com botões Aprovar e Negar (a decisão continua vindo do humano e
    presa ao hash da chamada). Se a notificação falhar, cair para o item 10.
13. Aprovação por prazo e revogação continuam como na interface.

### Fase E: segurança do modo sem janela
14. Parada de emergência global ativa também aqui (atalho e `ultron stop`).
15. Indicador de que o microfone está aberto: ícone na bandeja e som curto ao ativar.
16. Auditoria igual à do app (`policy-audit.jsonl`), com a origem "voz" registrada.
17. Ruído ou fala de terceiros: a palavra de ativação é a única entrada aceita; um modo
    opcional de "só depois de eu pedir" fica para depois.

## Arquivos críticos

- `crates/ultron-voice` (captura, VAD, palavra de ativação) ou crate nova
- `crates/ultron-app/src/bin/` (novo binário `ultron`)
- `crates/ultron-app/src/app.rs` (`transcribe`, `speak`, aprovações)
- `crates/ultron-app/src/approvals.rs`, `approval_server.rs`
- `apps/desktop/src/services/recorder.ts`, `speech.ts` (referência para portar)

## Verificação

- Testes automáticos: VAD e palavra de ativação com áudios gravados (WAV) e `ScriptedStt`;
  `ultron status` e `stop` contra uma instância em teste; trava de instância única.
- Manual no Windows: `ultron listen`; dizer "Ultron, abre o Bloco de Notas"; dizer algo sem a
  palavra (deve ignorar); pedir ação que exige aprovação (deve avisar e negar ou notificar);
  `ultron stop`; atalho de parada de emergência no meio de um turno.

## Riscos e ressalvas

- Escuta contínua usa CPU e RAM por causa do whisper a cada frase; medir o consumo e permitir
  um modelo menor (`tiny`/`base`) nesse modo.
- O ruído do ambiente e a TV podem acionar o agente; a palavra de ativação reduz isso, mas
  não elimina.
- Privacidade: o áudio é transcrito localmente, mas o texto vai ao provedor do modelo, como
  hoje.
- Sem janela, o usuário perde o contexto visual; o terminal e a fala precisam dizer o que
  foi feito.
- `cpal` e dispositivos de áudio variam por máquina; prever escolha de microfone por
  configuração.
