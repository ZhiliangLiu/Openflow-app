# workspace 的旧设置和旧项目包只有合成夹具

模块：workspace

## 来龙去脉

`master` 不跟踪用户的 `settings.json` 或项目目录。`workspace` 的旧格式测试使用 `crates/workspace/tests/fixtures/legacy-settings.json` 和 `legacy-project.zip`，两份都是按 `master` 的 `conf` 格式与项目布局合成的脱敏样本，[验收](../../docs/migration/modules/workspace.md#acceptance-and-tests)据此编写。

## 当前缺口

没有由旧版写入代码生成的设置文件或项目包。旧设置中的未知顶层键、`stores["openflow.projectList"]` 的额外字段、`sceneList`、旧项目 ZIP 的边界条目和权限/时间戳组合尚未在旧版真实写出的字节上验证；`conf` 的序列化细节（缩进、键序）只来自推断。

## 影响

真实用户设置或项目包可能出现合成夹具没有的形状：打开失败、未知字段丢失、项目列表被改写，或 ZIP 导入拒绝合法旧条目。

## 建议下一步

1. 按 [WS-10](../../docs/migration/tasks/remediation.md#ws-10) 的步骤，在 `master` 工作树用旧版 `conf` 包写出设置文件，用旧版 `fflate` 打包流程生成项目 ZIP，路径和内容全部为虚构值。
2. 把生成物放入 `crates/workspace/tests/fixtures/` 的新文件，重跑设置往返、项目列表、ZIP 展开和同名冲突测试。
3. 收口条件：`cargo test -p workspace --locked --test settings --test archive` 使用新夹具通过，PR 说明写明生成命令、脱敏方式和未覆盖的旧字段。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#acceptance-and-tests)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-10](../../docs/migration/tasks/remediation.md#ws-10)
- [旧设置夹具](../../crates/workspace/tests/fixtures/legacy-settings.json)
- [旧项目包夹具](../../crates/workspace/tests/fixtures/legacy-project.zip)
