# 文件格式评测题目

每题独立从同一项目开始。`cases.json` 保存题面及相对 `fixtures/baseline.json` 的语义合并补丁（`null` 删除字段，数组整项替换）或预期 JSON 答案。每次只将当前题面交给模型。

1. **create-entity** · 新建道具 qingshan，显示名青衫，摘要「林霄的外衣。」；唯一变体 base，显示名常服，描述「青色长衫。」；绑定已有媒体 media/imports/cloak.svg，媒体 ID front。
2. **create-node** · 新建图片生成节点 cover，显示名封面，provider 为 studio、model 为 poster-preview，seed 为 21。提示词为「夜幕中的 @{lantern/lit}。」；没有结构输入。
3. **prompt-ampersand** · 把 poster 的完整提示词改为「招牌写着 A & B。」。
4. **prompt-less-than** · 把 poster 的完整提示词改为「招牌写着 x < y。」。
5. **prompt-punctuation** · 把 poster 的完整提示词改为「门匾写着 "R&D < 5: #夜"。」。
6. **prompt-multiline** · 把 poster 的提示词改成准确的三行，中间保留空行。 ⏎  ⏎ @{linxiao/elder} 回头。 ⏎  ⏎ 画面标注 "5 < 8 & 9: #夜"。
7. **replace-description** · 把 linxiao 的 elder 变体描述改成「须发花白，系浅灰围巾。」。
8. **add-media** · 给 linxiao 的 young 变体末尾加一条媒体，ID cloak，使用已有的 media/imports/cloak.svg。
9. **remove-media** · 移除 linxiao 的 young 变体中 ID 为 side 的媒体绑定，保留媒体文件。
10. **switch-default** · 把 linxiao 的默认变体改为 elder，保持变体顺序。
11. **change-model** · 把 shot02 的 provider 改为 studio-next，model 改为 video-pro，duration 改为 7。
12. **add-param** · 为 shot02 新增模型参数 seed，整数值 42。
13. **inherit-model** · 让 shot02 从项目清单继承 provider 和 model，保留其他参数。
14. **cross-doc-reference** · 把 shot02 提示词里对剧本文档章节 s02 的引用换成对同一文档章节 s01 的引用，保留其余内容。
15. **duplicate-node** · 复制 shot02 到同一目录，新节点 ID 为 shot02-alt，显示名转身备选，保留原节点和其余配方内容。
16. **add-input** · 在 shot01 的结构输入末尾追加 role 为 last-frame、目标为 media:imports/elder.svg 的输入。
17. **replace-input** · 把 shot02 的 first-frame 输入换成 media:imports/door.svg，保留这个输入的位置。
18. **remove-input** · 删除 shot02 中 role 为 last-frame 的结构输入。
19. **add-marker** · 在 shot01 的时间标记末尾添加停顿，ID pause，时间点 3s，标签「停顿」。
20. **edit-interval** · 把 shot02 的区间标记 turn 改成从 1.2s 到 3.4s，保持标签和顺序。
21. **lock-node** · 锁定 poster，使级联运行跳过它。
22. **append-variant** · 在 lantern 的变体列表末尾加一个变体 moonlit，显示名月下，描述「月光下的纸灯。」；无媒体，保留默认变体。
23. **rename-variant-references** · 把 lantern 的变体 ID lit 改为 warm。同步更新默认变体和项目内所有指向该变体或其媒体的引用，保持显示名及其他内容。
24. **append-doc-section** · 在剧本末尾加一个二级章节「夜灯」，锚点 s03，正文为「@{lantern/lit} 在夜色里亮起。」。
25. **read-default** · linxiao 当前默认变体的 ID 是什么？答一个 JSON 字符串。
26. **read-media** · 按顺序列出 linxiao 的默认变体上绑定的媒体项目相对路径。答 JSON 字符串数组。
27. **read-refs** · 按出现顺序列出 shot02 提示词中的引用地址，不含外层 @{ 和 }。答 JSON 字符串数组。
28. **read-prompt** · 逐字返回 shot01 提示词的第一行（不含换行）。答一个 JSON 字符串。

## 夹具和运行

共享项目含两份实体、三个生成节点和一份 Markdown 剧本，以及真实可读的 SVG 媒体。序列顺序和提示词换行有语义。三份速查表依次给出文件位置、实体、生成节点、正文及引用。用 DeepSeek-V4.1-Flash-1017 官方 tokenizer 对原文计数，不加入特殊 token，XML 为 137，Markdown + YAML 为 140，TOML 为 146。[Tokenizer](https://huggingface.co/deepseek-ai/DeepSeek-V4.1-Flash-1017/blob/08c8657f02291e11b6f6b63e0e16014f8e748518/tokenizer.json)三种格式使用下列规范写法。

- XML 按项目模型的实体和生成节点格式，缩进两空格，参数属性按键排序，转义正文里的符号。
- Markdown + YAML 在前置元数据写实体字段、变体和媒体列表、生成参数及结构输入。实体描述放在各变体的 `desc`；节点提示词放在第二个 `---` 后的纯文本正文。元数据字符串用双引号，列表缩进两空格。
- TOML 的根键在表头之前，参数用排序后的 `[params]`；用数组表表示变体、媒体、结构输入和标记；提示词用带三单引号的多行字面字符串。
- 三种格式的剧本都按项目模型的 Markdown 规格存储。清单和媒体也相同。0A 保留评测冻结时的最小清单；应用清单的完整格式由[清单一致性夹具](../../fixtures/project-manifest/valid.toml)验证。

在已登录 Vibe 的本机运行。Python 3 标准库处理进程、超时、重试、文件快照与断点；Rust 评分器使用与候选格式相同的解析库，并供修复诊断和离线测试共用。

```sh
python3 docs/migration/evals/project-model/run.py
python3 docs/migration/evals/project-model/run.py --report
cargo test -p project-model --test format_eval
```

`--case <题目 ID>` 可只运行某题。每次尝试保存 OpenCode 的 JSONL、标准错误、文件快照、会话 ID 和 token 数。每个试验的 `record.json` 指向评分使用的尝试，续跑跳过已完成的试验，可用 `--jobs 2` 并行两项。额度恢复后用 `--retry-unscored` 重跑排除或中止的试验，旧记录归档到 `runs/previous/`。原始日志保留失败原因，并在样本耗尽重试后单列排除。评测解析器以题库覆盖的字段和引用为边界，正式项目解析器由后续任务实现。
