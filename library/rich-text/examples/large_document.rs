use std::collections::VecDeque;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::AppContext as _;
use gpui_kit::Bounds;
use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::Focusable as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::IntoElement;
use gpui_kit::KeyDownEvent;
use gpui_kit::MouseDownEvent;
use gpui_kit::ParentElement as _;
use gpui_kit::Render;
use gpui_kit::ScrollEvent;
use gpui_kit::Styled as _;
use gpui_kit::Window;
use gpui_kit::WindowBounds;
use gpui_kit::WindowOptions;
use gpui_kit::div;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::size;
use rich_text::RichTextEditor;
use theme::ThemePreference;
use theme::ThemeRegistry;

const TEXT_CHARACTERS: usize = 100_000;
const GFM_ROWS: usize = 1_000;
const LEGACY_ROWS: usize = 200;
const SCROLL_INTERVAL_LIMIT: Duration = Duration::from_millis(100);
const SCROLL_WINDOW: Duration = Duration::from_secs(2);
const ACTIVE_SAMPLING_WINDOW: Duration = Duration::from_secs(2);
const INPUT_SAMPLES: usize = 20;
const TITLE_INTERVAL: Duration = Duration::from_millis(500);

struct Measure {
    editor: Option<Entity<RichTextEditor>>,
    started: Instant,
    open_duration: Duration,
    first_frame: Option<Duration>,
    last_frame: Option<Instant>,
    scroll_samples: VecDeque<(Instant, Duration)>,
    pending_keys: Vec<Instant>,
    input_samples: VecDeque<Duration>,
    last_title: Option<Instant>,
    active_until: Option<Instant>,
    frame_scheduled: bool,
}

impl Measure {
    fn new(
        editor: Option<Entity<RichTextEditor>>,
        open_duration: Duration,
        started: Instant,
    ) -> Self {
        Self {
            editor,
            started,
            open_duration,
            first_frame: None,
            last_frame: None,
            scroll_samples: VecDeque::new(),
            pending_keys: Vec::new(),
            input_samples: VecDeque::new(),
            last_title: None,
            active_until: Some(started + ACTIVE_SAMPLING_WINDOW),
            frame_scheduled: false,
        }
    }

    fn is_sampling(&self, now: Instant) -> bool {
        self.first_frame.is_none()
            || !self.pending_keys.is_empty()
            || self.active_until.is_some_and(|until| now < until)
    }

    fn activate_sampling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.active_until = Some(now + ACTIVE_SAMPLING_WINDOW);
        if !self.frame_scheduled {
            self.frame_scheduled = true;
            schedule_frames(window, cx.entity().clone());
        }
        window.request_animation_frame();
    }

    fn tick(&mut self, now: Instant) -> (Option<String>, bool) {
        let mut refresh_title = false;
        if self.first_frame.is_none() {
            self.first_frame = Some(now.saturating_duration_since(self.started));
            refresh_title = true;
        }
        if let Some(previous) = self.last_frame {
            let interval = now.saturating_duration_since(previous);
            if interval < SCROLL_INTERVAL_LIMIT {
                self.scroll_samples.push_back((now, interval));
            }
        }
        self.last_frame = Some(now);
        while let Some((time, _)) = self.scroll_samples.front() {
            if now.saturating_duration_since(*time) <= SCROLL_WINDOW {
                break;
            }
            self.scroll_samples.pop_front();
        }
        for key_time in std::mem::take(&mut self.pending_keys) {
            self.input_samples
                .push_back(now.saturating_duration_since(key_time));
            while self.input_samples.len() > INPUT_SAMPLES {
                self.input_samples.pop_front();
            }
        }
        let keep_sampling = self.is_sampling(now);
        if !keep_sampling {
            self.frame_scheduled = false;
            self.active_until = None;
            self.last_frame = None;
        }
        let title = if refresh_title
            || !keep_sampling
            || self
                .last_title
                .is_none_or(|last| now.saturating_duration_since(last) >= TITLE_INTERVAL)
        {
            self.last_title = Some(now);
            Some(self.title())
        } else {
            None
        };
        (title, keep_sampling)
    }

    fn title(&self) -> String {
        let first_frame = match self.first_frame {
            Some(duration) => format!("{:.1}", milliseconds(duration)),
            None => "pending".to_string(),
        };
        format!(
            "open_ms={:.1} first_frame_ms={} scroll_p95={:.1}ms input_p95={:.1}ms",
            milliseconds(self.open_duration),
            first_frame,
            p95(self.scroll_samples.iter().map(|(_, interval)| *interval)),
            p95(self.input_samples.iter().copied()),
        )
    }

    fn record_key(&mut self, _: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_keys.push(Instant::now());
        self.activate_sampling(window, cx);
    }

    fn record_scroll(&mut self, _: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_sampling(window, cx);
    }

    fn record_mouse_down(
        &mut self,
        _: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_sampling(window, cx);
    }
}

impl Render for Measure {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_sampling(Instant::now()) {
            window.request_animation_frame();
        }
        div()
            .size_full()
            .capture_key_down(cx.listener(Self::record_key))
            .on_scroll(cx.listener(Self::record_scroll))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(Self::record_mouse_down))
            .children(self.editor.clone())
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn p95(samples: impl Iterator<Item = Duration>) -> f64 {
    let mut values: Vec<Duration> = samples.collect();
    if values.is_empty() {
        return 0.0;
    }
    values.sort_unstable();
    let index = (values.len() * 95 / 100).min(values.len() - 1);
    milliseconds(values[index])
}

fn schedule_frames(window: &mut Window, view: Entity<Measure>) {
    window.on_next_frame(move |window, cx| {
        let (title, keep_sampling) = view.update(cx, |view, _| view.tick(Instant::now()));
        if let Some(title) = title {
            window.set_window_title(&title);
        }
        if keep_sampling {
            schedule_frames(window, view.clone());
            window.request_animation_frame();
        }
    });
}

fn window_options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(60.0), px(60.0)),
            size(px(1400.0), px(900.0)),
        ))),
        ..WindowOptions::default()
    }
}

fn generate_document() -> String {
    let mut document = String::with_capacity(400_000);
    let mut characters = 0;
    let mut index = 0;
    while characters < TEXT_CHARACTERS {
        index += 1;
        let section = format!(
            "## 第 {index} 节 Section {index}\n\n这是第 {index} 段中英文混排正文，用于测量大型文档的首次布局、滚动帧间隔与输入延迟。Openflow keeps mixed Chinese and English paragraphs in one editable surface while source ranges stay stable.\n\n- 无序列表项 {index} unordered item\n- 中文条目 {index} with English words\n- 列表项 mixed content {index}\n\n1. 有序列表 first {index}\n2. Ordered item second {index}\n\n```rust\nlet section_{index} = {index} * 7;\n```\n\n"
        );
        characters += section.chars().count();
        document.push_str(&section);
    }
    document.push_str(&gfm_table(GFM_ROWS));
    document.push('\n');
    document.push_str(&legacy_table(LEGACY_ROWS));
    document
}

fn gfm_table(rows: usize) -> String {
    let mut table =
        String::from("| 序号 | 中文名称 | English label | 数值 |\n| --- | --- | --- | --- |\n");
    for row in 1..=rows {
        table.push_str(&format!(
            "| {row} | 第 {row} 行中文内容 | Row {row} English content | {} |\n",
            row * 3
        ));
    }
    table
}

fn legacy_table(rows: usize) -> String {
    let mut table = String::from(
        "<table style=\"min-width: 75px\"><colgroup><col style=\"min-width: 25px\"><col style=\"min-width: 25px\"><col style=\"min-width: 25px\"></colgroup><tbody>",
    );
    for block in 0..rows / 4 {
        table.push_str(&format!(
            "<tr><th colspan=\"1\" rowspan=\"1\"><p>镜号 {block}</p></th><th colspan=\"2\" rowspan=\"1\"><p>画面与机位 {block}</p></th></tr>\
             <tr><td colspan=\"1\" rowspan=\"2\"><p>{block}</p></td><td colspan=\"1\" rowspan=\"1\"><p>远景</p><p>人物入画 English</p></td><td colspan=\"1\" rowspan=\"1\"><p>固定</p></td></tr>\
             <tr><td colspan=\"1\" rowspan=\"1\"><p>近景</p></td><td colspan=\"1\" rowspan=\"1\"><p>推</p></td></tr>\
             <tr><th colspan=\"1\" rowspan=\"1\"><p>合计</p></th><td colspan=\"2\" rowspan=\"1\"><p>{block} 个镜头</p></td></tr>"
        ));
    }
    table.push_str("</tbody></table>\n");
    table
}

fn main() {
    let started = Instant::now();
    let source = generate_document();
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
        let opened = gpui_kit::open_window(window_options(), cx, move |window, cx| {
            let open_started = Instant::now();
            let editor = RichTextEditor::open(&source, window, cx).ok();
            let open_duration = open_started.elapsed();
            let view = cx.new(|_| {
                let mut measure = Measure::new(editor, open_duration, started);
                measure.frame_scheduled = true;
                measure
            });
            if let Some(editor) = view.read(cx).editor.clone() {
                let focus_handle = editor.read(cx).focus_handle(cx);
                window.focus(&focus_handle, cx);
            }
            window.set_window_title(&view.read(cx).title());
            schedule_frames(window, view.clone());
            view
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                tracing::error!(error = %error, "failed to open large document window");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
