# Colab 供应商与 Wasm 宿主

模块：providers

## 来龙去脉

旧 Toonflow 的 Colab 适配仓库用 `providers/colab.ts` 把本地 `colab-plugin` 客户端接到 Qwen Image 和 MiniMax H3。该供应商走 `127.0.0.1` 上的 `/native/image`、`/native/video` 任务桥，需要先等服务和显式就绪检查，再提交任务，保存 `jobId + kind`，轮询状态并下载二进制结果；保存任务 ID 失败时会主动取消远端任务，视频最长等待 45 分钟。新应用不运行 JS，因此确定把它做成 Rust 编写的 WIT 组件，经 `plugins` 的 provider 世界由 `app` 适配到 `providers::MediaProviderPlugin`。

## 当前缺口

`providers` 只定义了 `MediaProviderPlugin`、检查点和 fake 端口测试，没有真实 Colab 组件。`plugins` 的 provider 世界尚未定义生成、恢复、取消、描述符和任务数据的导出；`HostServices` 还没有二进制 HTTP 句柄、按配置精确限定的动态 `127.0.0.1:<port>` 网络权限、配置与凭据注入、取消和期限传递。`docs/migration/tasks/plugins.md` 尚不存在，`app` 的 Wasm 供应商装配也未实现。

## 影响

使用旧 Colab 供应商的项目在新应用中暂时无法生成图片或视频。没有真实 Wasm 组件，Wasm 路径只经过 fake 验证，宿主权限、二进制传输和取消语义没有端到端证据。

## 建议下一步

1. 先更新 `docs/migration/modules/plugins.md` 的 provider 世界和 `HostServices`，补 `tasks/plugins.md`；`providers` 一侧的契约（`remote_id: Option<String>`、`legacy_task_data`、按实例绑定配置）由 [PRV-1](../docs/migration/tasks/remediation.md#prv-1) 提供。
2. 实现 Rust WIT 组件和 `app` 适配器。二进制结果由宿主句柄接收，避免 100 MiB 视频复制进插件线性内存；网络权限只允许配置的本地客户端源，不能放行整个 localhost。
3. 按 [PRV-9](../docs/migration/tasks/remediation.md#prv-9) 在 `providers` 用脚本化 fake 复现旧 `providers.test.mjs` 的提交、轮询、恢复、保存失败后继续（不取消远端）、取消不取消远端和重试场景，作为组件的行为基线。
4. 收口条件：`cargo test -p providers --locked --test plugin_port` 通过；真实 Colab 组件在 `app` 集成测试中通过同一组场景。

## 相关

- [providers 模块规格](../docs/migration/modules/providers.md)
- [providers 施工单](../docs/migration/tasks/providers.md)
- [修复施工单 PRV-1](../docs/migration/tasks/remediation.md#prv-1)
- [修复施工单 PRV-9](../docs/migration/tasks/remediation.md#prv-9)
- [plugins 模块规格](../docs/migration/modules/plugins.md)
