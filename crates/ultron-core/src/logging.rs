//! Logs estruturados em JSON (NFR-004).

use tracing::Subscriber;
use tracing_subscriber::fmt::MakeWriter;

/// Subscriber JSON escrevendo em `writer`. Campos dos eventos e spans
/// (por exemplo `correlation_id`) aparecem como chaves do JSON.
pub fn json_subscriber<W>(writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::fmt()
        .json()
        .with_current_span(true)
        .with_span_list(false)
        .with_writer(writer)
        .finish()
}

/// Instala o subscriber JSON em stdout como padrão global.
/// Retorna `false` se já havia um instalado.
pub fn init() -> bool {
    tracing::subscriber::set_global_default(json_subscriber(std::io::stdout)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Secret;
    use std::io;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Buffer;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn capture(f: impl FnOnce()) -> String {
        let buffer = Buffer::default();
        tracing::subscriber::with_default(json_subscriber(buffer.clone()), f);
        String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn log_lines_are_json_with_structured_fields() {
        let out = capture(|| {
            let span = tracing::info_span!("task", correlation_id = "c-1");
            let _guard = span.enter();
            tracing::info!(session_id = "s-1", "sessão criada");
        });
        let line: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(line["fields"]["session_id"], "s-1");
        assert_eq!(line["fields"]["message"], "sessão criada");
        assert_eq!(line["span"]["correlation_id"], "c-1");
        assert_eq!(line["level"], "INFO");
    }

    #[test]
    fn secret_bait_never_reaches_the_log() {
        const BAIT: &str = "sk-ant-ISCA-0123456789";
        let key = Secret::new(BAIT.to_string());
        let out = capture(|| {
            tracing::info!(api_key = ?key, "provedor configurado");
            tracing::warn!(api_key = %key, "falha de autenticação");
            tracing::error!("erro com {:?}", key);
        });
        assert_eq!(out.lines().count(), 3);
        assert!(!out.contains(BAIT), "segredo vazou no log: {out}");
    }
}
