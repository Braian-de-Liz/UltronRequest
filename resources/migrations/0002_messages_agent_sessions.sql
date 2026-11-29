-- 0002: mensagens das conversas e vínculo com sessões de agentes.

CREATE TABLE messages (
    id          TEXT PRIMARY KEY NOT NULL,
    session_id  TEXT NOT NULL REFERENCES sessions (id),
    role        TEXT NOT NULL,
    content     TEXT NOT NULL,
    created_at  TEXT NOT NULL
) STRICT;

CREATE INDEX messages_by_session ON messages (session_id, created_at, id);

-- Sessão aberta em um provedor de agente para uma sessão do Ultron.
-- provider_session_id permite retomar após reinício do Core.
CREATE TABLE agent_sessions (
    session_id           TEXT NOT NULL REFERENCES sessions (id),
    provider_id          TEXT NOT NULL,
    provider_session_id  TEXT NOT NULL,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL,
    PRIMARY KEY (session_id, provider_id)
) STRICT;
