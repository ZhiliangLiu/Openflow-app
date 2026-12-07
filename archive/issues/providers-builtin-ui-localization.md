# 内置供应商 UI 元数据的本地化

模块：providers

## 来龙去脉

`ProviderDescriptor` 通过 `label`、`icon`、`readme` 和 `rules` 把供应商元数据交给界面。模块规格规定内置适配器的 `rules` 只含本地化键（`titleKey`、`messageKey`），由 `ui` 按键解析；模板与插件的 `rules` 保持不透明。

## 当前缺口

`crates/providers/src/builtin.rs` 的火山描述符仍直接带着中文的规则标题、校验消息和说明文字，没有 `titleKey` / `messageKey`；`ui` 施工单里也没有对应键。业务 crate 因此含有用户可见文案，切换语言时不会翻译。

## 影响

内置供应商的表单文案没有走 `ui` 的本地化键，切换语言时不会翻译；违反"业务 crate 不产生 UI 字符串"的规则。

## 建议下一步

1. 在 `builtin.rs` 把火山规则的标题与校验消息改为带供应商 ID 前缀的键，descriptor 里不再出现自然语言。
2. 把键、`en` 与 `zh-CN` 文本交给 `ui` 施工单；旧版文案对应的旧键从 `resources/i18n/` 查出并在新键旁列出。
3. 收口条件：`cargo test -p providers --locked --test builtin_adapter` 中的断言"描述符所有 `rules` 字符串值都是键、不含 CJK 字符"通过；`ui` 的键齐全性检查通过。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-5](../../docs/migration/tasks/remediation.md#prv-5)
