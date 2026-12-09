# workspace 没有项目导出 ZIP 和克隆目录命名

模块：workspace

## 来龙去脉

旧版 `export.ts` 把项目目录导出为 ZIP（最多 10 000 条目、1 GiB，拒绝 `\` 与 `:`、链接与特殊文件，打开后比对设备号与 inode），`clone.ts` 的目标目录名为净化名称加随机后缀。[workspace 模块规格](../../docs/migration/modules/workspace.md#project-export)定义 `export_project_archive`、`ExportOptions`、`ExportSummary`、`ArchiveProgress` 与 `project_directory_name`。`crates/workspace/src/archive.rs` 只有读取方向的暂存。

## 当前缺口

- 无 `export_project_archive`：流式写出、条目与字节上限、取消与进度、目标在项目内的拒绝、独占或覆盖发布。
- 无 `project_directory_name`：非法字符替换、结尾点与空格、80 字符截断、保留设备名、空名称回退、8 位随机后缀。
- 无对应测试。

## 影响

用户无法导出项目；克隆项目的目录名可能产生非法或冲突的名称。

## 建议下一步

1. [WS-8](../../docs/migration/tasks/remediation.md#ws-8) 实现两项，依赖 [WS-1](../../docs/migration/tasks/remediation.md#ws-1) 的类型与 [WS-2](../../docs/migration/tasks/remediation.md#ws-2) 的暂存名过滤。
2. 覆盖规格“项目导出”“克隆命名”验收行。
3. 收口条件：`cargo test -p workspace --locked --test export` 通过。

## 相关

- [workspace 模块规格](../../docs/migration/modules/workspace.md#project-export)
- [workspace 施工单](../../docs/migration/tasks/workspace.md)
- [修复施工单 WS-8](../../docs/migration/tasks/remediation.md#ws-8)
- 旧实现参考：`master:apps/server/src/routes/workspaces/files/export.ts`、`master:apps/server/src/routes/workspaces/clone.ts`
