use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::contracts::{Diagnostic, DiagnosticCode, SemanticSnapshot, Severity};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasSelectionPrompt {
    pub selected_nodes: Vec<String>,
    pub instruction: String,
    pub respect_locked_nodes: bool,
}

impl CanvasSelectionPrompt {
    pub fn compile_agent_prompt(&self, snapshot: &SemanticSnapshot) -> Result<String, Diagnostic> {
        if self.selected_nodes.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.canvas_prompt.empty_selection"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("selected_nodes")
            .with_expected("at least one selected canvas node"));
        }
        let instruction = self.instruction.trim();
        if instruction.is_empty() {
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.canvas_prompt.empty_instruction"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("instruction")
            .with_expected("a non-empty editing instruction"));
        }

        let mut unique = BTreeSet::new();
        let mut targets = Vec::new();
        let mut protected = Vec::new();
        for raw_id in &self.selected_nodes {
            let id = raw_id.trim();
            if id.is_empty() || !unique.insert(id.to_string()) {
                continue;
            }
            if let Some(row) = snapshot.row(id) {
                let line = format!("- @{{{id}}} ({}, file: {})", row.display_name(), row.file());
                if self.respect_locked_nodes && row.generation_locked() {
                    protected.push(line);
                } else {
                    targets.push(line);
                }
            } else {
                targets.push(format!("- @{{{id}}}"));
            }
        }
        if targets.is_empty() {
            if protected.is_empty() {
                return Err(Diagnostic::new(
                    DiagnosticCode::new("project_model.canvas_prompt.empty_selection"),
                    Severity::Error,
                    0..0,
                    String::new(),
                )
                .with_field("selected_nodes")
                .with_expected("at least one selected canvas node"));
            }
            return Err(Diagnostic::new(
                DiagnosticCode::new("project_model.canvas_prompt.all_locked"),
                Severity::Error,
                0..0,
                String::new(),
            )
            .with_field("selected_nodes")
            .with_expected("at least one unlocked selected canvas node"));
        }

        let mut lines = Vec::new();
        lines.push("Scoped Canvas Selection Edit:".to_string());
        lines.push(format!("Instruction: {instruction}"));
        if self.respect_locked_nodes {
            lines.push("Constraint: Do NOT modify locked (pinned) nodes.".to_string());
        }
        lines.push("Target nodes:".to_string());
        lines.extend(targets);
        if !protected.is_empty() {
            lines.push("Protected locked nodes (do NOT modify):".to_string());
            lines.extend(protected);
        }

        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_selection_prompt_compiles_bounded_context() {
        let prompt = CanvasSelectionPrompt {
            selected_nodes: vec!["shot_01".into(), "shot_02".into()],
            instruction: "Unify lighting to rainy neon night".into(),
            respect_locked_nodes: true,
        };
        let compiled = prompt
            .compile_agent_prompt(&SemanticSnapshot::empty())
            .expect("valid prompt");
        assert!(compiled.contains("@{shot_01}"));
        assert!(compiled.contains("Do NOT modify locked"));
    }
}
