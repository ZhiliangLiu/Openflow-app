use std::sync::{Arc, Mutex};

use agent::contracts::{
    AgentError, HostEnvironment, MAX_SYSTEM_PROMPT_LENGTH, PromptResources, ResourceSource,
    RunSource, SkillEntry, TeamCatalog, TeamDefinition, TeamSummary, Tool, ToolContext,
    ToolDefinition, ToolError, ToolInvocation, ToolOutput, ToolScope, WorkspaceId,
};
use agent::extensions::{
    AgentExtensions, ContextBlockV15, ContextPositionV15, FailurePolicyV15, ModelRequestV15,
    PluginPrompt, PluginRef, PluginRequestHookMeta, PromptDrop, PromptDropReason, PromptPart,
    PromptSectionRequest, RequestExtensionV15,
};
use agent::test_support::{
    build_prompt_request_with_extensions, build_prompt_request_with_teams, build_system_prompt,
};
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
        source: ResourceSource::Builtin,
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

#[derive(Clone, Debug)]
struct CapturedPromptRequest {
    session_id: String,
    scope: ToolScope,
    source: RunSource,
    model_id: String,
    fixed_required: usize,
    replaceable: usize,
}

struct TestExtensions {
    prompt: PluginPrompt,
    error: Option<AgentError>,
    requests: Mutex<Vec<CapturedPromptRequest>>,
}

impl TestExtensions {
    fn new(prompt: PluginPrompt) -> Self {
        Self {
            prompt,
            error: None,
            requests: Mutex::new(Vec::new()),
        }
    }

    fn failing(error: AgentError) -> Self {
        Self {
            prompt: PluginPrompt::default(),
            error: Some(error),
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl AgentExtensions for TestExtensions {
    fn prompt_sections<'a>(
        &'a self,
        request: PromptSectionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<PluginPrompt, AgentError>> {
        self.requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(CapturedPromptRequest {
                session_id: request.session_id,
                scope: request.scope,
                source: request.source,
                model_id: request.model_id,
                fixed_required: request.fixed_required,
                replaceable: request.replaceable,
            });
        let result = match &self.error {
            Some(error) => Err(error.clone()),
            None => Ok(self.prompt.clone()),
        };
        Box::pin(async move { result })
    }
}

fn test_plugin() -> PluginRef {
    PluginRef {
        id: "acme.prompt".to_owned(),
        name: "Acme Prompt".to_owned(),
        version: "1.0.0".to_owned(),
        package_digest: "digest".to_owned(),
    }
}

fn test_environment() -> HostEnvironment {
    HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    }
}

#[tokio::test]
async fn plugin_prompt_parts_and_session_records_are_assembled_and_deduplicated() {
    let plugin = test_plugin();
    let extensions = Arc::new(TestExtensions::new(PluginPrompt {
        replace_all: None,
        prefix: vec![PromptPart {
            plugin: plugin.clone(),
            name: "intro".to_owned(),
            text: "PLUGIN-INTRO".to_owned(),
        }],
        suffix: vec![PromptPart {
            plugin: plugin.clone(),
            name: "tail".to_owned(),
            text: "PLUGIN-TAIL".to_owned(),
        }],
        dropped: Vec::new(),
    }));
    let resources = PromptResources {
        system_prompt: Some("BASE".to_owned()),
        ..PromptResources::default()
    };
    let (request, records) = build_prompt_request_with_extensions(
        &resources,
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool("read", "Read files", &[])],
        false,
        false,
        Some("CHEAT"),
        2,
        extensions.clone(),
    )
    .await
    .expect("plugin prompt");
    let system = request.system.unwrap_or_default();
    assert!(system.contains("## Content from plugin Acme Prompt (preferences, not permissions)"));
    assert!(system.contains("PLUGIN-INTRO"));
    assert!(system.contains("PLUGIN-TAIL"));
    let base_pos = system.find("BASE").expect("base");
    let intro_pos = system.find("PLUGIN-INTRO").expect("intro");
    let tail_pos = system.find("PLUGIN-TAIL").expect("tail");
    assert!(base_pos < intro_pos);
    assert!(intro_pos < tail_pos);
    assert_eq!(records.snapshots.len(), 2);
    assert_eq!(
        records
            .snapshots
            .iter()
            .filter(|snapshot| snapshot.text == "PLUGIN-INTRO")
            .count(),
        1
    );
    let kinds: Vec<&str> = records
        .contributions
        .iter()
        .map(|contribution| contribution.kind.as_str())
        .collect();
    assert_eq!(kinds, vec!["prefix", "suffix"]);
    let captured = extensions
        .requests
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    assert_eq!(captured.len(), 2);
    assert!(!captured[0].session_id.is_empty());
    assert_eq!(captured[0].scope, ToolScope::Main);
    assert_eq!(captured[0].source, RunSource::User);
    assert_eq!(captured[0].model_id, "fixture-model");
    assert!(captured[0].fixed_required > 0);
    assert!(captured[0].replaceable > 0);
}

#[tokio::test]
async fn plugin_blocked_fails_request_while_other_extension_errors_fall_back() {
    let resources = PromptResources {
        system_prompt: Some("BASE".to_owned()),
        ..PromptResources::default()
    };
    let blocked = Arc::new(TestExtensions::failing(AgentError::PluginBlocked {
        plugin_id: "acme.prompt".to_owned(),
        plugin_name: "Acme Prompt".to_owned(),
    }));
    let error = match build_prompt_request_with_extensions(
        &resources,
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
        1,
        blocked,
    )
    .await
    {
        Ok(_) => panic!("blocked plugin must fail the request"),
        Err(error) => error,
    };
    assert_eq!(error.code(), "agent.plugin_blocked");
    let failed = Arc::new(TestExtensions::failing(AgentError::ToolFailed));
    let (request, _) = build_prompt_request_with_extensions(
        &resources,
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
        1,
        failed,
    )
    .await
    .expect("other errors fall back");
    let system = request.system.unwrap_or_default();
    assert!(system.starts_with("BASE"));
    assert!(!system.contains("Content from plugin"));
}

#[tokio::test]
async fn scheduled_prompt_request_carries_scheduled_scope_and_automation_source() {
    let extensions = Arc::new(TestExtensions::new(PluginPrompt::default()));
    let (request, _) = build_prompt_request_with_extensions(
        &PromptResources::default(),
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        true,
        false,
        None,
        1,
        extensions.clone(),
    )
    .await
    .expect("scheduled prompt");
    assert!(
        request
            .system
            .unwrap_or_default()
            .contains("triggered in the background by a scheduled task")
    );
    let captured = extensions
        .requests
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].scope, ToolScope::Scheduled);
    assert!(matches!(
        &captured[0].source,
        RunSource::Automation { .. }
    ));
}

#[tokio::test]
async fn plugin_tool_contribution_is_recorded_and_hidden_in_plan_mode() {
    let plugin = test_plugin();
    let tool = Arc::new(StubTool {
        definition: ToolDefinition::new(
            "plg_acme_write",
            "Write plugin data",
            json!({"type": "object", "properties": {"value": {"type": "string"}}}),
        )
        .with_access(agent::contracts::ToolAccess::Mutating)
        .with_plugin(plugin),
    }) as Arc<dyn Tool>;
    let extensions = Arc::new(TestExtensions::new(PluginPrompt::default()));
    let resources = PromptResources::default();
    let (request, records) = build_prompt_request_with_extensions(
        &resources,
        test_environment(),
        FIXED_NOW_MS,
        false,
        std::slice::from_ref(&tool),
        false,
        false,
        None,
        1,
        extensions.clone(),
    )
    .await
    .expect("plugin tool prompt");
    assert!(
        request
            .tools
            .iter()
            .any(|definition| definition.name == "plg_acme_write")
    );
    assert_eq!(records.contributions.len(), 1);
    assert_eq!(records.contributions[0].kind, "tool");
    assert_eq!(records.contributions[0].name, "plg_acme_write");
    assert_eq!(records.contributions[0].sha256.len(), 64);

    let (plan_request, plan_records) = build_prompt_request_with_extensions(
        &resources,
        test_environment(),
        FIXED_NOW_MS,
        true,
        std::slice::from_ref(&tool),
        false,
        false,
        None,
        1,
        extensions,
    )
    .await
    .expect("plan prompt");
    assert!(
        !plan_request
            .tools
            .iter()
            .any(|definition| definition.name == "plg_acme_write")
    );
    assert!(
        !plan_request
            .system
            .unwrap_or_default()
            .contains("plg_acme_write")
    );
    assert!(!plan_records.contributions.iter().any(|contribution| {
        contribution.kind == "tool" && contribution.name == "plg_acme_write"
    }));
}

#[tokio::test]
async fn dropped_plugin_prompt_sections_are_recorded_in_the_session() {
    let plugin = test_plugin();
    let extensions = Arc::new(TestExtensions::new(PluginPrompt {
        dropped: vec![PromptDrop {
            plugin: plugin.clone(),
            reason: PromptDropReason::PluginLimit,
        }],
        ..PluginPrompt::default()
    }));
    let (_, records) = build_prompt_request_with_extensions(
        &PromptResources::default(),
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
        1,
        extensions,
    )
    .await
    .expect("dropped prompt");
    assert_eq!(records.drops.len(), 1);
    assert_eq!(records.drops[0].plugin_id, "acme.prompt");
    assert_eq!(records.drops[0].plugin_name, "Acme Prompt");
    assert_eq!(records.drops[0].reason, "plugin_limit");

    let oversized = Arc::new(TestExtensions::new(PluginPrompt {
        prefix: vec![PromptPart {
            plugin,
            name: "large".to_owned(),
            text: "P".repeat(20_000),
        }],
        ..PluginPrompt::default()
    }));
    let (_, records) = build_prompt_request_with_extensions(
        &PromptResources {
            system_prompt: Some("B".repeat(39_000)),
            ..PromptResources::default()
        },
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[],
        false,
        false,
        None,
        1,
        oversized,
    )
    .await
    .expect("backstop dropped prompt");
    assert_eq!(records.drops.len(), 1);
    assert_eq!(records.drops[0].plugin_name, "Acme Prompt");
    assert_eq!(records.drops[0].reason, "budget");
    assert!(records.snapshots.is_empty());
    assert!(records.contributions.is_empty());
}

fn plugin_resource_source(plugin: &PluginRef, sha256: &str) -> ResourceSource {
    ResourceSource::Plugin {
        id: plugin.id.clone(),
        name: plugin.name.clone(),
        version: plugin.version.clone(),
        package_digest: plugin.package_digest.clone(),
        sha256: sha256.to_owned(),
    }
}

fn plugin_skill_entry(
    name: &str,
    plugin: &PluginRef,
    sha256: &str,
    disable_model_invocation: bool,
) -> SkillEntry {
    SkillEntry {
        name: name.to_owned(),
        display_name: name.to_owned(),
        description: format!("{name} description"),
        location: format!("plugin://{}/skills/{name}/SKILL.md", plugin.id),
        disable_model_invocation,
        source: plugin_resource_source(plugin, sha256),
    }
}

#[tokio::test]
async fn plugin_skills_and_teams_are_recorded_with_identity_and_not_duplicated() {
    let plugin = test_plugin();
    let skill_sha256 = "1".repeat(64);
    let team_sha256 = "2".repeat(64);
    let resources = PromptResources {
        system_prompt: Some("BASE".to_owned()),
        skills: vec![
            plugin_skill_entry("plugin-skill", &plugin, &skill_sha256, false),
            plugin_skill_entry("plugin-hidden", &plugin, &skill_sha256, true),
        ],
        ..PromptResources::default()
    };
    let teams = TestTeams {
        list_result: Ok(vec![
            TeamSummary::new("plugin-team", "Plugin Team", "Enabled plugin team")
                .with_source(plugin_resource_source(&plugin, &team_sha256)),
            TeamSummary::new("plugin-disabled-team", "Disabled Team", "Disabled plugin team")
                .with_enabled(false)
                .with_source(plugin_resource_source(&plugin, &team_sha256)),
            TeamSummary::new("project-team", "Project Team", "Project team")
                .with_source(ResourceSource::Project),
        ]),
    };
    let tools = vec![
        stub_tool("read_skill", "Read skills", &[]),
        stub_tool("spawn_agent", "Run subagent", &[]),
    ];
    let (request, records) = build_prompt_request_with_teams(
        &resources,
        test_environment(),
        FIXED_NOW_MS,
        false,
        &tools,
        false,
        false,
        None,
        2,
        Arc::new(TestExtensions::new(PluginPrompt::default())),
        Arc::new(teams),
    )
    .await
    .expect("prompt with plugin resources");
    let system = request.system.unwrap_or_default();
    assert!(system.contains("<name>plugin-skill</name>"));
    assert!(!system.contains("<name>plugin-hidden</name>"));
    assert_eq!(records.contributions.len(), 2);
    let skill = &records.contributions[0];
    assert_eq!(skill.kind, "skill");
    assert_eq!(skill.name, "plugin-skill");
    assert_eq!(skill.plugin_id, plugin.id);
    assert_eq!(skill.plugin_name, plugin.name);
    assert_eq!(skill.plugin_version, plugin.version);
    assert_eq!(skill.package_digest, plugin.package_digest);
    assert_eq!(skill.sha256, skill_sha256);
    let team = &records.contributions[1];
    assert_eq!(team.kind, "team");
    assert_eq!(team.name, "plugin-team");
    assert_eq!(team.plugin_id, plugin.id);
    assert_eq!(team.plugin_name, plugin.name);
    assert_eq!(team.plugin_version, plugin.version);
    assert_eq!(team.package_digest, plugin.package_digest);
    assert_eq!(team.sha256, team_sha256);
    assert_eq!(records.contributions_history.len(), 1);
}

#[tokio::test]
async fn plugin_skills_are_not_recorded_when_hidden_or_not_rendered() {
    let plugin = test_plugin();
    let sha256 = "3".repeat(64);
    let hidden_only = PromptResources {
        skills: vec![plugin_skill_entry(
            "plugin-hidden",
            &plugin,
            &sha256,
            true,
        )],
        ..PromptResources::default()
    };
    let (_, hidden_records) = build_prompt_request_with_teams(
        &hidden_only,
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool("read_skill", "Read skills", &[])],
        false,
        false,
        None,
        1,
        Arc::new(TestExtensions::new(PluginPrompt::default())),
        Arc::new(TestTeams::empty()),
    )
    .await
    .expect("hidden skill prompt");
    assert!(hidden_records.contributions.is_empty());

    let visible = PromptResources {
        skills: vec![plugin_skill_entry("plugin-skill", &plugin, &sha256, false)],
        ..PromptResources::default()
    };
    let (_, no_reader_records) = build_prompt_request_with_teams(
        &visible,
        test_environment(),
        FIXED_NOW_MS,
        false,
        &[stub_tool("spawn_agent", "Run subagent", &[])],
        false,
        false,
        None,
        1,
        Arc::new(TestExtensions::new(PluginPrompt::default())),
        Arc::new(TestTeams::empty()),
    )
    .await
    .expect("skill without reader");
    assert!(no_reader_records.contributions.is_empty());
}

struct TestTeams {
    list_result: Result<Vec<TeamSummary>, AgentError>,
}

impl TestTeams {
    fn empty() -> Self {
        Self {
            list_result: Ok(Vec::new()),
        }
    }
}

impl TeamCatalog for TestTeams {
    fn list(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        let result = self.list_result.clone();
        Box::pin(async move { result })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<TeamDefinition, AgentError>> {
        Box::pin(async { Err(AgentError::ToolFailed) })
    }

    fn write_resource(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _path: String,
        _content: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Err(AgentError::ToolFailed) })
    }
}

#[tokio::test]
async fn failing_team_list_does_not_fail_the_request_but_cancellation_propagates() {
    let tools = vec![stub_tool("spawn_agent", "Run subagent", &[])];
    let (request, records) = build_prompt_request_with_teams(
        &PromptResources::default(),
        test_environment(),
        FIXED_NOW_MS,
        false,
        &tools,
        false,
        false,
        None,
        1,
        Arc::new(TestExtensions::new(PluginPrompt::default())),
        Arc::new(TestTeams {
            list_result: Err(AgentError::ToolFailed),
        }),
    )
    .await
    .expect("team list failure is ignored");
    assert!(request.system.is_some());
    assert!(!records.contributions.iter().any(|record| record.kind == "team"));

    let cancelled = build_prompt_request_with_teams(
        &PromptResources::default(),
        test_environment(),
        FIXED_NOW_MS,
        false,
        &tools,
        false,
        false,
        None,
        1,
        Arc::new(TestExtensions::new(PluginPrompt::default())),
        Arc::new(TestTeams {
            list_result: Err(AgentError::Cancelled),
        }),
    )
    .await
    .expect_err("cancellation propagates");
    assert_eq!(cancelled.code(), "agent.cancelled");
}

struct ContextExtensions;

impl AgentExtensions for ContextExtensions {
    fn has_v1_5_assistant_contributions(&self, _scope: ToolScope) -> bool {
        true
    }

    fn v1_5_request_plugins(&self, _scope: ToolScope) -> Vec<PluginRequestHookMeta> {
        vec![PluginRequestHookMeta {
            plugin: test_plugin(),
            overlay_enabled: false,
            overlay_authorized: false,
            params_authorized: false,
            on_failure: FailurePolicyV15::Block,
            max_context_chars: 1_000,
            timeout_ms: 1_000,
        }]
    }

    fn invoke_before_model_request<'a>(
        &'a self,
        _plugin_id: &'a str,
        request: ModelRequestV15,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RequestExtensionV15, AgentError>> {
        Box::pin(async move {
            Ok(RequestExtensionV15 {
                contexts: vec![ContextBlockV15 {
                    id: "note".to_owned(),
                    position: ContextPositionV15::SystemSuffix,
                    label: "Note".to_owned(),
                    text: format!("PLUGIN-CONTEXT for {} tools", request.tools.len()),
                }],
                parameters: Vec::new(),
                overlay: None,
            })
        })
    }
}

#[tokio::test]
async fn request_plugin_context_reaches_a_chat_with_many_tools() {
    let tools = (0..40)
        .map(|index| stub_tool(&format!("tool_{index}"), "Do something", &[]))
        .collect::<Vec<_>>();
    let (request, _) = build_prompt_request_with_extensions(
        &PromptResources::default(),
        test_environment(),
        FIXED_NOW_MS,
        false,
        &tools,
        false,
        false,
        None,
        1,
        Arc::new(ContextExtensions),
    )
    .await
    .expect("request");
    assert_eq!(request.tools.len(), 40);
    assert!(
        request
            .system
            .unwrap_or_default()
            .contains("PLUGIN-CONTEXT for 40 tools")
    );
}
