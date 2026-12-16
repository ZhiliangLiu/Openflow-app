use std::sync::Arc;

use agent::contracts::{
    HostEnvironment, MAX_SYSTEM_PROMPT_LENGTH, PromptResources, SkillEntry, Tool, ToolContext,
    ToolDefinition, ToolError, ToolInvocation, ToolOutput,
};
use agent::test_support::build_system_prompt;
use serde_json::json;

const FIXED_NOW_MS: i64 = 1_767_225_600_000;

struct StubTool {
    definition: ToolDefinition,
}

impl Tool for StubTool {
    fn definition(&self) -> ToolDefinition {
        self.definition.clone()
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Err(ToolError::Failed("stub.unused".to_owned())) })
    }
}

fn stub_tool(name: &str, snippet: &str, guidelines: &[&str]) -> Arc<dyn Tool> {
    let mut definition =
        ToolDefinition::new(name, snippet, json!({"type": "object"})).with_prompt_snippet(snippet);
    for guideline in guidelines {
        definition = definition.with_guideline(*guideline);
    }
    Arc::new(StubTool { definition })
}

fn default_environment() -> HostEnvironment {
    HostEnvironment {
        platform: "macos".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    }
}

fn skill(name: &str, display_name: &str, location: &str, disabled: bool) -> SkillEntry {
    SkillEntry {
        name: name.to_owned(),
        display_name: display_name.to_owned(),
        description: format!("{name} workflow guide"),
        location: location.to_owned(),
        disable_model_invocation: disabled,
    }
}

#[tokio::test]
async fn default_system_prompt_snapshot() {
    let tools = vec![
        stub_tool(
            "read",
            "Read workspace files",
            &["Read the full context before changing files."],
        ),
        stub_tool("write", "Read workspace files", &[]),
        stub_tool(
            "apply_patch",
            "Modify workspace files with a patch",
            &[
                "Read the full context before changing files.",
                "Prefer exact patches.",
            ],
        ),
    ];
    let prompt = build_system_prompt(
        &PromptResources::default(),
        default_environment(),
        FIXED_NOW_MS,
        false,
        &tools,
        false,
        false,
        None,
    )
    .await
    .expect("default prompt");
    insta::assert_snapshot!("default_system_prompt", prompt);
}

#[tokio::test]
async fn no_tools_system_prompt_snapshot() {
    let prompt = build_system_prompt(
        &PromptResources::default(),
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
    )
    .await
    .expect("no tools prompt");
    insta::assert_snapshot!("no_tools_system_prompt", prompt);
}

#[tokio::test]
async fn skills_with_read_skill_system_prompt_snapshot() {
    let resources = PromptResources {
        skills: vec![
            skill(
                "workflow",
                "创作主流程",
                "builtin://skills/workflow/SKILL.md",
                false,
            ),
            skill(
                "hidden-skill",
                "Hidden Skill",
                "skills/hidden/SKILL.md",
                true,
            ),
        ],
        ..PromptResources::default()
    };
    let with_reader = build_system_prompt(
        &resources,
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool(
            "read_skill",
            "Read skill instructions and references",
            &[],
        )],
        false,
        false,
        None,
    )
    .await
    .expect("skills with reader");
    assert!(with_reader.contains("<available_skills>"));
    assert!(!with_reader.contains("hidden-skill"));
    insta::assert_snapshot!("skills_with_read_skill", with_reader);

    let without_reader = build_system_prompt(
        &resources,
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool("read", "Read files", &[])],
        false,
        false,
        None,
    )
    .await
    .expect("skills without reader");
    assert!(!without_reader.contains("<available_skills>"));
    assert!(!without_reader.contains("## Using Skills Proactively"));
}

#[tokio::test]
async fn plan_mode_system_prompt_snapshot() {
    let prompt = build_system_prompt(
        &PromptResources::default(),
        default_environment(),
        FIXED_NOW_MS,
        true,
        &[stub_tool(
            "exit_plan_mode",
            "Submit a plan for user review",
            &[],
        )],
        false,
        false,
        None,
    )
    .await
    .expect("plan mode prompt");
    insta::assert_snapshot!("plan_mode_system_prompt", prompt);
}

#[tokio::test]
async fn scheduled_task_system_prompt_snapshot() {
    let prompt = build_system_prompt(
        &PromptResources::default(),
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool("read", "Read files", &[])],
        true,
        false,
        None,
    )
    .await
    .expect("scheduled task prompt");
    insta::assert_snapshot!("scheduled_task_system_prompt", prompt);
}

#[tokio::test]
async fn subagent_mode_system_prompt_snapshot() {
    let prompt = build_system_prompt(
        &PromptResources::default(),
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool(
            "report",
            "Report progress or conclusions to the parent Agent",
            &[],
        )],
        false,
        true,
        None,
    )
    .await
    .expect("subagent mode prompt");
    insta::assert_snapshot!("subagent_mode_system_prompt", prompt);
}

#[tokio::test]
async fn prompt_resources_override_host_environment_snapshot() {
    let resources = PromptResources {
        platform: "linux".to_owned(),
        time_zone: "Asia/Shanghai".to_owned(),
        system_prompt: Some(
            "Resource template\nTools:\n{{tools}}\nEnv:\n{{environment}}".to_owned(),
        ),
        ..PromptResources::default()
    };
    let environment = HostEnvironment {
        platform: "windows".to_owned(),
        time_zone: "America/Los_Angeles".to_owned(),
        system_prompt: Some("Host fallback template".to_owned()),
    };
    let prompt = build_system_prompt(
        &resources,
        environment,
        FIXED_NOW_MS,
        false,
        &[stub_tool("read", "Read files", &[])],
        false,
        false,
        None,
    )
    .await
    .expect("resources priority prompt");
    assert!(prompt.contains("Resource template"));
    assert!(prompt.contains("\"platform\":\"linux\""));
    assert!(prompt.contains("\"timeZone\":\"Asia/Shanghai\""));
    assert!(prompt.contains("\"date\":\"2026-01-01\""));
    insta::assert_snapshot!("prompt_resources_priority", prompt);
}

#[tokio::test]
async fn custom_and_empty_system_prompt_snapshot() {
    let host_custom = HostEnvironment {
        platform: "macos".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: Some(
            "Custom host prompt\n{{#tools}}TOOLS:\n{{tools}}{{/tools}}\n{{^tools}}NO_TOOLS{{/tools}}\nENV={{environment}}"
                .to_owned(),
        ),
    };
    let custom_prompt = build_system_prompt(
        &PromptResources::default(),
        host_custom,
        FIXED_NOW_MS,
        false,
        &[stub_tool("echo", "Echo text", &[])],
        false,
        false,
        None,
    )
    .await
    .expect("custom prompt");
    insta::assert_snapshot!("custom_host_system_prompt", custom_prompt);

    let empty_resources = PromptResources {
        system_prompt: Some(String::new()),
        ..PromptResources::default()
    };
    let empty_prompt = build_system_prompt(
        &empty_resources,
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
    )
    .await
    .expect("empty custom prompt");
    insta::assert_snapshot!("empty_custom_system_prompt", empty_prompt);
}

#[tokio::test]
async fn instructions_append_order_snapshot() {
    let resources = PromptResources {
        system_prompt: Some("Base prompt".to_owned()),
        global_instructions: "Global preference line".to_owned(),
        instructions: "Project rule line".to_owned(),
        memory: Some("Saved memory fact".to_owned()),
        skills: vec![skill(
            "storyboard-shot",
            "分镜拆解",
            "builtin://skills/storyboard-shot/SKILL.md",
            false,
        )],
        ..PromptResources::default()
    };
    let prompt = build_system_prompt(
        &resources,
        default_environment(),
        FIXED_NOW_MS,
        true,
        &[stub_tool("read_skill", "Read skills", &[])],
        true,
        true,
        Some("Project cheat sheet summary"),
    )
    .await
    .expect("append order prompt");
    let global_pos = prompt
        .find("<global_instructions")
        .expect("global_instructions");
    let project_pos = prompt
        .find("<project_instructions")
        .expect("project_instructions");
    let skills_pos = prompt.find("<available_skills>").expect("available_skills");
    let memory_pos = prompt.find("<global_memory").expect("global_memory");
    let cheat_pos = prompt
        .find("<project_cheat_sheet>")
        .expect("project_cheat_sheet");
    assert!(global_pos < project_pos);
    assert!(project_pos < skills_pos);
    assert!(skills_pos < memory_pos);
    assert!(memory_pos < cheat_pos);
    insta::assert_snapshot!("instructions_append_order", prompt);
}

#[tokio::test]
async fn system_prompt_truncates_at_max_length_boundary() {
    let oversized_base = format!("START-{}", "a".repeat(MAX_SYSTEM_PROMPT_LENGTH + 500));
    let resources = PromptResources {
        system_prompt: Some(oversized_base),
        instructions: "TRAILING_SHOULD_BE_TRUNCATED".to_owned(),
        ..PromptResources::default()
    };
    let prompt = build_system_prompt(
        &resources,
        default_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
    )
    .await
    .expect("truncated prompt");
    assert_eq!(prompt.chars().count(), MAX_SYSTEM_PROMPT_LENGTH);
    assert!(prompt.starts_with("START-"));
    assert!(!prompt.contains("TRAILING_SHOULD_BE_TRUNCATED"));
    let summary = format!(
        "chars={}\nprefix={}\nsuffix={}",
        prompt.chars().count(),
        &prompt[..16],
        &prompt[prompt.len() - 16..]
    );
    insta::assert_snapshot!("system_prompt_truncation_boundary", summary);
}
