# 媒体产物下载未执行期限、重定向与内容校验规则

模块：providers

## 来龙去脉

旧版下载产物时校验 100 MB 上限、按魔数检测 MIME、只接受白名单扩展名并区分地址过期（`master:apps/server/src/utils/media/generation.ts` 的 `downloadAsset`、`assetBytes`）。模块规格的[下载](../../docs/migration/modules/providers.md#download)一节把这些规则与 `MediaTimeouts.download`、重定向和进度码一并写成契约。

## 当前缺口

`crates/providers/src/media.rs` 中：

- 共享 HTTP 客户端以 `redirect::Policy::none()` 创建，CDN 重定向的签名地址无法下载；
- `MediaTimeouts.download` 没有被读取，下载只有固定的请求超时；
- 没有按魔数检测 MIME，也没有核对扩展名白名单，供应商声明的类型直接被采信；
- 没有 `providers.submitting` 与 `providers.downloading` 进度码，宿主看不到提交与下载阶段；
- 重定向目标没有协议、用户信息和私网检查。

## 影响

使用重定向 CDN 的供应商无法下载结果；挂起的下载不受下载期限约束；供应商返回错误类型或伪装类型的文件时会被保存为合法产物；界面无法显示提交与下载进度。

## 建议下一步

1. 在 [PRV-2](../../docs/migration/tasks/remediation.md#prv-2) 实现下载规则：重定向最多 5 次且逐跳校验、跨主机不带认证、`download` 期限、魔数检测与白名单、进度码。
2. 用 `wiremock` 覆盖重定向成功与被拒、期限超时、伪装 MIME、超过 100 MiB、进度码顺序。
3. 收口条件：`cargo test -p providers --locked --test media_download` 通过。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-2](../../docs/migration/tasks/remediation.md#prv-2)
- [providers-signed-url-refresh](providers-signed-url-refresh.md)
