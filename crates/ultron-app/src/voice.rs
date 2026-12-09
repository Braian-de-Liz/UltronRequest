//! Voz de verdade, usando o crate `ultron-voice`.
//!
//! - Microfone: a interface grava WAV PCM 16-bit e envia ao app.
//! - VAD: `validate_audio_vad` rejeita silêncio, ruído e áudio longo antes
//!   de gastar tempo com transcrição.
//! - STT: comando externo configurável (ex.: `whisper-cli` do whisper.cpp),
//!   que recebe o WAV em `{input}` e escreve o texto no stdout.
//! - TTS: comando externo por frase (`espeak-ng`, `say`, PowerShell), tocado
//!   pelo `TtsPlayer` com barge-in: falar de novo interrompe a fala. A frase
//!   vai em `{text}` e também na variável `ULTRON_TTS_TEXT` (o PowerShell
//!   ignora argumentos depois de `-Command`, então lê a variável).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Variável com a frase a falar, para comandos que não recebem argumentos.
pub const TTS_TEXT_ENV: &str = "ULTRON_TTS_TEXT";

/// Sem janela de console piscando a cada frase no Windows.
fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

use ultron_voice::{
    AudioClip, DEFAULT_MAX_AUDIO_SECS, DEFAULT_VAD_THRESHOLD, SttEngine, TtsEngine, TtsPlayer,
    VoiceError, validate_audio_vad,
};

/// Lê um WAV PCM 16-bit (mono ou estéreo, que vira mono).
pub fn decode_wav(bytes: &[u8]) -> Result<AudioClip, VoiceError> {
    let bad = |why: &str| VoiceError::Stt(format!("WAV inválido: {why}"));
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("cabeçalho RIFF/WAVE ausente"));
    }
    let mut pos = 12;
    let mut channels = 0u16;
    let mut rate = 0u32;
    let mut bits = 0u16;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        let body = &bytes[body_start..body_end];
        if id == b"fmt " {
            if body.len() < 16 {
                return Err(bad("bloco fmt curto"));
            }
            let format = u16::from_le_bytes([body[0], body[1]]);
            if format != 1 {
                return Err(bad("só PCM é aceito"));
            }
            channels = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            data = Some(body);
        }
        pos = body_start + size + (size & 1);
    }
    let data = data.ok_or_else(|| bad("bloco data ausente"))?;
    if bits != 16 || channels == 0 || rate == 0 {
        return Err(bad("esperado PCM 16-bit"));
    }
    let frame = usize::from(channels) * 2;
    let samples = data
        .chunks_exact(frame)
        .map(|f| {
            let sum: i32 = f
                .chunks_exact(2)
                .map(|s| i32::from(i16::from_le_bytes([s[0], s[1]])))
                .sum();
            (sum / i32::from(channels)) as i16
        })
        .collect();
    Ok(AudioClip {
        samples,
        sample_rate_hz: rate,
        // Veio do botão Push-to-Talk: nunca é áudio ambiente.
        is_ambient: false,
    })
}

/// Escreve um WAV PCM 16-bit mono.
pub fn encode_wav(clip: &AudioClip) -> Vec<u8> {
    let data_len = (clip.samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&clip.sample_rate_hz.to_le_bytes());
    out.extend_from_slice(&(clip.sample_rate_hz * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in &clip.samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// STT por comando externo.
#[derive(Debug, Clone)]
pub struct CommandStt {
    command: Vec<String>,
    scratch: PathBuf,
}

impl CommandStt {
    pub fn new(command: Vec<String>, scratch: PathBuf) -> Self {
        Self { command, scratch }
    }
}

impl SttEngine for CommandStt {
    fn transcribe(&self, clip: &AudioClip) -> Result<String, VoiceError> {
        validate_audio_vad(clip, DEFAULT_VAD_THRESHOLD, DEFAULT_MAX_AUDIO_SECS)?;
        let (program, args) = self
            .command
            .split_first()
            .ok_or_else(|| VoiceError::Stt(String::from("comando de STT vazio")))?;
        std::fs::create_dir_all(&self.scratch)?;
        let input = self
            .scratch
            .join(format!("ptt-{}.wav", uuid::Uuid::now_v7().simple()));
        std::fs::File::create(&input)?.write_all(&encode_wav(clip))?;
        let input_str = input.to_string_lossy().into_owned();
        let output = quiet(
            Command::new(program).args(args.iter().map(|a| a.replace("{input}", &input_str))),
        )
        .stdin(Stdio::null())
        .output();
        let _ = std::fs::remove_file(&input);
        let output = output.map_err(|e| VoiceError::Stt(format!("{program}: {e}")))?;
        if !output.status.success() {
            return Err(VoiceError::Stt(format!(
                "{program} falhou: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(text)
    }
}

/// TTS por comando externo, uma frase por vez, interrompível.
#[derive(Debug, Default)]
pub struct CommandTts {
    command: Vec<String>,
    current: Mutex<Option<Child>>,
    interrupted: AtomicBool,
}

impl CommandTts {
    pub fn new(command: Vec<String>) -> Self {
        Self {
            command,
            current: Mutex::new(None),
            interrupted: AtomicBool::new(false),
        }
    }

    /// Barge-in: corta a frase atual e as seguintes.
    pub fn interrupt(&self) {
        self.interrupted.store(true, Ordering::SeqCst);
        if let Some(child) = self
            .current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = child.kill();
        }
    }

    fn reset(&self) {
        self.interrupted.store(false, Ordering::SeqCst);
    }
}

impl TtsEngine for CommandTts {
    fn synthesize(&self, _voice: &str, sentence: &str) -> Result<Vec<u8>, VoiceError> {
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(VoiceError::Interrupted);
        }
        let (program, args) = self
            .command
            .split_first()
            .ok_or_else(|| VoiceError::VoiceUnavailable(String::from("comando de TTS vazio")))?;
        let child = quiet(
            Command::new(program)
                .args(args.iter().map(|a| a.replace("{text}", sentence)))
                .env(TTS_TEXT_ENV, sentence),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| VoiceError::VoiceUnavailable(format!("{program}: {e}")))?;
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        let status = loop {
            let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
            let Some(child) = guard.as_mut() else {
                break None;
            };
            match child.try_wait()? {
                Some(status) => break Some(status),
                None => {
                    drop(guard);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        };
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if self.interrupted.load(Ordering::SeqCst) {
            return Err(VoiceError::Interrupted);
        }
        match status {
            Some(s) if s.success() => Ok(Vec::new()),
            _ => Err(VoiceError::VoiceUnavailable(format!("{program} falhou"))),
        }
    }
}

/// Fala o texto inteiro (bloqueante). Devolve quantas frases foram ditas e se
/// houve interrupção.
pub fn speak_blocking(tts: &Arc<CommandTts>, text: &str) -> Result<(usize, bool), VoiceError> {
    tts.reset();
    let player = TtsPlayer::new(tts.as_ref(), "pt-BR");
    match player.speak(text) {
        Ok(report) => Ok((report.sentences_spoken, report.interrupted)),
        Err(VoiceError::Interrupted) => Ok((0, true)),
        Err(err) => Err(err),
    }
}

/// Comando de TTS disponível neste sistema, se houver.
pub fn detect_tts() -> Option<Vec<String>> {
    let has = |p: &str| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(p).is_file()))
    };
    if cfg!(target_os = "macos") && has("say") {
        return Some(vec![
            "say".into(),
            "-v".into(),
            "Luciana".into(),
            "{text}".into(),
        ]);
    }
    if cfg!(target_os = "windows") {
        return Some(windows_tts_command());
    }
    for p in ["espeak-ng", "espeak"] {
        if has(p) {
            return Some(vec![p.into(), "-v".into(), "pt-br".into(), "{text}".into()]);
        }
    }
    None
}

/// Voz do Windows (SAPI): prefere uma voz pt-BR instalada (Maria, Daniel...)
/// e fala um pouco mais rápido que o padrão. A frase vem de
/// `ULTRON_TTS_TEXT`: com `-Command`, o PowerShell junta os argumentos
/// seguintes ao script em vez de entregá-los em `$args`.
pub fn windows_tts_command() -> Vec<String> {
    let script = format!(
        "Add-Type -AssemblyName System.Speech; \
         $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
         $v = $s.GetInstalledVoices() | Where-Object {{ $_.Enabled -and $_.VoiceInfo.Culture.Name -eq 'pt-BR' }} | Select-Object -First 1; \
         if ($v) {{ $s.SelectVoice($v.VoiceInfo.Name) }}; \
         $s.Rate = 1; \
         $s.Speak($env:{TTS_TEXT_ENV})"
    );
    vec![
        "powershell".into(),
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-Command".into(),
        script,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_roundtrip_and_stereo_downmix() {
        let clip = AudioClip::speech(16_000, 500, 3000);
        let back = decode_wav(&encode_wav(&clip)).unwrap();
        assert_eq!(back.samples, clip.samples);
        assert_eq!(back.sample_rate_hz, 16_000);
        assert!(!back.is_ambient);

        // Estéreo: L=1000, R=3000 → 2000.
        let mut wav = encode_wav(&AudioClip {
            samples: vec![1000, 3000],
            sample_rate_hz: 8000,
            is_ambient: false,
        });
        wav[22] = 2; // canais
        let mono = decode_wav(&wav).unwrap();
        assert_eq!(mono.samples, vec![2000]);
        assert!(decode_wav(b"nada").is_err());
    }

    #[test]
    fn silence_never_reaches_the_stt_command() {
        let stt = CommandStt::new(vec!["/nao/existe".into()], std::env::temp_dir());
        let silent = AudioClip {
            samples: vec![0; 16_000],
            sample_rate_hz: 16_000,
            is_ambient: false,
        };
        assert!(matches!(
            stt.transcribe(&silent),
            Err(VoiceError::NoiseOnly)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn stt_command_receives_the_wav_and_returns_stdout() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("stt.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\ntest -s \"$1\" && echo '  abra o projeto  '\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let stt = CommandStt::new(
            vec![script.to_string_lossy().into_owned(), "{input}".into()],
            dir.path().join("tmp"),
        );
        let text = stt
            .transcribe(&AudioClip::speech(16_000, 300, 4000))
            .unwrap();
        assert_eq!(text, "abra o projeto");
        // O WAV temporário é apagado.
        assert_eq!(
            std::fs::read_dir(dir.path().join("tmp")).unwrap().count(),
            0
        );
    }

    #[test]
    fn windows_voice_reads_the_sentence_from_the_environment() {
        let cmd = windows_tts_command();
        let script = cmd.last().unwrap();
        assert!(script.contains("$env:ULTRON_TTS_TEXT"));
        assert!(!script.contains("$args"));
        assert!(!cmd.iter().any(|a| a.contains("{text}")));
    }

    #[cfg(unix)]
    #[test]
    fn tts_sentence_also_arrives_in_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let tts = Arc::new(CommandTts::new(vec![
            "sh".into(),
            "-c".into(),
            format!("echo \"$ULTRON_TTS_TEXT\" >> {}", log.display()),
        ]));
        speak_blocking(&tts, "Olá, mundo.").unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "Olá, mundo.");
    }

    #[cfg(unix)]
    #[test]
    fn tts_speaks_each_sentence_and_barge_in_stops_it() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = dir.path().join("tts.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\necho \"$1\" >> {}\nsleep 0.05\n", log.display()),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tts = Arc::new(CommandTts::new(vec![
            script.to_string_lossy().into_owned(),
            "{text}".into(),
        ]));
        let (spoken, interrupted) = speak_blocking(&tts, "Primeira frase. Segunda frase.").unwrap();
        assert_eq!((spoken, interrupted), (2, false));
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 2);

        let t = tts.clone();
        let handle = std::thread::spawn(move || {
            speak_blocking(&t, "Um. Dois. Três. Quatro. Cinco. Seis. Sete. Oito.")
        });
        std::thread::sleep(std::time::Duration::from_millis(80));
        tts.interrupt();
        let (_, interrupted) = handle.join().unwrap().unwrap();
        assert!(interrupted);
        assert!(std::fs::read_to_string(&log).unwrap().lines().count() < 10);
    }
}
