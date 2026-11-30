//! Escada de ações do Desktop Operator (TDD.md, Fase 7).
//!
//! Dado um objetivo e as capacidades disponíveis no momento, o seletor escolhe
//! sempre o degrau mais barato, rápido e determinístico que resolve a tarefa.

use serde::{Deserialize, Serialize};

/// Degraus da escada de ações, ordenados do mais barato/confiável ao mais caro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRung {
    NativeApi,
    McpTool,
    BrowserDom,
    UiAutomation,
    ComputerUseVision,
}

/// Tipo de objetivo operacional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionObjective {
    FileOperation,
    ProcessOrApp,
    StructuredServiceCall,
    WebInteraction,
    DesktopGuiInteraction,
}

/// Capacidades disponíveis no ambiente atual para o seletor decidir o degrau.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AvailableCapabilities {
    pub native_api: bool,
    pub mcp_tool: bool,
    pub browser_dom: bool,
    pub ui_automation: bool,
    pub computer_use_vision: bool,
}

impl AvailableCapabilities {
    pub fn all() -> Self {
        Self {
            native_api: true,
            mcp_tool: true,
            browser_dom: true,
            ui_automation: true,
            computer_use_vision: true,
        }
    }
}

/// Seleciona o degrau mais barato disponível que atende ao objetivo.
pub fn select_rung(objective: ActionObjective, caps: AvailableCapabilities) -> Option<ActionRung> {
    let candidates: &[ActionRung] = match objective {
        ActionObjective::FileOperation => &[
            ActionRung::NativeApi,
            ActionRung::McpTool,
            ActionRung::UiAutomation,
            ActionRung::ComputerUseVision,
        ],
        ActionObjective::ProcessOrApp => &[
            ActionRung::NativeApi,
            ActionRung::UiAutomation,
            ActionRung::ComputerUseVision,
        ],
        ActionObjective::StructuredServiceCall => &[
            ActionRung::McpTool,
            ActionRung::NativeApi,
            ActionRung::BrowserDom,
            ActionRung::ComputerUseVision,
        ],
        ActionObjective::WebInteraction => &[
            ActionRung::BrowserDom,
            ActionRung::UiAutomation,
            ActionRung::ComputerUseVision,
        ],
        ActionObjective::DesktopGuiInteraction => {
            &[ActionRung::UiAutomation, ActionRung::ComputerUseVision]
        }
    };

    candidates.iter().copied().find(|rung| match rung {
        ActionRung::NativeApi => caps.native_api,
        ActionRung::McpTool => caps.mcp_tool,
        ActionRung::BrowserDom => caps.browser_dom,
        ActionRung::UiAutomation => caps.ui_automation,
        ActionRung::ComputerUseVision => caps.computer_use_vision,
    })
}
