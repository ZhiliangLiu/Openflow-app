# 插件供应商的配置与密钥没有绑定到实例

模块：providers

## 来龙去脉

模块规格规定：插件实例在构建时绑定自己的配置与密钥，注册表只登记已绑定的实例及其 `MediaProviderConfig`，`connection_revision` 由宿主保存、与 `adapter_identity` 相互独立。旧版供应商的密钥放在 `settings.mediaProviderConfigs.<id>.apiKey`。

## 当前缺口

`crates/providers/src/contracts.rs` 的 `ProviderRegistry::register_plugin(plugin)` 不带配置，内部调用 `register_plugin_with_config` 并把 `connection_revision` 设成 `adapter_identity`；同一份配置变更因此无法被检查点识别，身份与连接两项也互相牵连。`PluginContext` 不携带配置，插件拿不到密钥的约定也没有写进端口。

## 影响

用户更换密钥或地址后，旧检查点看起来仍匹配，或在升级插件后被当成连接变更而拒绝恢复；Wasm 供应商的凭据注入方式没有统一约定。

## 建议下一步

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) 删除不带配置的 `register_plugin`，把带配置的登记改名为 `register_plugin`，并禁止由一项推导另一项。
2. 在 `tests/media_recovery.rs` 增加"连接修订变化而身份不变"与"身份变化而连接修订不变"两种用例。
3. 收口条件：`cargo test -p providers --locked --test media_recovery` 通过，且 `rg "register_plugin_with_config" crates` 无结果。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [plugins 模块规格](../../docs/migration/modules/plugins.md)
