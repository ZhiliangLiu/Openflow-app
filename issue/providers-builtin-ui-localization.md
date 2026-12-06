# 内置供应商 UI 元数据的本地化

模块：providers

## 来龙去脉

`ProviderDescriptor` 通过 `label`、`icon`、`readme` 和 `rules` 把供应商元数据交给界面。火山内置适配器目前直接带着中文的规则标题、校验消息和说明文字；模板与插件的规则则来自用户或插件数据。

## 影响

内置供应商的表单文案没有走 `ui` 的本地化键，切换语言时不会翻译；业务 crate 中也出现了用户可见文案。

## 建议下一步

决定内置供应商元数据的归属：要么由 `ui` 按稳定字段名提供本地化标签和校验消息，`providers` 只给字段与默认值；要么在 descriptor 中使用文案键并由 `ui` 解析。模板和插件数据保持不透明，不参与宿主本地化。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
