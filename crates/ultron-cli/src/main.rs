//! `ultron`: o Ultron sem janela.
//!
//! - `ultron listen` sobe o Ultron, abre o microfone e fica ouvindo. Só age
//!   em frases que começam com "Ultron" ("Ultron, abre o Bloco de Notas") e
//!   responde em voz. "Ultron, para" interrompe tudo (parada de emergência).
//!   Texto digitado no terminal também vira pedido.
//! - `ultron status`, `ultron say "texto"`, `ultron halt` e `ultron stop`
//!   controlam a escuta de outro terminal.
//! - `ultron devices` lista os microfones.
//!
//! Aprovações: a voz nunca aprova. Ações que pedem aprovação são perguntadas
//! no terminal (`[s/N]`) quando há um; sem terminal, são negadas com aviso
//! falado.

mod control;
mod mic;

use std::collections::{HashSet, VecDeque};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;
use ultron_app::{AppConfig, EVENT_VOICE_DONE, EVENT_VOICE_PROGRESS, NATIVE_ID, UltronApp};
use ultron_voice::listen::{
    Segmenter, TARGET_RATE, WAKE_SILENCE_MS, is_noise_transcript, is_stop_command, speakable,
    to_clip, wake_command,
};

use control::{Control, ControlRequest};

const USAGE: &str = "uso:
  ultron listen [--provider ID] [--device NOME] [--quiet] [--verbose] [--data-dir PASTA]
  ultron status | halt | stop [--data-dir PASTA]
  ultron say \"texto\" [--data-dir PASTA]
  ultron devices

listen   ouve o microfone; diga \"Ultron, <pedido>\". \"Ultron, para\" interrompe tudo.
status   mostra se está ouvindo, com qual cérebro e o que está pendente.
say      manda um pedido em texto para a escuta em andamento.
halt     parada de emergência (cancela turnos, nega aprovações), sem parar de ouvir.
stop     parada de emergência e encerra a escuta.
devices  lista os microfones (use parte do nome em --device ou ULTRON_MIC).";

/// Depois de só chamar "Ultron", o pedido seguinte vale sem repetir o nome.
const FOLLOW_UP: Duration = Duration::from_secs(8);
/// Prazo para responder a uma aprovação no terminal.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);
/// Depois que a fala termina, o som ainda sai do alto-falante por um tempo.
const ECHO_TAIL: Duration = Duration::from_millis(600);
const PREFERRED_PROVIDERS: &[&str] = &["claude-code", NATIVE_ID, "antigravity-acp", "kiro-acp"];

struct Options {
    command: String,
    text: Option<String>,
    data_dir: PathBuf,
    provider: Option<String>,
    device: Option<String>,
    quiet: bool,
    verbose: bool,
}

/// A mesma pasta de dados do app desktop (Tauri `app_data_dir`), para usar
/// a configuração, a voz já instalada e as conversas dele.
fn default_data_dir() -> PathBuf {
    const IDENTIFIER: &str = "dev.ultron.requests";
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        if let Some(appdata) = env("APPDATA") {
            return appdata.join(IDENTIFIER);
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = env("HOME") {
            return home
                .join("Library")
                .join("Application Support")
                .join(IDENTIFIER);
        }
    } else if let Some(data) =
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local").join("share")))
    {
        return data.join(IDENTIFIER);
    }
    PathBuf::from(".ultron").join(IDENTIFIER)
}

fn parse_args() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let command = args.next().ok_or_else(|| String::from(USAGE))?;
    let mut options = Options {
        command,
        text: None,
        data_dir: std::env::var_os("ULTRON_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(default_data_dir),
        provider: None,
        device: std::env::var("ULTRON_MIC").ok(),
        quiet: false,
        verbose: false,
    };
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| args.next().ok_or_else(|| format!("{flag} exige um valor"));
        match arg.as_str() {
            "--data-dir" => options.data_dir = PathBuf::from(value("--data-dir")?),
            "--provider" => options.provider = Some(value("--provider")?),
            "--device" => options.device = Some(value("--device")?),
            "--quiet" => options.quiet = true,
            "--verbose" => options.verbose = true,
            "-h" | "--help" => return Err(String::from(USAGE)),
            other if options.command == "say" && options.text.is_none() => {
                options.text = Some(other.to_owned());
            }
            other => return Err(format!("argumento desconhecido: {other}\n\n{USAGE}")),
        }
    }
    Ok(options)
}

#[tokio::main]
async fn main() {
    let options = match parse_args() {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };
    let result = match options.command.as_str() {
        "listen" => listen(options).await,
        "status" | "halt" | "stop" | "say" => remote(options).await,
        "devices" => mic::devices().map(|names| {
            for name in names {
                println!("{name}");
            }
        }),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("comando desconhecido: {other}\n\n{USAGE}")),
    };
    if let Err(msg) = result {
        eprintln!("ultron: {msg}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

/// `status`, `say`, `halt` e `stop`: falam com a escuta em andamento.
async fn remote(options: Options) -> Result<(), String> {
    let info = control::read_lock(&options.data_dir)
        .ok_or_else(|| String::from("nenhum `ultron listen` rodando nesta pasta de dados"))?;
    let args = match (&options.command[..], options.text) {
        ("say", Some(text)) => json!({ "text": text }),
        ("say", None) => return Err(String::from("uso: ultron say \"texto\"")),
        _ => json!({}),
    };
    let reply = control::call(&info, &options.command, args)
        .await
        .map_err(|e| format!("a escuta (pid {}) não respondeu: {e}", info.pid))?;
    if reply.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(reply
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("falhou")
            .to_owned());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&reply).unwrap_or_default()
    );
    Ok(())
}

/// Os mesmos ajustes que o app desktop faz ao abrir.
fn prepare_config(data_dir: &std::path::Path) -> Result<AppConfig, String> {
    let mut config = AppConfig::load(data_dir).map_err(|e| e.to_string())?;
    if config.voice.piper_dir.is_none() {
        let safe = ultron_app::piper_setup::safe_data_dir(data_dir);
        if safe != data_dir {
            config.voice.piper_dir = Some(safe);
        }
    }
    if config.project_root.is_none() {
        config.project_root =
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    }
    if config.claude.hook_executable.is_none() {
        let name = format!("ultron-hook{}", std::env::consts::EXE_SUFFIX);
        config.claude.hook_executable = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
            .filter(|path| path.is_file());
    }
    Ok(config)
}

fn choose_provider(app: &UltronApp, wanted: Option<&str>) -> Result<String, String> {
    let providers = app.status().providers;
    if let Some(wanted) = wanted {
        return match providers.iter().find(|p| p.id == wanted) {
            Some(p) if p.available => Ok(p.id.clone()),
            Some(p) => Err(format!("{} indisponível: {}", p.name, p.detail)),
            None => Err(format!(
                "cérebro desconhecido: {wanted} (há: {})",
                providers
                    .iter()
                    .map(|p| p.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
    }
    PREFERRED_PROVIDERS
        .iter()
        .find_map(|id| providers.iter().find(|p| p.id == *id && p.available))
        .or_else(|| providers.iter().find(|p| p.available))
        .map(|p| p.id.clone())
        .ok_or_else(|| {
            String::from("nenhum cérebro disponível (Claude Code, Nativo, Antigravity, Kiro)")
        })
}

/// Instala a transcrição (whisper) se faltar, como o botão "Instalar voz".
async fn ensure_stt(app: &UltronApp) -> Result<(), String> {
    let voice = app.status().voice;
    if voice.stt {
        return Ok(());
    }
    if !voice.can_install && !voice.installing {
        return Err(format!("sem transcrição de voz: {}", voice.detail));
    }
    let mut events = app.subscribe();
    if !voice.installing {
        app.install_voice(None).map_err(|e| e.to_string())?;
    }
    println!("baixando a transcrição de voz (só na primeira vez)...");
    let mut last = String::new();
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(ultron_events::RecvError::Lagged(_)) => continue,
            Err(_) => {
                return Err(String::from(
                    "o Ultron encerrou durante a instalação da voz",
                ));
            }
        };
        match event.event_type.as_str() {
            EVENT_VOICE_PROGRESS => {
                let stage = event
                    .payload
                    .get("stage")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if stage != last {
                    println!("  {stage}");
                    last = stage.to_owned();
                }
            }
            EVENT_VOICE_DONE => {
                if event.payload.get("ok").and_then(Value::as_bool) == Some(true) {
                    return Ok(());
                }
                return Err(event
                    .payload
                    .get("detail")
                    .and_then(Value::as_str)
                    .unwrap_or("falha ao instalar a voz")
                    .to_owned());
            }
            _ => {}
        }
    }
}

/// Fala em fila, uma frase por vez. Interromper (`barge_in`) corta a fala
/// atual e descarta o que estava esperando.
#[derive(Clone)]
struct Voice {
    tx: Option<mpsc::UnboundedSender<(u64, String)>>,
    generation: Arc<AtomicU64>,
    speaking: Arc<AtomicBool>,
    app: UltronApp,
}

impl Voice {
    fn start(app: &UltronApp, quiet: bool) -> Self {
        let generation = Arc::new(AtomicU64::new(0));
        let speaking = Arc::new(AtomicBool::new(false));
        let tx = (!quiet).then(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<(u64, String)>();
            let app = app.clone();
            let generation = generation.clone();
            let speaking = speaking.clone();
            tokio::spawn(async move {
                while let Some((asked_at, text)) = rx.recv().await {
                    if asked_at < generation.load(Ordering::SeqCst) {
                        continue;
                    }
                    speaking.store(true, Ordering::SeqCst);
                    if let Err(err) = app.speak(&text).await {
                        eprintln!("ultron: voz: {err}");
                    }
                    speaking.store(false, Ordering::SeqCst);
                }
            });
            tx
        });
        Self {
            tx,
            generation,
            speaking,
            app: app.clone(),
        }
    }

    fn say(&self, text: &str) {
        let text = speakable(text);
        if text.is_empty() {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send((self.generation.load(Ordering::SeqCst), text));
        }
    }

    fn speaking(&self) -> bool {
        self.speaking.load(Ordering::SeqCst)
    }

    fn barge_in(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.app.stop_speaking();
    }
}

/// Lê o terminal numa thread (a leitura bloqueia) e entrega as linhas.
fn stdin_lines() -> Option<mpsc::UnboundedReceiver<String>> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        loop {
            line.clear();
            match std::io::stdin().read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    if tx.send(line.trim().to_owned()).is_err() {
                        return;
                    }
                }
            }
        }
    });
    Some(rx)
}

fn short(value: &Value, max: usize) -> String {
    let text = match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if text.chars().count() <= max {
        text
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

/// Estado da escuta: tudo passa pelo laço principal, um evento por vez.
struct Listener {
    app: UltronApp,
    voice: Voice,
    provider: String,
    session: uuid::Uuid,
    mic_name: String,
    verbose: bool,
    interactive: bool,
    busy: bool,
    follow_up_until: Option<Instant>,
    seen_approvals: HashSet<uuid::Uuid>,
    waiting_approvals: VecDeque<uuid::Uuid>,
    asking: Option<(uuid::Uuid, Instant)>,
    turn_tx: mpsc::UnboundedSender<Result<String, String>>,
}

impl Listener {
    fn start_turn(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(String::from("pedido vazio"));
        }
        if self.busy {
            return Err(String::from("ainda estou no pedido anterior"));
        }
        self.busy = true;
        println!("› você: {text}");
        let app = self.app.clone();
        let provider = self.provider.clone();
        let session = self.session;
        let tx = self.turn_tx.clone();
        let text = text.to_owned();
        tokio::spawn(async move {
            let result = app
                .send(session, &provider, &text)
                .await
                .map(|turn| turn.reply)
                .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        Ok(())
    }

    fn turn_done(&mut self, result: Result<String, String>) {
        self.busy = false;
        match result {
            Ok(reply) => {
                println!("‹ ultron: {}", reply.trim());
                self.voice.say(&reply);
            }
            Err(err) if err.to_lowercase().contains("cancel") => {
                println!("‹ ultron: (pedido cancelado)");
            }
            Err(err) => {
                println!("‹ ultron: não consegui: {err}");
                self.voice
                    .say("Não consegui concluir o pedido. Os detalhes estão no terminal.");
            }
        }
    }

    async fn halt(&mut self, why: &str) -> Value {
        self.voice.barge_in();
        let stop = self.app.emergency_stop().await;
        self.asking = None;
        self.waiting_approvals.clear();
        println!(
            "■ parada de emergência ({why}): {} pedido(s) cancelado(s), {} aprovação(ões) negada(s)",
            stop.cancelled, stop.denied
        );
        json!({ "ok": true, "cancelled": stop.cancelled, "denied": stop.denied })
    }

    /// Uma frase ouvida no microfone. `overlapped`: o Ultron falava enquanto
    /// ela foi gravada.
    async fn heard(&mut self, text: &str, overlapped: bool) {
        if is_noise_transcript(text) {
            return;
        }
        let follow_up = self
            .follow_up_until
            .is_some_and(|until| Instant::now() < until);
        let command = match wake_command(text) {
            Some(command) => command,
            // Sem o nome: só vale logo depois de um "Ultron" sozinho, e nunca
            // se o Ultron falava junto (pode ser a própria voz dele, como o
            // "Sim?" da resposta ao chamado).
            None if follow_up && !overlapped && !self.voice.speaking() => text.trim().to_owned(),
            None => {
                if self.verbose {
                    println!("  (ignorado: {text})");
                }
                return;
            }
        };
        self.follow_up_until = None;
        if is_stop_command(&command) {
            self.halt("pedido por voz").await;
            self.voice.say("Parei.");
            return;
        }
        if self.voice.speaking() {
            self.voice.barge_in();
        }
        if command.is_empty() {
            println!("● chamado: pode falar");
            self.voice.say("Sim?");
            self.follow_up_until = Some(Instant::now() + FOLLOW_UP);
            return;
        }
        if let Err(err) = self.start_turn(&command) {
            println!("  ({err})");
            self.voice
                .say("Ainda estou no pedido anterior. Diga Ultron, para, para cancelar.");
        }
    }

    /// Uma linha digitada no terminal: resposta da aprovação ou pedido.
    async fn typed(&mut self, line: &str) -> bool {
        if let Some((id, _)) = self.asking.take() {
            let yes = matches!(line.to_lowercase().as_str(), "s" | "sim" | "y" | "yes");
            self.app.resolve_approval(id, yes);
            println!("  {}", if yes { "aprovado" } else { "negado" });
            self.ask_next();
            return true;
        }
        match line {
            "" => {}
            "/sair" | "/exit" | "/quit" => return false,
            "/parar" | "/halt" => {
                self.halt("pedido no terminal").await;
            }
            text => {
                if let Err(err) = self.start_turn(text) {
                    println!("  ({err})");
                }
            }
        }
        true
    }

    /// Aprovações novas: perguntadas no terminal ou negadas com aviso.
    fn check_approvals(&mut self) {
        let pending = self.app.pending_approvals();
        let open: HashSet<uuid::Uuid> = pending.iter().map(|a| a.id).collect();
        // Resolvidas por outro caminho (parada de emergência, prazo).
        if let Some((id, deadline)) = self.asking {
            if !open.contains(&id) {
                self.asking = None;
                println!("  (aprovação encerrada)");
                self.ask_next();
            } else if Instant::now() >= deadline {
                self.app.resolve_approval(id, false);
                self.asking = None;
                println!("  sem resposta em {}s: negado", APPROVAL_TIMEOUT.as_secs());
                self.ask_next();
            }
        }
        self.waiting_approvals.retain(|id| open.contains(id));
        for approval in pending {
            if !self.seen_approvals.insert(approval.id) {
                continue;
            }
            println!(
                "⚠ aprovação pedida por {}: {} — {}\n  {}",
                approval.provider_id,
                approval.tool,
                approval.reason,
                short(&approval.input, 300)
            );
            if self.interactive {
                self.waiting_approvals.push_back(approval.id);
                self.voice.say(&format!(
                    "Preciso da sua aprovação no terminal para usar {}.",
                    approval.tool.replace('_', " ")
                ));
            } else {
                self.app.resolve_approval(approval.id, false);
                println!("  negado: sem janela, nada que exige aprovação é aprovado sozinho");
                self.voice.say(&format!(
                    "Precisei de aprovação para usar {} e neguei. Abra o Ultron para aprovar.",
                    approval.tool.replace('_', " ")
                ));
            }
        }
        if self.asking.is_none() {
            self.ask_next();
        }
    }

    fn ask_next(&mut self) {
        if self.asking.is_some() {
            return;
        }
        if let Some(id) = self.waiting_approvals.pop_front() {
            self.asking = Some((id, Instant::now() + APPROVAL_TIMEOUT));
            println!("  Aprovar? [s/N] ");
        }
    }

    fn status(&self) -> Value {
        json!({
            "ok": true,
            "listening": true,
            "pid": std::process::id(),
            "provider": self.provider,
            "session": self.session,
            "microphone": self.mic_name,
            "busy": self.busy,
            "speaking": self.voice.speaking(),
            "pendingApprovals": self.app.pending_approvals().len(),
        })
    }
}

async fn listen(options: Options) -> Result<(), String> {
    let data_dir = options.data_dir.clone();
    if let Some(info) = control::read_lock(&data_dir)
        && control::call(&info, "status", json!({})).await.is_ok()
    {
        return Err(format!(
            "já há um `ultron listen` rodando (pid {}); use `ultron stop` antes",
            info.pid
        ));
    }
    let config = prepare_config(&data_dir)?;
    let app = UltronApp::start(config, &data_dir)
        .await
        .map_err(|e| e.to_string())?;
    let provider = choose_provider(&app, options.provider.as_deref())?;
    ensure_stt(&app).await?;
    let session = app
        .create_session("Voz (sem janela)")
        .await
        .map_err(|e| e.to_string())?
        .id;

    let (audio_tx, mut audio_rx) = mpsc::unbounded_channel::<Vec<f32>>();
    let mic = mic::open(options.device.as_deref(), audio_tx)?;
    let voice = Voice::start(&app, options.quiet);

    // Microfone → frases → texto, em sequência, fora do laço principal.
    // Cada frase leva junto se o Ultron falava enquanto ela foi gravada:
    // sem cancelamento de eco, pode ser a própria voz dele.
    let (utterance_tx, mut utterance_rx) = mpsc::unbounded_channel::<(Vec<f32>, bool)>();
    let rate = mic.rate;
    let speaking = voice.speaking.clone();
    tokio::spawn(async move {
        let mut segmenter = Segmenter::new(rate, WAKE_SILENCE_MS);
        let mut last_spoke: Option<Instant> = None;
        let mut overlapped = false;
        while let Some(block) = audio_rx.recv().await {
            if speaking.load(Ordering::SeqCst) {
                last_spoke = Some(Instant::now());
            }
            // O som sai do alto-falante um pouco depois: conta uma folga.
            let echo = last_spoke.is_some_and(|t| t.elapsed() < ECHO_TAIL);
            let was_speaking = segmenter.speaking();
            let done = segmenter.push(&block);
            if !was_speaking && !segmenter.speaking() && done.is_empty() {
                overlapped = echo;
            } else {
                overlapped |= echo;
            }
            for utterance in done {
                let _ = utterance_tx.send((utterance, overlapped));
                overlapped = false;
            }
        }
    });
    let (heard_tx, mut heard_rx) = mpsc::unbounded_channel::<(String, bool)>();
    {
        let app = app.clone();
        tokio::spawn(async move {
            while let Some((utterance, overlapped)) = utterance_rx.recv().await {
                match app
                    .transcribe_ambient(to_clip(&utterance, TARGET_RATE))
                    .await
                {
                    Ok(text) => {
                        let _ = heard_tx.send((text, overlapped));
                    }
                    Err(err) => {
                        let err = err.to_string();
                        // Frase só de ruído: o STT recusa antes do whisper.
                        if !err.contains("ruído") && !err.contains("vazio") {
                            eprintln!("ultron: transcrição: {err}");
                        }
                    }
                }
            }
        });
    }

    let (control_tx, mut control_rx) = mpsc::channel::<ControlRequest>(16);
    let _lock = control::serve(&data_dir, control_tx).await?;
    let mut lines = stdin_lines();
    let (turn_tx, mut turn_rx) = mpsc::unbounded_channel();
    let mut listener = Listener {
        app: app.clone(),
        voice: voice.clone(),
        provider: provider.clone(),
        session,
        mic_name: mic.name.clone(),
        verbose: options.verbose,
        interactive: lines.is_some(),
        busy: false,
        follow_up_until: None,
        seen_approvals: HashSet::new(),
        waiting_approvals: VecDeque::new(),
        asking: None,
        turn_tx,
    };

    println!(
        "Ultron ouvindo  ·  cérebro: {provider}  ·  microfone: {}",
        mic.name
    );
    println!("Diga \"Ultron, <pedido>\". \"Ultron, para\" interrompe tudo. Ctrl+C encerra.");
    if listener.interactive {
        println!("Também dá para digitar o pedido aqui (/parar, /sair).");
    }
    if let Some(p) = app.status().providers.iter().find(|p| p.id == provider) {
        println!("{}: {}", p.name, p.detail);
    }
    println!("Dados em {}", data_dir.display());
    // Sem "Ultron" no começo: o microfone ouve a própria fala.
    voice.say("Estou ouvindo.");

    let mut tick = tokio::time::interval(Duration::from_millis(400));
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            Some((text, overlapped)) = heard_rx.recv() => listener.heard(&text, overlapped).await,
            Some(result) = turn_rx.recv() => listener.turn_done(result),
            Some(line) = async {
                match lines.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if !listener.typed(&line).await {
                    break;
                }
            }
            Some((request, reply)) = control_rx.recv() => {
                let (value, stop) = match request {
                    Control::Status => (listener.status(), false),
                    Control::Say(text) => (
                        match listener.start_turn(&text) {
                            Ok(()) => json!({ "ok": true }),
                            Err(err) => json!({ "ok": false, "error": err }),
                        },
                        false,
                    ),
                    Control::Halt => (listener.halt("ultron halt").await, false),
                    Control::Stop => (listener.halt("ultron stop").await, true),
                };
                let _ = reply.send(value);
                if stop {
                    break;
                }
            }
            _ = tick.tick() => listener.check_approvals(),
        }
    }

    println!("encerrando...");
    listener.voice.barge_in();
    app.emergency_stop().await;
    drop(mic);
    drop(_lock);
    let _ = tokio::time::timeout(Duration::from_secs(5), app.shutdown()).await;
    Ok(())
}
