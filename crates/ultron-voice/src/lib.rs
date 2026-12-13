//! Voice Interface do Ultron (Plano Diretor; TDD.md, Fase 8 — FR-021, FR-022).

mod error;
pub mod listen;
mod pipeline;
mod profiles;
mod ptt;
mod stt;
mod tts;

pub use error::VoiceError;
pub use pipeline::{VoiceCommandOutcome, confirm_l2_approval_by_voice, route_voice_command};
pub use profiles::{VoiceProfile, VoiceProfileStore, authorize_reference_audio_upload};
pub use ptt::{PttEvent, PttState, PushToTalk};
pub use stt::{
    AudioClip, DEFAULT_MAX_AUDIO_SECS, DEFAULT_VAD_THRESHOLD, ScriptedStt, SttEngine,
    validate_audio_vad, word_error_rate,
};
pub use tts::{
    FALLBACK_VOICE, PlaybackReport, RecordingTts, TtsEngine, TtsPlayer, split_sentences,
};
