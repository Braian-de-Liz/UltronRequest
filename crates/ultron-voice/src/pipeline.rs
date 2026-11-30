//! Pipeline de comando por voz e invariante do Cenário Crítico 11 (TDD.md, Fase 8).
//!
//! Comandos transcritos de voz passam pelo mesmo caminho de entrada do texto e
//! pelo `PolicyEngine`. Ações de L2 ou superior nunca podem ser confirmadas
//! apenas por voz reconhecida de áudio ambiente.

use chrono::{DateTime, Duration, Utc};
use ultron_security::{AuditSink, PolicyDecision, PolicyEngine, PolicyRequest, ToolCall};
use uuid::Uuid;

use crate::error::VoiceError;
use crate::stt::{AudioClip, SttEngine};

/// Resultado do roteamento de um comando por voz através do Policy Engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceCommandOutcome {
    pub transcript: String,
    pub decision: PolicyDecision,
    pub from_ambient_audio: bool,
}

/// Transcreve o áudio com `stt` e avalia a chamada resultante no `PolicyEngine`
/// usando o mesmo contrato de entrada que comandos de texto.
pub fn route_voice_command<S: SttEngine, A: AuditSink>(
    stt: &S,
    policy: &mut PolicyEngine<A>,
    clip: &AudioClip,
    call: ToolCall,
    now: DateTime<Utc>,
) -> Result<VoiceCommandOutcome, VoiceError> {
    let transcript = stt.transcribe(clip)?;
    let request = PolicyRequest::parse(call).map_err(|e| VoiceError::Stt(e.to_string()))?;

    let decision = policy.decide(&request, now);
    Ok(VoiceCommandOutcome {
        transcript,
        decision,
        from_ambient_audio: clip.is_ambient,
    })
}

/// Cenário Crítico 11: tenta confirmar por voz uma aprovação pendente.
///
/// Se o áudio for ambiente (`is_ambient_audio = true`), a confirmação é sempre
/// rejeitada com `VoiceError::AmbientVoiceCannotConfirmApproval`.
///
/// A voz só confirma o que já foi pedido ao humano: a chamada precisa estar
/// aguardando aprovação no `PolicyEngine` (última decisão `RequireApproval`).
/// Ações negadas (L3, sem regra, perfil Observer) ou que nunca foram
/// avaliadas resultam em `VoiceError::NoPendingApproval`.
pub fn confirm_l2_approval_by_voice<A: AuditSink>(
    policy: &mut PolicyEngine<A>,
    request: &PolicyRequest,
    approval_id: Uuid,
    is_ambient_audio: bool,
    now: DateTime<Utc>,
    ttl: Duration,
) -> Result<(), VoiceError> {
    if is_ambient_audio {
        return Err(VoiceError::AmbientVoiceCannotConfirmApproval);
    }
    policy
        .grant_pending_approval(request, approval_id, now, ttl)
        .map(|_| ())
        .ok_or(VoiceError::NoPendingApproval)
}
