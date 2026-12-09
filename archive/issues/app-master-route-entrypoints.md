# master 的工作区文件、导出、下载与桌面入口没有 app 入口

模块：app

## 来龙去脉

master 的 `routes/workspaces/{check,clone}.ts`、`routes/workspaces/files/{export,reveal,link,stream,importImage,copy,mkdir}.ts` 与 `routes/desktop/{openUrl,saveFile,selectSaveFile,providerFile}` 由 HTTP 路由提供。规格把它们映射为 `AppHandle` 方法与 `PlatformPorts` 端口（见[旧路由入口](../../docs/migration/modules/app.md#legacy-route-entries)）。当前 `crates/app` 只有项目与画布保存，`PlatformPorts` 是空类型。

## 当前缺口

- 没有 `check_project_directory`、`clone_project`、`export_project`、`import_chat_image`、`copy_project_entry`、`create_project_directory`、`project_file_source`、`reveal_project_entry`、`save_project_file_as`、`open_url`。
- `PlatformPorts` 没有 `Dialogs`、`FileManager`、`UrlOpener`、`Notifications`、`ClipboardAccess` 及其假实现。
- 项目导出 ZIP、可执行包等依赖的 workspace 接口尚未被消费。

## 影响

UI 无法导出项目、克隆项目包、导入聊天图片、复制文件或在文件管理器中显示文件。

## 建议下一步

1. 按 [remediation `APP-6`](../../docs/migration/tasks/remediation.md#app-6) 施工；依赖 [`CN-5`](../../docs/migration/tasks/remediation.md#cn-5) 的 `WebClient::download` 与 workspace 的项目导出 ZIP。
2. 收口条件：`cargo test -p app --locked --test route_entrypoints` 覆盖每个入口的成功、越界路径、取消和失败。

## 相关

- [app 模块规格](../../docs/migration/modules/app.md#legacy-route-entries)
- [app 施工单](../../docs/migration/tasks/app.md)
- [remediation APP-6](../../docs/migration/tasks/remediation.md#app-6)
- [workspace 模块规格](../../docs/migration/modules/workspace.md)
- [app-connectors-boundary](../../issues/app-connectors-boundary.md)
