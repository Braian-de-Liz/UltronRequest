use thiserror::Error;

use crate::ptt::{PttEvent, PttState};

#[derive(Debug, Error)]
pub enum VoiceError {
    #[error("transição push-to-talk inválida: {from:?} + {event:?}")]
    InvalidPttTransition { from: PttState, event: PttEvent },
    #[error("áudio vazio")]
    EmptyAudio,
    #[error("apenas ruído de fundo detectado pelo VAD")]
    NoiseOnly,
    #[error("áudio excede a duração máxima permitida ({max_secs}s)")]
    AudioTooLong { max_secs: u64 },
    #[error("erro no motor STT: {0}")]
    Stt(String),
    #[error("voz solicitada indisponível: {0}")]
    VoiceUnavailable(String),
    #[error("envio remoto de áudio de referência negado sem aprovação explícita")]
    RemoteUploadDenied,
    #[error("ação de L2 ou superior nunca pode ser confirmada apenas por voz de áudio ambiente")]
    AmbientVoiceCannotConfirmApproval,
    #[error(
        "nenhuma aprovação pendente para esta chamada: a voz só confirma ações que aguardam aprovação"
    )]
    NoPendingApproval,
    #[error("fala interrompida")]
    Interrupted,
    #[error("perfil de voz não encontrado: {0}")]
    ProfileNotFound(String),
    #[error("erro de I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("erro de serialização: {0}")]
    Json(#[from] serde_json::Error),
}
