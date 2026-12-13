use gpui_kit::App;
use gpui_kit::AppContext as _;
use gpui_kit::Bounds;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::FocusHandle;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::KeyDownEvent;
use gpui_kit::ParentElement as _;
use gpui_kit::Render;
use gpui_kit::Styled as _;
use gpui_kit::Subscription;
use gpui_kit::Window;
use gpui_kit::WindowBounds;
use gpui_kit::WindowOptions;
use gpui_kit::div;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::size;
use rich_text::EditorEvent;
use rich_text::RichTextEditor;
use theme::ThemePreference;
use theme::ThemeRegistry;

struct Example {
    editor: Option<Entity<RichTextEditor>>,
    focus_handle: Option<FocusHandle>,
    read_only: bool,
    last_event: &'static str,
    _subscription: Option<Subscription>,
}

impl Example {
    fn new(editor: Option<Entity<RichTextEditor>>, cx: &mut Context<Self>) -> Self {
        let subscription = editor.as_ref().map(|editor| {
            cx.subscribe(editor, |this, _, event, cx| {
                this.last_event = event_name(event);
                cx.notify();
            })
        });
        let focus_handle = editor
            .as_ref()
            .map(|editor| editor.read(cx).focus_handle(cx));
        Self {
            editor,
            focus_handle,
            read_only: false,
            last_event: "none",
            _subscription: subscription,
        }
    }

    fn title(&self, cx: &App) -> String {
        match &self.editor {
            Some(editor) => format!(
                "{} {} event={}",
                if editor.read(cx).edited_source().is_some() {
                    "edited"
                } else {
                    "unchanged"
                },
                if self.read_only {
                    "read-only"
                } else {
                    "editable"
                },
                self.last_event
            ),
            None => "unsupported structure".to_string(),
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "f5" {
            return;
        }
        self.read_only = !self.read_only;
        let read_only = self.read_only;
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |editor, cx| editor.set_read_only(read_only, cx));
        }
        window.set_window_title(&self.title(cx));
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Example {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&self.title(cx));
        div()
            .id("rich-text-example")
            .size_full()
            .capture_key_down(cx.listener(Self::handle_key))
            .children(self.editor.clone())
    }
}

fn event_name(event: &EditorEvent) -> &'static str {
    match event {
        EditorEvent::Changed => "Changed",
        EditorEvent::LinkActivated(_) => "LinkActivated",
        EditorEvent::ImageRequested(_) => "ImageRequested",
        EditorEvent::PasteRequested { .. } => "PasteRequested",
        _ => "Unknown",
    }
}

fn window_options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(80.0), px(80.0)),
            size(px(1100.0), px(800.0)),
        ))),
        ..WindowOptions::default()
    }
}

fn main() {
    let source = std::env::args()
        .nth(1)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_else(|| include_str!("../tests/fixtures/complex-html-table.md").to_string());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
        let opened = gpui_kit::open_window(window_options(), cx, move |window, cx| {
            let editor = RichTextEditor::open(&source, window, cx).ok();
            let view = cx.new(|cx| Example::new(editor, cx));
            if let Some(focus_handle) = view.read(cx).focus_handle.clone() {
                window.focus(&focus_handle, cx);
            }
            view
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                tracing::error!(error = %error, "failed to open editor window");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
