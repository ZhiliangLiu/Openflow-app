use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const BASELINE_FILE: &str = "style_hygiene_baseline.txt";
const REGENERATE_BASELINE_ENV: &str = "OPENFLOW_REGENERATE_HYGIENE_BASELINE";

const CHECK_COLOR_HEX: &str = "color_hex";
const CHECK_COLOR_FUNCTION: &str = "color_function";
const CHECK_COLOR_NAMED: &str = "color_named";
const CHECK_DURATION: &str = "duration";
const CHECK_DURATION_CONST: &str = "duration_const";
const CHECK_RADIUS: &str = "radius";
const CHECK_SHADOW: &str = "shadow";
const CHECK_TYPE_SIZE: &str = "type_size";
const CHECK_THEME_READ: &str = "theme_read";
const CHECK_CURSOR: &str = "cursor";
const CHECK_CLICKABLE: &str = "clickable";
const CHECK_STATE_STYLE: &str = "state_style";
const CHECK_ICON_CONCEPT: &str = "icon_concept";
const CHECK_ICON_SUPERSEDED: &str = "icon_superseded";
const CHECK_GRADIENT: &str = "gradient";
const CHECK_FORMAT: &str = "format";
const CHECK_ANIMATION_FRAME: &str = "animation_frame";
const CHECK_FILE_PICKER: &str = "file_picker";
const CHECK_IMAGE: &str = "image";
const CHECK_COMMENT: &str = "comment";
const CHECK_STD_FS: &str = "std_fs";
const CHECK_PRINT: &str = "print";
const CHECK_MOD_RS: &str = "mod_rs";
const CHECK_XSMALL_CONTROL: &str = "xsmall_control";

const CONCEPT_ICONS: [&str; 41] = [
    "House",
    "Folder",
    "FolderOpen",
    "Workflow",
    "FileText",
    "Images",
    "Image",
    "Film",
    "AudioLines",
    "Box",
    "Frame",
    "Bot",
    "Cpu",
    "Sparkles",
    "Brain",
    "Puzzle",
    "Plug",
    "Unplug",
    "Settings",
    "Settings2",
    "Play",
    "Square",
    "Pause",
    "Plus",
    "Trash",
    "Close",
    "Ellipsis",
    "Search",
    "Undo2",
    "Redo2",
    "RefreshCw",
    "Copy",
    "Check",
    "Paperclip",
    "Share2",
    "SquareTerminal",
    "Logs",
    "Palette",
    "Clapperboard",
    "Clock",
    "GitFork",
];

const SUPERSEDED_ICONS: [&str; 2] = ["X", "Delete"];

const XSMALL_MARKERS: [&str; 4] = [
    ".xsmall()",
    "Size::XSmall",
    "ControlSize::XSmall",
    "ComponentSize::XSmall",
];

const XSMALL_CONTROL_ROOTS: [&str; 35] = [
    "action_button(",
    "action_button_sized(",
    "button_state(",
    "link_button(",
    "IconButton::new(",
    "Button::new(",
    "Tabs::new(",
    "Tab::new(",
    "TabBar::new(",
    "TabItem::new(",
    "SegmentedControl::new(",
    "SearchField::new(",
    "Input::new(",
    "input_style(",
    "InputField::new(",
    "Textarea::new(",
    "TextareaField::new(",
    "textarea_style(",
    "Select::new(",
    "select_style(",
    "SelectField::new(",
    "SelectTrigger::new(",
    "NumberField::new(",
    "NumberInput::new(",
    "Switch::new(",
    "selection_switch(",
    "SwitchField::new(",
    "Checkbox::new(",
    "CheckboxField::new(",
    "ColorSwatch::new(",
    "FilterChip::new(",
    "ToggleChip::new(",
    "ToggleGroup::new(",
    "MultiStateButton::new(",
    "HoldToConfirmButton::new(",
];

const XSMALL_ALLOWED_ROOTS: [&str; 5] = [
    "Tag::",
    "Kbd::",
    "CountBadge::",
    "RollingNumber::",
    "Icon::",
];

const GRADIENT_OWNERS: [&str; 5] = [
    "src/design/generative_art.rs",
    "src/design/feature_row.rs",
    "src/design/brand.rs",
    "src/design/celebration.rs",
    "src/design/hero.rs",
];

struct Exception {
    check: &'static str,
    path: &'static str,
    reason: &'static str,
}

const ALLOW: &[Exception] = &[
    Exception {
        check: CHECK_COLOR_HEX,
        path: "src/state/preferences.rs",
        reason: "Preferences persist color values as hex strings and parse them with gpui_kit::rgb.",
    },
    Exception {
        check: CHECK_COLOR_FUNCTION,
        path: "src/workspace/template_preview.rs",
        reason: "The pinned TextView mark API requires an HTML hex color; the value is converted from the active theme accent at runtime.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/home/assets.rs",
        reason: "The asset search debounce is a named 180 ms constant, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/settings/logs.rs",
        reason: "The log query debounce is a named 200 ms constant, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/canvas/perf.rs",
        reason: "Canvas performance sampling windows and warning limits are named diagnostics constants, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION,
        path: "src/canvas/perf.rs",
        reason: "Canvas performance sampling and rate-limit windows are fixed diagnostics policy, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/agent/transcript.rs",
        reason: "The transcript stream flush interval is a named batching constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/design/toast.rs",
        reason: "Toast auto-dismiss and progress clock timings are named component constants.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/design/task_center.rs",
        reason: "The ten-minute retention window for finished tasks is a product policy constant, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/design/split.rs",
        reason: "The split persistence debounce after a divider release is a named data-write constant, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/shell/command_palette.rs",
        reason: "The command palette file cache lifetime is a named data constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/shell/single_instance.rs",
        reason: "Single-instance socket timeouts and the reclaim spin delay are named platform constants.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/agent/panel.rs",
        reason: "The agent retry tick is a named one-second retry constant, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/document/panel.rs",
        reason: "The document autosave debounce is a named data-write constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/shell/root.rs",
        reason: "The window geometry save debounce after a move or resize is a named data-write constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/design/second_ticker.rs",
        reason: "The shared second ticker interval is a named display clock constant, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION,
        path: "src/design/playground.rs",
        reason: "Gallery trash-card stories display sample media durations, not UI timing.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/state/errors.rs",
        reason: "The repeated-error coalescing window is a named error-center policy constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/state/preferences.rs",
        reason: "The preferences write debounce is a named data-write constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/workspace/file_tree.rs",
        reason: "The file-tree filter debounce is a named query constant.",
    },
    Exception {
        check: CHECK_DURATION_CONST,
        path: "src/workspace/semantic_inspector.rs",
        reason: "The entity description autosave and generation preview refresh debounces are named data-write and query constants.",
    },
    Exception {
        check: CHECK_DURATION,
        path: "src/workspace/semantic_inspector.rs",
        reason: "Media duration facts arrive as stored milliseconds and are converted for display.",
    },
    Exception {
        check: CHECK_DURATION,
        path: "src/settings/connectors.rs",
        reason: "Web Search and Web Fetch timeouts are stored configuration durations converted for display, not animation timing.",
    },
    Exception {
        check: CHECK_DURATION,
        path: "src/settings/logs.rs",
        reason: "The log time-range windows are fixed query policy durations, not animation timing.",
    },
    Exception {
        check: CHECK_FORMAT,
        path: "src/snapshot.rs",
        reason: "Snapshot log timestamps use a fixed machine format so captures stay deterministic.",
    },
    Exception {
        check: CHECK_STATE_STYLE,
        path: "src/design.rs",
        reason: "Hover and pressed styling for shared controls lives in the design module.",
    },
    Exception {
        check: CHECK_CLICKABLE,
        path: "src/design.rs",
        reason: "The design module owns the shared clickable helper and applies it to shared controls.",
    },
];

#[derive(Debug)]
struct Violation {
    check: &'static str,
    path: String,
    line: usize,
}

fn visit(path: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(path).expect("read dir") {
        let entry = entry.expect("entry");
        let path = entry.path();
        if path.is_dir() {
            visit(&path, files);
        } else if path.extension().and_then(|value| value.to_str()) == Some("rs") {
            files.push(path);
        }
    }
}

fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("source file under manifest")
        .to_string_lossy()
        .replace('\\', "/")
}

fn code_only(line: &str) -> String {
    let characters: Vec<char> = line.chars().collect();
    let mut output = String::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character == '/' && characters.get(index + 1) == Some(&'/') {
            break;
        }
        if character == '/' && characters.get(index + 1) == Some(&'*') {
            index += 2;
            while index < characters.len() {
                if characters[index] == '*' && characters.get(index + 1) == Some(&'/') {
                    index += 2;
                    break;
                }
                index += 1;
            }
            output.push(' ');
            continue;
        }
        if character == '"' {
            index += 1;
            while index < characters.len() {
                match characters[index] {
                    '\\' => index += 2,
                    '"' => {
                        index += 1;
                        break;
                    }
                    _ => index += 1,
                }
            }
            output.push(' ');
            continue;
        }
        if character == 'r' {
            let mut hashes = 0;
            while characters.get(index + 1 + hashes) == Some(&'#') {
                hashes += 1;
            }
            if characters.get(index + 1 + hashes) == Some(&'"') {
                index += 2 + hashes;
                while index < characters.len() {
                    if characters.get(index) == Some(&'"')
                        && (0..hashes)
                            .all(|offset| characters.get(index + 1 + offset) == Some(&'#'))
                    {
                        index += 1 + hashes;
                        break;
                    }
                    index += 1;
                }
                output.push(' ');
                continue;
            }
        }
        if character == '\'' {
            let closes_after_one = characters.get(index + 2) == Some(&'\'');
            let closes_after_escape = characters.get(index + 1) == Some(&'\\')
                && characters.get(index + 3) == Some(&'\'');
            if closes_after_one || closes_after_escape {
                index += if closes_after_escape { 4 } else { 3 };
                output.push(' ');
                continue;
            }
        }
        output.push(character);
        index += 1;
    }
    output
}

fn string_literals(line: &str) -> Vec<String> {
    let characters: Vec<char> = line.chars().collect();
    let mut literals = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        if characters[index] == '"' {
            let mut literal = String::new();
            index += 1;
            while index < characters.len() {
                match characters[index] {
                    '\\' => {
                        if let Some(escaped) = characters.get(index + 1) {
                            literal.push(*escaped);
                        }
                        index += 2;
                    }
                    '"' => {
                        index += 1;
                        break;
                    }
                    value => {
                        literal.push(value);
                        index += 1;
                    }
                }
            }
            literals.push(literal);
            continue;
        }
        if characters[index] == 'r' {
            let mut hashes = 0;
            while characters.get(index + 1 + hashes) == Some(&'#') {
                hashes += 1;
            }
            if characters.get(index + 1 + hashes) == Some(&'"') {
                let start = index + 2 + hashes;
                let mut end = start;
                loop {
                    match characters.get(end) {
                        None => break,
                        Some('"') => {
                            let closes = (0..hashes)
                                .all(|offset| characters.get(end + 1 + offset) == Some(&'#'));
                            if closes {
                                break;
                            }
                            end += 1;
                        }
                        Some(_) => end += 1,
                    }
                }
                let end = end.min(characters.len());
                literals.push(characters[start.min(end)..end].iter().collect());
                index = end + 1 + hashes;
                continue;
            }
        }
        index += 1;
    }
    literals
}

fn brace_delta(line: &str) -> i32 {
    code_only(line)
        .chars()
        .map(|character| match character {
            '{' => 1,
            '}' => -1,
            _ => 0,
        })
        .sum()
}

fn production_lines(text: &str) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut pending_test_attribute = false;
    let mut skip_depth: Option<i32> = None;
    for (index, line) in text.lines().enumerate() {
        if let Some(depth) = skip_depth.as_mut() {
            *depth += brace_delta(line);
            if *depth <= 0 {
                skip_depth = None;
            }
            continue;
        }
        if pending_test_attribute {
            if line.trim().is_empty() {
                continue;
            }
            pending_test_attribute = false;
            let depth = brace_delta(line);
            if depth > 0 {
                skip_depth = Some(depth);
            }
            continue;
        }
        if line.trim() == "#[cfg(test)]" {
            pending_test_attribute = true;
            continue;
        }
        lines.push((index + 1, line));
    }
    lines
}

fn contains_hex_color_literal(line: &str) -> bool {
    line.match_indices("\"#").any(|(index, _)| {
        let rest = &line[index + 2..];
        let digits = rest
            .chars()
            .take_while(|character| character.is_ascii_hexdigit())
            .count();
        matches!(digits, 3 | 6 | 8) && rest[digits..].starts_with('"')
    })
}

fn contains_identifier_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn contains_identifier_call(code: &str, name: &str) -> bool {
    let pattern = format!("{name}(");
    code.match_indices(&pattern).any(|(index, _)| {
        index == 0
            || !code[..index]
                .chars()
                .next_back()
                .is_some_and(contains_identifier_character)
    })
}

fn contains_named_color_call(line: &str) -> bool {
    let code = code_only(line);
    ["transparent_black", "transparent_white", "white", "black"]
        .iter()
        .any(|name| contains_identifier_call(&code, name))
}

fn contains_rgb_function(line: &str) -> bool {
    let code = code_only(line);
    code.contains("rgb(") || code.contains("rgba(") || code.contains("hsla(")
}

const DURATION_CALLS: [&str; 4] = [
    "Duration::from_millis(",
    "Duration::from_secs(",
    "Duration::from_secs_f32(",
    "Duration::from_secs_f64(",
];

fn contains_duration_call(line: &str) -> bool {
    let code = code_only(line);
    DURATION_CALLS.iter().any(|call| code.contains(call))
}

fn is_const_declaration_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    [
        "const ",
        "pub const ",
        "pub(crate) const ",
        "static ",
        "pub static ",
        "pub(crate) static ",
    ]
    .iter()
    .any(|prefix| {
        trimmed
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.contains(':'))
    })
}

fn is_const_duration(lines: &[(usize, &str)], position: usize) -> bool {
    if is_const_declaration_line(lines[position].1) {
        return true;
    }
    lines[..position]
        .iter()
        .rev()
        .find(|(_, line)| !line.trim().is_empty())
        .is_some_and(|(_, line)| is_const_declaration_line(line))
}

fn contains_literal_radius(line: &str) -> bool {
    let code = code_only(line);
    if code.contains(".rounded(px(") {
        return true;
    }
    let named = ["xs", "sm", "md", "lg", "xl", "2xl", "3xl"];
    if named
        .iter()
        .any(|suffix| code.contains(&format!(".rounded_{suffix}()")))
    {
        return true;
    }
    ["t", "b", "l", "r", "tl", "tr", "bl", "br"]
        .iter()
        .any(|method| {
            let pattern = format!(".rounded_{method}(");
            code.match_indices(&pattern).any(|(index, _)| {
                let argument = &code[index + pattern.len()..];
                argument.starts_with("px(")
                    || argument
                        .chars()
                        .next()
                        .is_some_and(|character| character.is_ascii_digit())
            })
        })
}

fn contains_literal_shadow(line: &str) -> bool {
    let code = code_only(line);
    let shadow_literal = code
        .match_indices("BoxShadow {")
        .any(|(index, _)| !code[..index].trim_end().ends_with('>'));
    shadow_literal
        || ["xs", "sm", "md", "lg", "xl", "2xl"]
            .iter()
            .any(|suffix| code.contains(&format!(".shadow_{suffix}()")))
}

fn contains_literal_type_size(line: &str) -> bool {
    let code = code_only(line);
    code.contains(".text_size(px(")
        || code.contains(".line_height(px(")
        || ["xs", "sm", "base", "lg", "xl", "2xl", "3xl"]
            .iter()
            .any(|suffix| code.contains(&format!(".text_{suffix}()")))
}

fn reads_theme_directly(line: &str) -> bool {
    let code = code_only(line);
    code.contains("cx.theme()") || code.contains(".theme().")
}

fn uses_link_cursor(line: &str) -> bool {
    let code = code_only(line);
    code.contains("cursor_pointer(") || code.contains("CursorStyle::PointingHand")
}

fn calls_clickable(line: &str) -> bool {
    contains_identifier_call(&code_only(line), "clickable")
}

fn styles_interaction_state(line: &str) -> bool {
    let code = code_only(line);
    code.contains(".hover(") || code.contains(".active(")
}

fn xsmall_marker_offsets(code: &str) -> Vec<usize> {
    let mut offsets = Vec::new();
    for marker in XSMALL_MARKERS {
        offsets.extend(code.match_indices(marker).map(|(index, _)| index));
    }
    offsets.sort_unstable();
    offsets
}

fn last_root_index(text: &str, root: &str) -> Option<usize> {
    text.match_indices(root)
        .filter(|(index, _)| {
            *index == 0
                || !text[..*index]
                    .chars()
                    .next_back()
                    .is_some_and(contains_identifier_character)
        })
        .map(|(index, _)| index)
        .last()
}

fn last_xsmall_root(text: &str) -> Option<(&'static str, bool)> {
    let control = XSMALL_CONTROL_ROOTS
        .iter()
        .filter_map(|root| last_root_index(text, root).map(|index| (index, *root, true)))
        .max_by_key(|(index, _, _)| *index);
    let allowed = XSMALL_ALLOWED_ROOTS
        .iter()
        .filter_map(|root| last_root_index(text, root).map(|index| (index, *root, false)))
        .max_by_key(|(index, _, _)| *index);
    match (control, allowed) {
        (Some(control), Some(allowed)) => {
            if control.0 >= allowed.0 {
                Some((control.1, control.2))
            } else {
                Some((allowed.1, allowed.2))
            }
        }
        (Some(control), None) => Some((control.1, control.2)),
        (None, Some(allowed)) => Some((allowed.1, allowed.2)),
        (None, None) => None,
    }
}

fn xsmall_chain_window(
    code: &str,
    lines: &[(usize, &str)],
    position: usize,
    offset: usize,
) -> String {
    let mut text = code[..offset].to_owned();
    let mut index = position;
    loop {
        if let Some(semicolon) = text.rfind(';') {
            return text[semicolon + 1..].to_owned();
        }
        if last_xsmall_root(&text).is_some() || index == 0 {
            return text;
        }
        index -= 1;
        let previous = code_only(lines[index].1);
        let trimmed = previous.trim();
        if trimmed.is_empty() {
            return text;
        }
        if trimmed == "}" || trimmed.ends_with("};") {
            return text;
        }
        if trimmed.ends_with('{') && !trimmed.starts_with('.') {
            return match previous.rfind('{') {
                Some(brace) => format!("{} {text}", &previous[brace + 1..]),
                None => text,
            };
        }
        text = format!("{previous} {text}");
    }
}

fn contains_xsmall_control(
    path: &str,
    line: &str,
    lines: &[(usize, &str)],
    position: usize,
) -> bool {
    if path.starts_with("src/design/") {
        return false;
    }
    let code = code_only(line);
    xsmall_marker_offsets(&code).into_iter().any(|offset| {
        let window = xsmall_chain_window(&code, lines, position, offset);
        last_xsmall_root(&window).is_some_and(|(_, control)| control)
    })
}

fn xsmall_control_lines(path: &str, lines: &[(usize, &str)]) -> Vec<usize> {
    let mut found = Vec::new();
    for (position, &(line_number, line)) in lines.iter().enumerate() {
        if contains_xsmall_control(path, line, lines, position) {
            found.push(line_number);
        }
    }
    found
}

fn icon_names(line: &str) -> Vec<String> {
    let code = code_only(line);
    let mut names = Vec::new();
    let mut remaining = code.as_str();
    while let Some(index) = remaining.find("IconName::") {
        let after = &remaining[index + "IconName::".len()..];
        let name: String = after
            .chars()
            .take_while(|character| contains_identifier_character(*character))
            .collect();
        remaining = &after[name.len()..];
        if !name.is_empty() {
            names.push(name);
        }
    }
    names
}

fn is_concept_icon(name: &str) -> bool {
    CONCEPT_ICONS.contains(&name)
}

fn is_superseded_icon(name: &str) -> bool {
    SUPERSEDED_ICONS.contains(&name)
}

fn contains_gradient(line: &str) -> bool {
    code_only(line).contains("linear_gradient(")
}

fn contains_relative_time_literal(line: &str) -> bool {
    string_literals(line).iter().any(|literal| {
        let trimmed = literal.trim();
        trimmed == "ago"
            || trimmed.ends_with(" ago")
            || ["秒前", "分钟前", "小时前", "天前", "周前", "个月前", "年前"]
                .iter()
                .any(|suffix| literal.contains(suffix))
    })
}

fn contains_format_violation(line: &str) -> bool {
    let code = code_only(line);
    code.contains("/ 1024")
        || code.contains("* 1024")
        || line.contains(".format(\"%")
        || contains_relative_time_literal(line)
}

fn contains_animation_frame(line: &str) -> bool {
    code_only(line).contains("request_animation_frame")
}

fn contains_raw_file_picker(line: &str) -> bool {
    code_only(line).contains("rfd::")
}

fn contains_image_reencode(line: &str) -> bool {
    let code = code_only(line);
    code.contains("ImageFormat::Png") || code.contains("image::open")
}

fn is_comment_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("//") || trimmed.starts_with("/*")
}

fn contains_std_fs(line: &str) -> bool {
    line.contains("std::fs")
}

fn contains_debug_print(line: &str) -> bool {
    ["println!", "eprintln!", "dbg!"]
        .iter()
        .any(|call| line.contains(call))
}

fn push_check(checks: &mut Vec<&'static str>, check: &'static str) {
    if !checks.contains(&check) {
        checks.push(check);
    }
}

fn add_violation(
    violations: &mut Vec<Violation>,
    allow_used: &mut [bool],
    check: &'static str,
    path: &str,
    line: usize,
) {
    if let Some(index) = ALLOW
        .iter()
        .position(|exception| exception.check == check && exception.path == path)
    {
        allow_used[index] = true;
        return;
    }
    violations.push(Violation {
        check,
        path: path.to_owned(),
        line,
    });
}

fn checks_for_line(
    path: &str,
    line: &str,
    lines: &[(usize, &str)],
    position: usize,
) -> Vec<&'static str> {
    let mut checks = Vec::new();
    if contains_hex_color_literal(line) || line.contains("::rgb") {
        push_check(&mut checks, CHECK_COLOR_HEX);
    }
    if contains_rgb_function(line) {
        push_check(&mut checks, CHECK_COLOR_FUNCTION);
    }
    if contains_named_color_call(line) {
        push_check(&mut checks, CHECK_COLOR_NAMED);
    }
    if path != "src/motion.rs" && contains_duration_call(line) {
        let check = if is_const_duration(lines, position) {
            CHECK_DURATION_CONST
        } else {
            CHECK_DURATION
        };
        push_check(&mut checks, check);
    }
    if !path.starts_with("src/design/") && contains_literal_radius(line) {
        push_check(&mut checks, CHECK_RADIUS);
    }
    if contains_literal_shadow(line) {
        push_check(&mut checks, CHECK_SHADOW);
    }
    if !path.starts_with("src/design/") && contains_literal_type_size(line) {
        push_check(&mut checks, CHECK_TYPE_SIZE);
    }
    if contains_xsmall_control(path, line, lines, position) {
        push_check(&mut checks, CHECK_XSMALL_CONTROL);
    }
    if reads_theme_directly(line) {
        push_check(&mut checks, CHECK_THEME_READ);
    }
    if uses_link_cursor(line) {
        push_check(&mut checks, CHECK_CURSOR);
    }
    if calls_clickable(line) {
        push_check(&mut checks, CHECK_CLICKABLE);
    }
    if !path.starts_with("src/design/") && styles_interaction_state(line) {
        push_check(&mut checks, CHECK_STATE_STYLE);
    }
    for name in icon_names(line) {
        if is_superseded_icon(&name) {
            push_check(&mut checks, CHECK_ICON_SUPERSEDED);
        } else if is_concept_icon(&name) && path != "src/design/icons.rs" {
            push_check(&mut checks, CHECK_ICON_CONCEPT);
        }
    }
    if !GRADIENT_OWNERS.contains(&path) && contains_gradient(line) {
        push_check(&mut checks, CHECK_GRADIENT);
    }
    if path != "src/format.rs" && contains_format_violation(line) {
        push_check(&mut checks, CHECK_FORMAT);
    }
    if path != "src/motion.rs" && !path.starts_with("src/design/") && contains_animation_frame(line)
    {
        push_check(&mut checks, CHECK_ANIMATION_FRAME);
    }
    if path != "src/platform.rs" && contains_raw_file_picker(line) {
        push_check(&mut checks, CHECK_FILE_PICKER);
    }
    if path != "src/design/media/cache.rs" && contains_image_reencode(line) {
        push_check(&mut checks, CHECK_IMAGE);
    }
    if is_comment_line(line) {
        push_check(&mut checks, CHECK_COMMENT);
    }
    if contains_std_fs(line) {
        push_check(&mut checks, CHECK_STD_FS);
    }
    if contains_debug_print(line) {
        push_check(&mut checks, CHECK_PRINT);
    }
    checks
}

fn scan_sources(root: &Path) -> (Vec<Violation>, Vec<bool>) {
    let source_root = root.join("src");
    let mut files = Vec::new();
    visit(&source_root, &mut files);
    files.sort();
    let mut violations = Vec::new();
    let mut allow_used = vec![false; ALLOW.len()];
    for file in files {
        let path = relative_path(root, &file);
        if file.file_name().and_then(|name| name.to_str()) == Some("mod.rs") {
            add_violation(&mut violations, &mut allow_used, CHECK_MOD_RS, &path, 0);
        }
        let text = fs::read_to_string(&file).expect("read source");
        let lines = production_lines(&text);
        for (position, (line_number, line)) in lines.iter().enumerate() {
            for check in checks_for_line(&path, line, &lines, position) {
                add_violation(&mut violations, &mut allow_used, check, &path, *line_number);
            }
        }
    }
    (violations, allow_used)
}

fn validate_allow_list(root: &Path) {
    for exception in ALLOW {
        assert!(
            !exception.reason.trim().is_empty(),
            "allow entry for {} in {} needs a reason",
            exception.check,
            exception.path
        );
        assert!(
            root.join(exception.path).exists(),
            "allow entry points at missing file {}",
            exception.path
        );
    }
}

fn render_baseline(counts: &BTreeMap<(String, String), usize>) -> String {
    let mut output = String::new();
    for ((path, check), count) in counts {
        writeln!(output, "{path} {check} {count}").expect("write baseline line");
    }
    output
}

fn parse_baseline(text: &str) -> Result<BTreeMap<(String, String), usize>, String> {
    let mut counts = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut fields = trimmed.split_whitespace();
        let path = fields
            .next()
            .ok_or_else(|| format!("baseline line {} has no path", index + 1))?;
        let check = fields
            .next()
            .ok_or_else(|| format!("baseline line {} has no check", index + 1))?;
        let count = fields
            .next()
            .ok_or_else(|| format!("baseline line {} has no count", index + 1))?
            .parse::<usize>()
            .map_err(|error| {
                format!("baseline line {} has an invalid count: {error}", index + 1)
            })?;
        if fields.next().is_some() {
            return Err(format!("baseline line {} has extra fields", index + 1));
        }
        if counts
            .insert((path.to_owned(), check.to_owned()), count)
            .is_some()
        {
            return Err(format!("baseline line {} repeats an entry", index + 1));
        }
    }
    Ok(counts)
}

fn baseline_problems(
    observed: &BTreeMap<(String, String), usize>,
    baseline: &BTreeMap<(String, String), usize>,
    violations: &[Violation],
) -> Vec<String> {
    let mut problems = Vec::new();
    for ((path, check), count) in observed {
        let allowed = baseline
            .get(&(path.clone(), check.clone()))
            .copied()
            .unwrap_or(0);
        if *count > allowed {
            let locations: Vec<String> = violations
                .iter()
                .filter(|violation| {
                    violation.path.as_str() == path.as_str() && violation.check == check.as_str()
                })
                .take(3)
                .map(|violation| format!("{}:{}", violation.path, violation.line))
                .collect();
            problems.push(format!(
                "{path} has {count} `{check}` violations, baseline allows {allowed} (at {}); fix them or lower the baseline with {REGENERATE_BASELINE_ENV}=1 after review",
                locations.join(", ")
            ));
        }
    }
    for ((path, check), allowed) in baseline {
        let count = observed
            .get(&(path.clone(), check.clone()))
            .copied()
            .unwrap_or(0);
        if count < *allowed {
            problems.push(format!(
                "{path} has {count} `{check}` violations but the baseline still allows {allowed}; lower it with {REGENERATE_BASELINE_ENV}=1"
            ));
        }
    }
    problems
}

#[test]
fn source_hygiene() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    validate_allow_list(root);
    let (violations, allow_used) = scan_sources(root);
    let mut counts = BTreeMap::new();
    for violation in &violations {
        *counts
            .entry((violation.path.clone(), violation.check.to_owned()))
            .or_insert(0) += 1;
    }
    let baseline_path = root.join("tests").join(BASELINE_FILE);
    if std::env::var_os(REGENERATE_BASELINE_ENV).is_some() {
        let rendered = render_baseline(&counts);
        if rendered.is_empty() {
            if let Err(error) = fs::remove_file(&baseline_path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                panic!("remove empty baseline: {error}");
            }
        } else {
            fs::write(&baseline_path, rendered).expect("write baseline");
        }
    }
    let baseline = match fs::read_to_string(&baseline_path) {
        Ok(text) => parse_baseline(&text).expect("parse baseline"),
        Err(error) => {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotFound,
                "read baseline: {error}"
            );
            BTreeMap::new()
        }
    };
    let problems = baseline_problems(&counts, &baseline, &violations);
    assert!(
        problems.is_empty(),
        "style hygiene baseline mismatch:\n{}",
        problems.join("\n")
    );
    let unused: Vec<String> = ALLOW
        .iter()
        .zip(allow_used.iter())
        .filter(|(_, used)| !**used)
        .map(|(exception, _)| format!("{} in {}", exception.check, exception.path))
        .collect();
    assert!(
        unused.is_empty(),
        "unused allow-list entries must be removed: {}",
        unused.join(", ")
    );
}

#[test]
fn hex_color_literal_detection() {
    assert!(contains_hex_color_literal(r##"let color = "#5b8cff";"##));
    assert!(!contains_hex_color_literal(r##"let id = "#section";"##));
    assert!(!contains_hex_color_literal(r##"let id = "#5b8cf";"##));
}

#[test]
fn named_color_detection() {
    assert!(contains_named_color_call("div().bg(white())"));
    assert!(contains_named_color_call(
        "border_color(gpui_kit::transparent_white())"
    ));
    assert!(contains_named_color_call("text_color(black())"));
    assert!(!contains_named_color_call("div().bg(off_white())"));
    assert!(!contains_named_color_call(r#"let hint = "white()";"#));
}

#[test]
fn rgb_function_detection() {
    assert!(contains_rgb_function("bg(rgb(0xffffff))"));
    assert!(contains_rgb_function("bg(rgba(0xffffff, 0.5))"));
    assert!(contains_rgb_function("bg(hsla(0.0, 0.0, 0.0, 0.5))"));
    assert!(!contains_rgb_function(r#"let hint = "rgb(";"#));
}

#[test]
fn duration_detection() {
    assert!(contains_duration_call("Duration::from_millis(180)"));
    assert!(contains_duration_call(
        "std::time::Duration::from_secs_f32(0.5)"
    ));
    assert!(contains_duration_call("Duration::from_secs_f64(0.5)"));
    assert!(!contains_duration_call("MotionDuration::Fast"));
    assert!(is_const_declaration_line(
        "const QUERY_DEBOUNCE: Duration = Duration::from_millis(180);"
    ));
    assert!(is_const_declaration_line(
        "pub(crate) const AUTO_DISMISS_TIMEOUT: Duration = Duration::from_secs(5);"
    ));
    assert!(!is_const_declaration_line(
        "timer(Duration::from_millis(500));"
    ));
    let lines = [
        (1, "const PERSIST: Duration ="),
        (2, "    Duration::from_millis(500);"),
        (3, "timer(Duration::from_millis(500));"),
    ];
    assert!(is_const_duration(&lines, 1));
    assert!(!is_const_duration(&lines, 2));
}

#[test]
fn radius_detection() {
    assert!(contains_literal_radius(".rounded(px(2.))"));
    assert!(contains_literal_radius(".rounded_xs()"));
    assert!(contains_literal_radius(".rounded_3xl()"));
    assert!(contains_literal_radius(".rounded_t(px(4.))"));
    assert!(contains_literal_radius(".rounded_br(4.)"));
    assert!(!contains_literal_radius(".rounded(theme.style.radius.md)"));
    assert!(!contains_literal_radius(".rounded_full()"));
    assert!(!contains_literal_radius(
        r#"let hint = "// .rounded(px(4.))";"#
    ));
    assert!(!contains_literal_radius(
        r##"let hint = r#"// .rounded(px(4.))"#;"##
    ));
}

#[test]
fn shadow_detection() {
    assert!(contains_literal_shadow("let shadow = BoxShadow {"));
    assert!(contains_literal_shadow(".shadow_xs()"));
    assert!(contains_literal_shadow(".shadow_2xl()"));
    assert!(!contains_literal_shadow("fn focus_ring() -> BoxShadow {"));
    assert!(!contains_literal_shadow(
        ".shadow(vec![focus_ring(theme, false)])"
    ));
}

#[test]
fn type_size_detection() {
    assert!(contains_literal_type_size(".text_xs()"));
    assert!(contains_literal_type_size(".text_3xl()"));
    assert!(contains_literal_type_size(".text_size(px(12.))"));
    assert!(contains_literal_type_size(".line_height(px(20.))"));
    assert!(!contains_literal_type_size(
        ".text_size(scaled(metrics.size, cx))"
    ));
    assert!(!contains_literal_type_size(
        ".text_color(colors.text.primary)"
    ));
}

#[test]
fn xsmall_control_detection() {
    assert_eq!(
        xsmall_control_lines(
            "src/home/home.rs",
            &[(1, "action_button(id, enabled, cx).xsmall();")]
        ),
        vec![1]
    );
    assert_eq!(
        xsmall_control_lines(
            "src/workspace/workspace.rs",
            &[
                (10, "IconButton::new(id, icon, label)"),
                (11, "    .with_size("),
                (12, "        Size::XSmall,"),
                (13, "    )"),
            ]
        ),
        vec![12]
    );
    assert!(xsmall_control_lines(
        "src/workspace/file_tree.rs",
        &[(1, "Tag::new().with_size(Size::XSmall);")]
    )
    .is_empty());
    assert!(xsmall_control_lines(
        "src/agent/cards.rs",
        &[(1, "Icon::new(icon).xsmall();")]
    )
    .is_empty());
    assert!(xsmall_control_lines(
        "src/workspace/workspace.rs",
        &[(1, "IconButton::new(id, icon, label).with_size(Size::Small);")]
    )
    .is_empty());
    assert_eq!(
        xsmall_control_lines(
            "src/home/home.rs",
            &[(
                1,
                "IconButton::new(id, icon, label).with_size(ComponentSize::XSmall);"
            )]
        ),
        vec![1]
    );
    assert!(xsmall_control_lines(
        "src/design/choice.rs",
        &[(1, "IconButton::new(id, icon, label).with_size(Size::XSmall);")]
    )
    .is_empty());
    assert!(xsmall_control_lines(
        "src/home/home.rs",
        &[(1, "let size = Size::XSmall;")]
    )
    .is_empty());
}

#[test]
fn theme_read_detection() {
    assert!(reads_theme_directly("cx.theme().muted_foreground"));
    assert!(reads_theme_directly(
        "cx.global::<AppTheme>().theme().primary"
    ));
    assert!(!reads_theme_directly("theme.style.radius.md"));
    assert!(!reads_theme_directly("cx.global::<AppTheme>()"));
}

#[test]
fn cursor_detection() {
    assert!(uses_link_cursor("control.cursor_pointer()"));
    assert!(uses_link_cursor("CursorStyle::PointingHand"));
    assert!(calls_clickable("clickable(button, enabled)"));
    assert!(!calls_clickable("unclickable(button)"));
    assert!(!uses_link_cursor("control.cursor_default()"));
}

#[test]
fn state_style_detection() {
    assert!(styles_interaction_state(
        ".hover(|style| style.bg(colors.state.hover))"
    ));
    assert!(styles_interaction_state("row.active(|style| style)"));
    assert!(!styles_interaction_state(".focus_visible(|style| style)"));
}

#[test]
fn icon_detection() {
    assert_eq!(icon_names("Icon::new(IconName::Folder)"), vec!["Folder"]);
    assert_eq!(
        icon_names("IconName::X, IconName::Delete"),
        vec!["X", "Delete"]
    );
    assert_eq!(icon_names("IconName::FolderOpen"), vec!["FolderOpen"]);
    assert!(icon_names(r#"let hint = "IconName::Folder";"#).is_empty());
    assert!(is_concept_icon("Folder"));
    assert!(is_concept_icon("Clapperboard"));
    assert!(!is_concept_icon("Rocket"));
    assert!(is_superseded_icon("X"));
    assert!(is_superseded_icon("Delete"));
    assert!(!is_superseded_icon("Trash"));
}

#[test]
fn gradient_detection() {
    assert!(contains_gradient("linear_gradient(0., &[from, to])"));
    assert!(!contains_gradient("cover_gradient(seed)"));
}

#[test]
fn format_detection() {
    assert!(contains_format_violation("let size = bytes / 1024;"));
    assert!(contains_format_violation("const MAX: usize = 4 * 1024;"));
    assert!(contains_format_violation(
        "let stamp = time.format(\"%Y-%m-%d\");"
    ));
    assert!(contains_format_violation("let label = \"2 min ago\";"));
    assert!(contains_format_violation("let label = \"3 分钟前\";"));
    assert!(!contains_format_violation("format!(\"{count}\")"));
    assert!(!contains_format_violation("let label = \"当前项目\";"));
}

#[test]
fn animation_frame_detection() {
    assert!(contains_animation_frame(
        "window.request_animation_frame(callback)"
    ));
    assert!(!contains_animation_frame("window.request_layout()"));
}

#[test]
fn file_picker_detection() {
    assert!(contains_raw_file_picker("rfd::AsyncFileDialog::new()"));
    assert!(!contains_raw_file_picker("platform::pick_folder()"));
}

#[test]
fn image_detection() {
    assert!(contains_image_reencode("image::open(path)"));
    assert!(contains_image_reencode("ImageFormat::Png"));
    assert!(!contains_image_reencode("ImageFormat::Jpeg"));
}

#[test]
fn comment_detection() {
    assert!(is_comment_line("// hidden"));
    assert!(is_comment_line("   /* hidden */"));
    assert!(!is_comment_line("let url = \"https://example.com\";"));
    assert!(!is_comment_line("let share = \"//server/share\";"));
    assert!(!is_comment_line("let text = \"/* not a comment */\";"));
}

#[test]
fn other_hygiene_detection() {
    assert!(contains_std_fs("let text = std::fs::read_to_string(path);"));
    assert!(contains_debug_print("println!(\"value\")"));
    assert!(contains_debug_print("eprintln!(\"value\")"));
    assert!(contains_debug_print("dbg!(value)"));
    assert!(!contains_debug_print("logging::info!(\"value\")"));
}

#[test]
fn test_modules_are_not_scanned() {
    let text =
        "#[cfg(test)]\nmod tests {\n    fn helper() { let text = \"}\"; }\n}\nfn production() {}\n";
    assert_eq!(production_lines(text), vec![(5, "fn production() {}")]);
}

#[test]
fn baseline_round_trips() {
    let mut counts = BTreeMap::new();
    counts.insert(("src/a.rs".to_owned(), CHECK_COLOR_HEX.to_owned()), 2);
    counts.insert(("src/b.rs".to_owned(), CHECK_ICON_CONCEPT.to_owned()), 1);
    let rendered = render_baseline(&counts);
    assert_eq!(rendered, "src/a.rs color_hex 2\nsrc/b.rs icon_concept 1\n");
    assert_eq!(parse_baseline(&rendered).expect("parse baseline"), counts);
    assert!(parse_baseline("src/a.rs color_hex\n").is_err());
    assert!(parse_baseline("src/a.rs color_hex 1 2\n").is_err());
    assert!(parse_baseline("src/a.rs color_hex 1\nsrc/a.rs color_hex 2\n").is_err());
}

#[test]
fn baseline_counts_report_growth_and_staleness() {
    let mut baseline = BTreeMap::new();
    baseline.insert(("src/a.rs".to_owned(), CHECK_COLOR_HEX.to_owned()), 2);
    let mut observed = baseline.clone();
    assert!(baseline_problems(&observed, &baseline, &[]).is_empty());
    observed.insert(("src/a.rs".to_owned(), CHECK_COLOR_HEX.to_owned()), 3);
    let problems = baseline_problems(&observed, &baseline, &[]);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("baseline allows 2"));
    observed.insert(("src/a.rs".to_owned(), CHECK_COLOR_HEX.to_owned()), 1);
    let problems = baseline_problems(&observed, &baseline, &[]);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("still allows 2"));
    observed.insert(("src/b.rs".to_owned(), CHECK_RADIUS.to_owned()), 1);
    let problems = baseline_problems(&observed, &baseline, &[]);
    assert_eq!(problems.len(), 2);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("src/b.rs has 1 `radius`"))
    );
}
