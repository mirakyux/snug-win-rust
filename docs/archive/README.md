# 历史归档

以下材料保留当时的版本、测试条件和未解决问题。部分附件只存在于当时的测试机。当前行为请查[使用指南](../guide/usage.md)，本次发版应执行的检查见[端到端验收](../development/end-to-end.md)。

## 功能与发布

- [历次上游对照与实测](upstream-history.md) · [五个项目的功能整合](upstream-integration-20261208.md)
- [代码结构清理计划](code-cleanup-plan-20261209.md) · [响应与体积优化](optimization-20261119.md)
- [v1.0.4 发布记录](release-v1.0.4.md) · [v1.0.5 界面融合](ui-fusion-20261122.md) · [2026-11-27 合入条件](release-readiness-20261127.md)

## 屏幕与窗口

- [C# 界面控件对照](ui-parity.md) · [手机触控界面](mobile-ui-20261122.md) · [分辨率优先的屏幕设置](resolution-settings-20261122.md)
- [窗口切换卡顿](navigation-performance-20261122.md) · [底栏、撤屏与面板恢复](lifecycle-repair-20261122.md)
- [远控断开后仍在线](offline-status-20261122.md) · [UU 的 Qt 控件适配](uu-qt-repair-20261122.md)
- [字号输入结果](zoom-outcome-plan-20261126.md) · [原生显示写入竞态](owner-write-race-plan-20261126.md)

## 驱动、权限与故障调查

- [驱动集成与可靠性](driver-hardening-20261123.md) · [权限与真实驱动验证](permissions-hardware-validation-20261126.md)
- [Issue #2 建屏失败调查与修补](issue2-safe-fixes-20261208.md)

## 2026-11-26 审查记录

| 主题 | 计划 | 结果 |
| :--- | :--- | :--- |
| 生命周期 | — | [修复记录](lifecycle-audit-fixes-20261126.md) |
| 交互与驱动 | [审查计划](overnight-audit-plan-20261126.md) | [修复记录](overnight-audit-fixes-20261126.md) |
| 驱动取帧与持续审查 | [审查计划](continued-audit-plan-20261126.md) | [修复记录](continued-audit-fixes-20261126.md) |
| 后续代码审查 | [审查计划](followup-audit-plan-20261126.md) | [修复记录](followup-audit-fixes-20261126.md) |
| 崩溃恢复与归属 | [补修计划](crash-safety-followup-plan-20261126.md) | [修复记录](crash-safety-followup-fixes-20261126.md) |
