//! VAD, STT e métrica WER para validação em PT-BR (TDD.md, Fase 8).

use std::collections::VecDeque;
use std::sync::Mutex;

use crate::error::VoiceError;

pub const DEFAULT_MAX_AUDIO_SECS: u64 = 60;
pub const DEFAULT_VAD_THRESHOLD: i16 = 500;

/// Clipe de áudio PCM 16-bit mono.
#[derive(Debug, Clone)]
pub struct AudioClip {
    pub samples: Vec<i16>,
    pub sample_rate_hz: u32,
    /// Indica se o áudio veio de microfone aberto/ambiente (e não push-to-talk explícito).
    pub is_ambient: bool,
}

impl AudioClip {
    pub fn speech(sample_rate_hz: u32, duration_ms: u64, amplitude: i16) -> Self {
        let count = ((u64::from(sample_rate_hz) * duration_ms) / 1000) as usize;
        let samples = (0..count)
            .map(|i| if i % 2 == 0 { amplitude } else { -amplitude })
            .collect();
        Self {
            samples,
            sample_rate_hz,
            is_ambient: false,
        }
    }

    pub fn duration_secs(&self) -> u64 {
        if self.sample_rate_hz == 0 {
            return 0;
        }
        (self.samples.len() as u64) / u64::from(self.sample_rate_hz)
    }
}

/// Valida o áudio com VAD (vazio, ruído abaixo do limiar e áudio longo).
pub fn validate_audio_vad(
    clip: &AudioClip,
    threshold: i16,
    max_secs: u64,
) -> Result<(), VoiceError> {
    if clip.samples.is_empty() || clip.sample_rate_hz == 0 {
        return Err(VoiceError::EmptyAudio);
    }
    if clip.duration_secs() > max_secs {
        return Err(VoiceError::AudioTooLong { max_secs });
    }
    let peak = clip
        .samples
        .iter()
        .map(|s| s.saturating_abs())
        .max()
        .unwrap_or(0);
    if peak < threshold {
        return Err(VoiceError::NoiseOnly);
    }
    Ok(())
}

/// Porta STT (real: whisper.cpp; fake: `ScriptedStt`).
pub trait SttEngine: Send + Sync + std::fmt::Debug {
    fn transcribe(&self, clip: &AudioClip) -> Result<String, VoiceError>;
}

/// Fake determinístico de `SttEngine` que aplica VAD antes de devolver a
/// transcrição programada.
#[derive(Debug)]
pub struct ScriptedStt {
    threshold: i16,
    max_secs: u64,
    transcripts: Mutex<VecDeque<String>>,
}

impl Default for ScriptedStt {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptedStt {
    pub fn new() -> Self {
        Self {
            threshold: DEFAULT_VAD_THRESHOLD,
            max_secs: DEFAULT_MAX_AUDIO_SECS,
            transcripts: Mutex::new(VecDeque::new()),
        }
    }

    pub fn push_transcript(&self, text: impl Into<String>) {
        self.transcripts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(text.into());
    }
}

impl SttEngine for ScriptedStt {
    fn transcribe(&self, clip: &AudioClip) -> Result<String, VoiceError> {
        validate_audio_vad(clip, self.threshold, self.max_secs)?;
        self.transcripts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .ok_or_else(|| VoiceError::Stt("sem transcrições programadas".to_owned()))
    }
}

/// Calcula a Taxa de Erro de Palavras (WER) entre referência e hipótese em PT-BR
/// (case-insensitive, ignorando pontuação simples).
pub fn word_error_rate(reference: &str, hypothesis: &str) -> f64 {
    let ref_words = tokenize_words(reference);
    let hyp_words = tokenize_words(hypothesis);
    if ref_words.is_empty() {
        return if hyp_words.is_empty() { 0.0 } else { 1.0 };
    }

    let n = ref_words.len();
    let m = hyp_words.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }

    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(ref_words[i - 1] != hyp_words[j - 1]);
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }
    dp[n][m] as f64 / n as f64
}

fn tokenize_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}
