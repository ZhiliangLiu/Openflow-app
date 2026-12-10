use std::fmt::{self, Display, Formatter};

use roxmltree::{Document, Node, NodeType};
use serde_json::{Map, Value, json};
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::ScanError;
use yaml_rust2::{Yaml, YamlLoader};

pub struct Issue {
    file: String,
    line: usize,
    column: usize,
    code: &'static str,
    message: String,
}

impl Display for Issue {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}:{}:{} [{}] {}",
            self.file,
            self.line,
            self.column,
            self.code,
            self.message.replace('\n', " ")
        )
    }
}

impl Issue {
    pub fn new(file: &str, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            line: 1,
            column: 1,
            code,
            message: message.into(),
        }
    }

    pub fn at(mut self, line: usize, column: usize) -> Self {
        self.line = line;
        self.column = column;
        self
    }

    pub fn is_parse_error(&self) -> bool {
        self.code.starts_with("parse.")
    }
}

fn json_from_yaml(value: Yaml) -> Result<Value, String> {
    match value {
        Yaml::Boolean(value) => Ok(json!(value)),
        Yaml::Integer(value) => Ok(json!(value)),
        Yaml::Real(value) => value
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| format!("不支持的数值 {value}")),
        Yaml::String(value) => Ok(Value::String(value)),
        Yaml::Null => Ok(Value::Null),
        Yaml::Array(list) => list
            .into_iter()
            .map(json_from_yaml)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Yaml::Hash(entries) => entries
            .into_iter()
            .map(|(key, value)| {
                let Yaml::String(key) = key else {
                    return Err("元数据的键必须是字符串".to_owned());
                };
                Ok((key, json_from_yaml(value)?))
            })
            .collect::<Result<Map<_, _>, _>>()
            .map(Value::Object),
        Yaml::BadValue | Yaml::Alias(_) => Err("无效的 YAML 值".to_owned()),
    }
}

fn yaml_metadata(file: &str, header: &str) -> Result<Map<String, Value>, Issue> {
    let report = |error: ScanError| {
        Issue::new(file, "parse.yaml", error.info())
            .at(error.marker().line() + 1, error.marker().col() + 1)
    };
    let mut parser = Parser::new_from_str(header);
    loop {
        let (event, mark) = parser.next_token().map_err(report)?;
        let forbidden = match event {
            Event::Scalar(_, _, anchor, tag)
            | Event::MappingStart(anchor, tag)
            | Event::SequenceStart(anchor, tag) => anchor != 0 || tag.is_some(),
            Event::Alias(_) => true,
            Event::StreamEnd => break,
            Event::Nothing
            | Event::StreamStart
            | Event::DocumentStart
            | Event::DocumentEnd
            | Event::MappingEnd
            | Event::SequenceEnd => false,
        };
        if forbidden {
            return Err(
                Issue::new(file, "parse.yaml", "前置元数据不接受标签、锚点或别名")
                    .at(mark.line() + 1, mark.col() + 1),
            );
        }
    }
    let mut documents = YamlLoader::load_from_str(header).map_err(report)?;
    if documents.len() == 1
        && let Some(document) = documents.pop()
        && let Value::Object(metadata) = json_from_yaml(document)
            .map_err(|message| Issue::new(file, "semantic.metadata", message))?
    {
        return Ok(metadata);
    }
    Err(Issue::new(file, "parse.yaml", "需要一个前置元数据映射"))
}

fn markdown(file: &str, source: &str, category: &str) -> Result<Value, Issue> {
    let Some(header) = source.strip_prefix("---\n") else {
        return Err(Issue::new(file, "parse.front_matter", "缺少起始 ---"));
    };
    let mut offset = 0;
    for line in header.split_inclusive('\n') {
        if line.trim_end_matches('\n') == "---" {
            let metadata = header
                .get(..offset)
                .ok_or_else(|| Issue::new(file, "parse.front_matter", "无法读取前置元数据"))?;
            let body = header
                .get(offset + line.len()..)
                .ok_or_else(|| Issue::new(file, "parse.front_matter", "无法读取正文"))?;
            let mut object = yaml_metadata(file, metadata)?;
            let body = body.strip_prefix('\n').unwrap_or(body);
            match category {
                "docs" => {
                    if object.insert("body".into(), json!(body)).is_some() {
                        return Err(Issue::new(file, "semantic.metadata", "body 应写在正文"));
                    }
                }
                "nodes" => {
                    if object
                        .insert(
                            "prompt".into(),
                            json!(body.strip_suffix('\n').unwrap_or(body)),
                        )
                        .is_some()
                    {
                        return Err(Issue::new(file, "semantic.metadata", "prompt 应写在正文"));
                    }
                }
                "entities" if !body.trim().is_empty() => {
                    return Err(Issue::new(
                        file,
                        "semantic.metadata",
                        "实体描述应写在变体的 desc 中",
                    ));
                }
                _ => {}
            }
            return Ok(Value::Object(object));
        }
        offset += line.len();
    }
    Err(Issue::new(file, "parse.front_matter", "缺少结束 ---"))
}

fn toml(file: &str, source: &str) -> Result<Value, Issue> {
    let value = source.parse::<toml::Table>().map_err(|error| {
        let (line, column) = error
            .span()
            .and_then(|span| source.get(..span.start))
            .map_or((1, 1), |prefix| {
                (
                    prefix.bytes().filter(|byte| *byte == b'\n').count() + 1,
                    prefix
                        .rsplit('\n')
                        .next()
                        .map_or(1, |line| line.chars().count() + 1),
                )
            });
        Issue::new(file, "parse.toml", error.message()).at(line, column)
    })?;
    serde_json::to_value(value)
        .map_err(|error| Issue::new(file, "semantic.toml", error.to_string()))
}

fn xml_issue(file: &str, element: Node<'_, '_>, message: impl Into<String>) -> Issue {
    let position = element.document().text_pos_at(element.range().start);
    Issue::new(file, "semantic.xml", message).at(position.row as usize, position.col as usize)
}

fn xml_attributes(file: &str, element: Node<'_, '_>) -> Result<Map<String, Value>, Issue> {
    let mut values = Map::new();
    let kind = element.tag_name().name();
    let allowed: &[&str] = match kind {
        "entity" => &["id", "kind", "name", "default-variant"],
        "variant" => &["id", "name"],
        "media" => &["id", "src"],
        "text-gen" | "image-gen" | "video-gen" | "audio-gen" => &["id", "name", "locked"],
        "ref" => &["role", "target"],
        "marker" => &["id", "label", "t", "start", "end"],
        _ => &[],
    };
    for attribute in element.attributes() {
        let name = attribute.name();
        if attribute.namespace().is_some() || (kind != "params" && !allowed.contains(&name)) {
            return Err(xml_issue(file, element, format!("意外的 {name} 属性")));
        }
        let raw = attribute.value();
        let value = match (kind, name) {
            ("params", "duration" | "seed") => raw.parse::<i64>().ok().map(|value| json!(value)),
            (_, "locked") => raw.parse::<bool>().ok().map(|value| json!(value)),
            _ => Some(json!(raw)),
        };
        values.insert(
            name.to_owned(),
            value.ok_or_else(|| xml_issue(file, element, format!("{name} 的值类型有误")))?,
        );
    }
    Ok(values)
}

fn addresses(source: &str) -> Vec<&str> {
    source
        .match_indices("@{")
        .filter(|(offset, _)| {
            !source
                .get(..*offset)
                .is_some_and(|prefix| prefix.ends_with('\\'))
        })
        .filter_map(|(offset, _)| {
            let (address, _) = source.get(offset + 2..)?.split_once('}')?;
            (!address.contains(['<', '&', '{'])).then_some(address)
        })
        .collect()
}

fn xml_text(file: &str, element: Node<'_, '_>, source: &str) -> Result<Value, Issue> {
    if element.attributes().len() != 0 || element.children().any(|child| child.is_element()) {
        return Err(xml_issue(file, element, "必须是纯文本"));
    }
    let mut text = String::new();
    let mut original_addresses = Vec::new();
    for child in element.children().filter(|child| child.is_text()) {
        text.push_str(child.text().unwrap_or_default());
        let original = source
            .get(child.range())
            .ok_or_else(|| xml_issue(file, child, "无法定位文本"))?;
        original_addresses.extend(addresses(original));
    }
    if original_addresses != addresses(&text) {
        return Err(xml_issue(
            file,
            element,
            "引用地址在 XML 正文中必须原样写入",
        ));
    }
    Ok(Value::String(text))
}

fn xml_object(
    file: &str,
    element: Node<'_, '_>,
    source: &str,
) -> Result<Map<String, Value>, Issue> {
    let kind = element.tag_name().name();
    let mut object = xml_attributes(file, element)?;
    for child in element.children() {
        if child.is_text() && !child.text().unwrap_or_default().trim().is_empty() {
            return Err(xml_issue(file, child, "此处不接受文本"));
        }
        if !child.is_element() {
            continue;
        }
        let field = child.tag_name().name();
        let value = match (kind, field) {
            ("entity", "variant")
            | ("variant", "media")
            | ("inputs", "ref")
            | ("markers", "marker") => {
                let plural = match field {
                    "variant" => "variants",
                    "media" => "media",
                    "ref" => "list",
                    "marker" => "list",
                    _ => return Err(xml_issue(file, child, "未知列表元素")),
                };
                let entries = object.entry(plural).or_insert_with(|| json!([]));
                let entries = entries
                    .as_array_mut()
                    .ok_or_else(|| xml_issue(file, child, format!("{plural} 应是列表")))?;
                entries.push(Value::Object(xml_object(file, child, source)?));
                continue;
            }
            ("entity", "summary") | ("variant", "desc") => xml_text(file, child, source)?,
            ("text-gen" | "image-gen" | "video-gen" | "audio-gen", "prompt") => {
                xml_text(file, child, source)?
            }
            ("text-gen" | "image-gen" | "video-gen" | "audio-gen", "params") => {
                Value::Object(xml_object(file, child, source)?)
            }
            ("text-gen" | "image-gen" | "video-gen" | "audio-gen", "inputs" | "markers") => {
                let mut wrapper = xml_object(file, child, source)?;
                wrapper.remove("list").unwrap_or_else(|| json!([]))
            }
            _ => return Err(xml_issue(file, child, format!("意外的 <{field}>"))),
        };
        if object.insert(field.into(), value).is_some() {
            return Err(xml_issue(file, child, format!("重复的 {field}")));
        }
    }
    Ok(object)
}

fn xml(file: &str, source: &str, category: &str) -> Result<Value, Issue> {
    let document = Document::parse(source).map_err(|error| {
        let position = error.pos();
        Issue::new(file, "parse.xml", error.to_string())
            .at(position.row as usize, position.col as usize)
    })?;
    if let Some(instruction) = document
        .descendants()
        .find(|node| node.node_type() == NodeType::PI)
    {
        return Err(xml_issue(file, instruction, "不接受自定义处理指令"));
    }
    if let Some(element) = document
        .descendants()
        .filter(Node::is_element)
        .find(|element| element.tag_name().namespace().is_some() || element.namespaces().len() > 1)
    {
        return Err(xml_issue(file, element, "不接受命名空间"));
    }
    let element = document.root_element();
    let kind = element.tag_name().name();
    let mut object = xml_object(file, element, source)?;
    match (category, kind) {
        ("entities", "entity") => {}
        ("nodes", "text-gen" | "image-gen" | "video-gen" | "audio-gen") => {
            if object.insert("kind".into(), json!(kind)).is_some() {
                return Err(xml_issue(file, element, "节点类型由根标签指定"));
            }
        }
        _ => return Err(xml_issue(file, element, format!("意外的根标签 <{kind}>"))),
    }
    Ok(Value::Object(object))
}

pub fn parse(file: &str, source: &str, category: &str, format: &str) -> Result<Value, Issue> {
    let source = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n");
    let format = if category == "docs" { "md" } else { format };
    let mut value = match format {
        "xml" => xml(file, &source, category)?,
        "md" => markdown(file, &source, category)?,
        "toml" => toml(file, &source)?,
        _ => return Err(Issue::new(file, "parse.format", "未知的格式")),
    };
    if let Some(object) = value.as_object_mut() {
        if category == "entities" {
            if let Some(variants) = object.get_mut("variants").and_then(Value::as_array_mut) {
                for variant in variants.iter_mut().filter_map(Value::as_object_mut) {
                    variant.entry("media").or_insert_with(|| json!([]));
                }
                if let Some(first) = variants
                    .first()
                    .and_then(|variant| variant.get("id"))
                    .cloned()
                {
                    object.entry("default-variant").or_insert(first);
                }
            }
        } else if category == "nodes" {
            object.entry("locked").or_insert(json!(false));
            object.entry("inputs").or_insert_with(|| json!([]));
            object.entry("markers").or_insert_with(|| json!([]));
        }
    }
    Ok(value)
}
