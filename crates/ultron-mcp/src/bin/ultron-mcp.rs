//! Binário do MCP Server local.
//!
//! Uso:
//! `ultron-mcp --db <caminho do SQLite> --project <nome> [--allow tool1,tool2]`
//!
//! Sem `--allow`, nenhuma ferramenta é exposta (negação por padrão). O
//! protocolo usa stdin/stdout; mensagens de erro vão para stderr, para não
//! corromper o stream JSON-RPC.

use std::path::PathBuf;

use ultron_mcp::{McpServer, ProjectScope};
use ultron_storage::Store;

struct Args {
    db: PathBuf,
    project: String,
    allow: Vec<String>,
}

impl Args {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut db = None;
        let mut project = String::from("default");
        let mut allow = Vec::new();
        let mut args = args.into_iter();

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--db" => {
                    db = Some(PathBuf::from(args.next().ok_or("--db exige um caminho")?));
                }
                "--project" => {
                    project = args.next().ok_or("--project exige um nome")?;
                }
                "--allow" => {
                    let value = args.next().ok_or("--allow exige uma lista")?;
                    allow.extend(
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .map(str::to_owned),
                    );
                }
                "--help" | "-h" => return Err(usage()),
                other => return Err(format!("argumento desconhecido: {other}\n{}", usage())),
            }
        }

        Ok(Self {
            db: db.ok_or_else(|| format!("--db é obrigatório\n{}", usage()))?,
            project,
            allow,
        })
    }
}

fn usage() -> String {
    String::from("uso: ultron-mcp --db <arquivo.sqlite> [--project <nome>] [--allow <tool1,tool2>]")
}

#[tokio::main]
async fn main() {
    if let Err(message) = run().await {
        eprintln!("ultron-mcp: {message}");
        std::process::exit(2);
    }
}

async fn run() -> Result<(), String> {
    let args = Args::parse(std::env::args().skip(1))?;
    let store = Store::open(&args.db)
        .await
        .map_err(|err| format!("não foi possível abrir {}: {err}", args.db.display()))?;
    let server = McpServer::new(store, ProjectScope::new(args.project, args.allow));
    server
        .serve(tokio::io::stdin(), tokio::io::stdout())
        .await
        .map_err(|err| format!("falha no transporte stdio: {err}"))
}
