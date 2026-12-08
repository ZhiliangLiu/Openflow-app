# UI 在三平台的真实输入和发行行为尚缺验收记录

模块：ui

## 来龙去脉

旧桌面启动、深链接和协议注册见 `master:apps/desktop/src/index.ts` 的 `start`、`openUrl` 和 `restoreInstallRegistration`。原生桌面入口需要由各平台的窗口系统与发行渠道验证。

## 当前缺口

缺少 macOS、Windows、Linux 的真机输入法、DPI、菜单、协议转发、单实例和安装生命周期记录；需要按迁移计划准备各渠道的安装包与签名更新产物。白模预演还需验证发行包能启动 Bevy 附属程序，并在保存、导出、独立关闭及进程异常时正确保持会话和数据。

## 影响

用户可能遇到输入法候选窗、协议激活或更新行为异常。安装和升级还需验证旧数据根保留。

## 建议下一步

按 UI 施工单 §7 在三个平台构建和启动，并在临时目录或干净机器上运行发行检查。收口条件为各平台约定的手测路径均有通过证据，且安装、升级、卸载和旧根保留已核对。

## 相关

- [UI 模块规格](../docs/migration/modules/ui.md#验收与测试)
- [UI 施工单](../docs/migration/tasks/ui.md#7-最终验收)
- [TrumanMap 的进程与窗口](../docs/migration/modules/trumanmap.md#进程与窗口)
