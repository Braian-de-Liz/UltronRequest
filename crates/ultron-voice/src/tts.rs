//! TTS por sentença, interrupção imediata (barge-in) e fallback automático
//! quando a voz solicitada está indisponível (TDD.md, Fase 8).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::VoiceError;

pub const FALLBACK_VOICE: &str = "system-fallback";

/// Abreviações que terminam em ponto sem encerrar a frase.
const ABBREVIATIONS: &[&str] = &[
    "dr", "dra", "sr", "sra", "srta", "prof", "profa", "ex", "etc", "vs", "obs", "pág", "nº", "av",
    "jr", "eng", "adv",
];

/// Divide um texto em sentenças para síntese incremental de baixa latência.
///
/// Uma frase só termina em `.`, `!` ou `?` seguidos de espaço (ou do fim do
/// texto): `plano.md`, `github.com`, `R$ 1.500,00` e `v2.0` não são cortados.
/// Pontuação repetida (`...`, `!!!`) fica junta e abreviações comuns
/// (`Dr.`, `Sr.`, `ex.`) não encerram a frase.
pub fn split_sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        current.push(ch);
        if matches!(ch, '.' | '!' | '?') {
            // Junta pontuação seguida ("...", "?!").
            while i + 1 < chars.len() && matches!(chars[i + 1], '.' | '!' | '?') {
                i += 1;
                current.push(chars[i]);
            }
            let at_boundary = i + 1 >= chars.len() || chars[i + 1].is_whitespace();
            let last_word = current
                .trim_end_matches(['.', '!', '?'])
                .rsplit(|c: char| c.is_whitespace() || c == '(')
                .next()
                .unwrap_or("")
                .to_lowercase();
            let is_abbreviation = ch == '.' && ABBREVIATIONS.contains(&last_word.as_str());
            if at_boundary && !is_abbreviation {
                let trimmed = current.trim();
                if trimmed.chars().any(char::is_alphanumeric) {
                    out.push(trimmed.to_owned());
                }
                current.clear();
            }
        }
        i += 1;
    }
    let tail = current.trim();
    if tail.chars().any(char::is_alphanumeric) {
        out.push(tail.to_owned());
    }
    out
}

/// Porta TTS (real: Voice Studio / sistema; fake: `RecordingTts`).
pub trait TtsEngine: Send + Sync + std::fmt::Debug {
    fn synthesize(&self, voice: &str, sentence: &str) -> Result<Vec<u8>, VoiceError>;
}

/// Fake determinístico de `TtsEngine` que registra cada sentença sintetizada
/// e pode simular uma voz indisponível.
#[derive(Debug, Default)]
pub struct RecordingTts {
    unavailable_voices: Mutex<Vec<String>>,
    spoken: Mutex<Vec<(String, String)>>,
}

impl RecordingTts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mark_unavailable(&self, voice: impl Into<String>) {
        self.unavailable_voices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(voice.into());
    }

    pub fn spoken(&self) -> Vec<(String, String)> {
        self.spoken
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl TtsEngine for RecordingTts {
    fn synthesize(&self, voice: &str, sentence: &str) -> Result<Vec<u8>, VoiceError> {
        let is_down = self
            .unavailable_voices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|v| v == voice);
        if is_down {
            return Err(VoiceError::VoiceUnavailable(voice.to_owned()));
        }
        self.spoken
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((voice.to_owned(), sentence.to_owned()));
        Ok(sentence.as_bytes().to_vec())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackReport {
    pub sentences_spoken: usize,
    pub used_fallback: bool,
    pub interrupted: bool,
}

/// Reprodutor TTS por sentença com suporte a barge-in (interrupção imediata) e
/// fallback automático para `FALLBACK_VOICE`.
#[derive(Debug)]
pub struct TtsPlayer<'a, T: TtsEngine> {
    engine: &'a T,
    preferred_voice: String,
    interrupt_flag: AtomicBool,
}

impl<'a, T: TtsEngine> TtsPlayer<'a, T> {
    pub fn new(engine: &'a T, preferred_voice: impl Into<String>) -> Self {
        Self {
            engine,
            preferred_voice: preferred_voice.into(),
            interrupt_flag: AtomicBool::new(false),
        }
    }

    /// Interrompe imediatamente a reprodução atual (ex.: usuário começou a falar).
    pub fn barge_in(&self) {
        self.interrupt_flag.store(true, Ordering::SeqCst);
    }

    /// Reproduz o texto sentença por sentença, chamando `on_sentence` após cada
    /// uma (permite simular barge-in no meio da fala em testes determinísticos).
    pub fn speak_with_hook<F>(
        &self,
        text: &str,
        mut on_sentence: F,
    ) -> Result<PlaybackReport, VoiceError>
    where
        F: FnMut(usize, &Self),
    {
        self.interrupt_flag.store(false, Ordering::SeqCst);
        let sentences = split_sentences(text);
        let mut sentences_spoken = 0usize;
        let mut used_fallback = false;
        let mut interrupted = false;

        for (idx, sentence) in sentences.iter().enumerate() {
            if self.interrupt_flag.load(Ordering::SeqCst) {
                interrupted = true;
                break;
            }
            match self.engine.synthesize(&self.preferred_voice, sentence) {
                Ok(_) => {}
                Err(VoiceError::VoiceUnavailable(_)) => {
                    self.engine.synthesize(FALLBACK_VOICE, sentence)?;
                    used_fallback = true;
                }
                Err(err) => return Err(err),
            }
            sentences_spoken += 1;
            on_sentence(idx, self);
        }

        Ok(PlaybackReport {
            sentences_spoken,
            used_fallback,
            interrupted,
        })
    }

    pub fn speak(&self, text: &str) -> Result<PlaybackReport, VoiceError> {
        self.speak_with_hook(text, |_, _| {})
    }
}
