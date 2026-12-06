# workspace 的旧设置和旧项目包只有合成夹具

模块：workspace

## 来龙去脉

`master` 不跟踪用户的 `settings.json` 或项目目录。`workspace` 的旧格式测试使用 `crates/workspace/tests/fixtures/legacy-settings.json` 和 `legacy-project.zip`，两份都是按 `master` 的 `conf` 格式与项目布局合成的脱敏样本。

## 当前缺口

没有从真实旧版运行录制的设置或项目包。旧设置中的未知顶层键、`stores["openflow.projectList"]` 的额外字段、`sceneList`、旧项目 ZIP 的边界条目和权限/时间戳组合尚未在真实数据上验证。

## 影响

真实用户设置或项目包可能出现合成夹具没有的形状：打开失败、未知字段丢失、项目列表被改写，或 ZIP 导入拒绝合法旧条目。

## 建议下一步

1. 从旧版运行生成脱敏设置和项目包，去掉真实路径、凭据、用户内容与个人信息。
2. 替换或补充现有夹具，重跑 `legacy-settings.json` 往返、项目列表迁移、ZIP 展开和同名冲突测试。
3. 对照 `master` 的设置读写与项目包导入行为，记录逐项差异。
4. 收口条件：新夹具通过全部 workspace 集成测试，验收记录写明来源、脱敏方式和未覆盖的旧字段。

## 相关

- [workspace 模块规格](../docs/migration/modules/workspace.md#验收与测试)
- [workspace 施工单](../docs/migration/tasks/workspace.md)
- [旧设置夹具](../crates/workspace/tests/fixtures/legacy-settings.json)
- [旧项目包夹具](../crates/workspace/tests/fixtures/legacy-project.zip)
