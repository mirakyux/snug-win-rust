# RustDesk

在「桌面设置 → 通用 → 偏好」开启「启用 RustDesk（实验性）」。连入后从 RustDesk 的显示器菜单选择 Snug 屏。

## 选择分辨率

- **[普通版](https://github.com/rustdesk/rustdesk)** 支持只读会话检测。画布显示未知时，在屏幕详情选预设、自定义宽高，或在「适配远控」中选 RustDesk。
- **[支持 Snug 视口协议的版本](https://github.com/TangSY/rustdesk-snug)** 提供有效画布时，点「使用当前 RustDesk 画布」填写草稿。

核对尺寸后，点「应用分辨率」才会生效。选择画布与建立会话是两项独立操作。

## 识别依据

Windows 通过[本地管道](../../../crates/snug-win/src/rustdesk/pipe.rs)核实进程和会话身份。[视口查询](../../../crates/snug-win/src/rustdesk.rs)单独检查 `snug_viewport_version: 1`。若管道读取失败，状态可显示为未知。

Windows 1.5.4 及以后版本仍需双端验证。反馈时请注明普通版或扩展版、两端版本和 [`rustdesk` 自检结果](../../guide/limitations.md#远控会话记录)。
