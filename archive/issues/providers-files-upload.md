# 文本请求缺少 DeepSeek 文件上传与缓存

模块：providers

## 来龙去脉

旧版对 DeepSeek 的三种协议端点把图片先上传为文件再以文件 ID 引用，缓存 7 天，文件失效时替换后重试一次（`master:apps/server/src/utils/ai/files.ts`）。没有 Anthropic Files 适配器。模块规格的 master 参考与契约说明列出了范围、限额（64 MiB、200 MiB、600 张）和重试规则，缓存由 `app` 经 `FileCache` 实现。

## 当前缺口

`crates/providers/src/text.rs` 只会把图片内联到请求体，没有 DeepSeek 的上传、缓存、`FileCache` 端口、失效 ID 重试，也没有对视频输入给出 DeepSeek 的说明文本；`ProviderConfig` 没有按来源识别 DeepSeek 端点。

## 影响

使用 DeepSeek 且附带较多或较大图片的对话会触碰请求体预算而失败，旧版可以正常发送。

## 建议下一步

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) 定义 `FileCache`、`FileCacheKey`、`CachedFile` 与 `TextClient::with_file_cache`。
2. [PRV-3](../../docs/migration/tasks/remediation.md#prv-3) 实现来源识别、上传（`Connection: close`、7 天过期、过期时间校验）、替换引用、失效重试一次和限额；`app` 提供落盘缓存。
3. 用 `wiremock` 覆盖三种协议的上传、缓存命中、过期、失效 ID 重试、超限。
4. 收口条件：`cargo test -p providers --locked --test text_files` 通过。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [修复施工单 PRV-3](../../docs/migration/tasks/remediation.md#prv-3)
- [remediation APP-11](../../docs/migration/tasks/remediation.md#app-11)
