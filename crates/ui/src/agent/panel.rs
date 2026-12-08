use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::agent::composer::Composer;
use crate::agent::transcript::TranscriptModel;
use crate::perf::WorkloadCounters;
use crate::state::{AppState, UiPreferences};

pub struct AgentPanel {
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    transcript: Entity<TranscriptModel>,
    composer: Entity<Composer>,
}

impl AgentPanel {
    pub fn new(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        counters: std::sync::Arc<WorkloadCounters>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let transcript = cx.new(|cx| TranscriptModel::new(counters, prefs.clone(), cx));
        let composer = cx.new(|cx| Composer::new(window, cx));
        Self {
            app_state,
            prefs,
            transcript,
            composer,
        }
    }

    pub fn open_history_sheet(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    pub fn insert_skill_command(
        &mut self,
        skill_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = format!("/skill:{skill_name}");
        self.composer.update(cx, |composer, cx| {
            composer.input().update(cx, |input, cx| {
                input.set_value(text, window, cx);
            });
        });
    }

    pub fn jump_to_approval(&mut self, _approval_id: &app::ApprovalId, _cx: &mut Context<Self>) {}
}

impl Render for AgentPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = (&self.app_state, &self.prefs);
        let rows = self.transcript.read(cx).rows().len();
        let scroller = self.transcript.read(cx).scroller().clone();
        v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_2()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(Label::new(t!("agent.title")).text_sm())
                    .child(Label::new(format!("{rows} rows")).text_xs()),
            )
            .child(gpui_kit::component::message_scroller::MessageScroller::new(
                "agent-scroller",
                scroller,
                |_, _, _| div(),
            ))
            .child(self.composer.clone())
    }
}
