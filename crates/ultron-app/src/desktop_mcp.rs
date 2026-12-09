//! Operador do sistema para agentes externos (Claude Code) pelo MCP do Ultron.
//!
//! As mesmas ferramentas do motor Nativo (`list_windows`, `press_keys`,
//! `screenshot`...) viram `mcp__ultron__<nome>` no Claude Code. A política é
//! aplicada pelo `ultron-hook` antes de cada chamada, com os mesmos níveis
//! de risco do Nativo (`claude_tool_rules`): digitar, clicar, teclar e abrir
//! programa passam pelo modal de aprovação.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};
use ultron_mcp::{Tool, ToolError, ToolOutput, ToolSpec};

use crate::tools::{
    AppTools, CLICK_ELEMENT, FOCUS_WINDOW, LAUNCH_APP, LIST_PROCESSES, LIST_WINDOWS, PRESS_KEYS,
    SCREENSHOT, TYPE_TEXT,
};

/// Ferramentas de desktop oferecidas por MCP.
pub const DESKTOP_MCP_TOOLS: [&str; 8] = [
    LIST_WINDOWS,
    LIST_PROCESSES,
    FOCUS_WINDOW,
    LAUNCH_APP,
    TYPE_TEXT,
    CLICK_ELEMENT,
    PRESS_KEYS,
    SCREENSHOT,
];

struct McpDesktopTool {
    tools: AppTools,
    name: &'static str,
    description: &'static str,
    schema: Value,
}

/// Uma ferramenta MCP por ferramenta de desktop. Todas compartilham o mesmo
/// `AppTools`, para `click_element` converter coordenadas da última captura.
pub fn desktop_mcp_tools(tools: &AppTools) -> Vec<Arc<dyn Tool>> {
    tools
        .tool_definitions()
        .into_iter()
        .filter_map(|def| {
            let name = DESKTOP_MCP_TOOLS.iter().copied().find(|n| *n == def.name)?;
            // Criadas uma vez ao subir o app: o texto vive enquanto ele vive.
            let description: &'static str = Box::leak(def.description.into_boxed_str());
            let mut schema = def.input_schema;
            if let Some(obj) = schema.as_object_mut() {
                obj.entry("properties").or_insert_with(|| json!({}));
            }
            Some(Arc::new(McpDesktopTool {
                tools: tools.clone(),
                name,
                description,
                schema,
            }) as Arc<dyn Tool>)
        })
        .collect()
}

#[async_trait]
impl Tool for McpDesktopTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name,
            description: self.description,
            input_schema: self.schema.clone(),
            output_schema: json!({ "type": "object" }),
        }
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        let tools = self.tools.clone();
        let name = self.name;
        tokio::task::spawn_blocking(move || {
            if name == SCREENSHOT {
                let (text, image) = tools.screenshot(&args).map_err(ToolError::Failed)?;
                Ok(ToolOutput::new(json!({ "result": text }))
                    .with_image(image.media_type, image.data))
            } else {
                tools
                    .call_text(name, &args)
                    .map(|text| ToolOutput::new(json!({ "result": text })))
                    .map_err(ToolError::Failed)
            }
        })
        .await
        .map_err(|e| ToolError::Failed(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ultron_desktop::FakeOsOperator;

    #[tokio::test]
    async fn desktop_tools_reach_the_os_operator() {
        let os = Arc::new(FakeOsOperator::new());
        os.add_window("w1", "Bloco de Notas", &["Salvar"]);
        let tools = AppTools::new(std::env::temp_dir()).with_os(os.clone());
        let list = desktop_mcp_tools(&tools);
        let names: Vec<_> = list.iter().map(|t| t.spec().name).collect();
        assert_eq!(names.len(), DESKTOP_MCP_TOOLS.len());
        assert!(names.contains(&PRESS_KEYS));

        let press = list.iter().find(|t| t.spec().name == PRESS_KEYS).unwrap();
        press
            .call(json!({ "keys": "ctrl+s", "window": "w1" }))
            .await
            .unwrap();
        assert_eq!(
            os.pressed(),
            vec![(Some(String::from("w1")), String::from("ctrl+s"))]
        );
        assert!(matches!(
            press.call(json!({ "keys": "ctrl+banana" })).await,
            Err(ToolError::Failed(_))
        ));

        let windows = list.iter().find(|t| t.spec().name == LIST_WINDOWS).unwrap();
        let out = windows.call(json!({})).await.unwrap();
        assert!(
            out.structured["result"]
                .as_str()
                .unwrap()
                .contains("Bloco de Notas")
        );
    }

    #[test]
    fn images_become_mcp_image_content() {
        let json = ToolOutput::new(json!({ "result": "ok" }))
            .with_image("image/png", "AAAA")
            .to_json();
        assert_eq!(json["content"][1]["type"], "image");
        assert_eq!(json["content"][1]["mimeType"], "image/png");
    }
}
