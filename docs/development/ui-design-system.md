# Snug UI 设计系统基线

这份基线服务于触控资源库、手机设置、诊断、屏幕管理和桌面资源库。目标不是增加装饰，而是让每个控件在第一次看到时就表达出它的用途、状态和下一步动作。

## 这次重设计的决定

| 区域 | 之前 | 现在 | 理由 |
| --- | --- | --- | --- |
| 资源库标题 | 40pt，压过搜索和内容 | 28pt Display | 标题建立入口，不与应用图标竞争 |
| 正文与按钮 | 正文 18pt、按钮 15pt | 正文 16pt、按钮 14pt | 形成正文 > 标签 > 辅助信息的稳定层级 |
| 网格 | 图标 72pt、tile 116pt | 图标 56pt、tile 100pt | 四列屏幕保留密度，长名称仍省略并可悬停查看 |
| 触控图标按钮 | 56pt 命中面直接作为视觉按钮 | 56pt 命中区 + 36pt 视觉面 + 20pt 图标 | 可点击范围不变，视觉重量下降 |
| 设置开关 | 标题和说明分成两行 | 只保留标题，开关采用 44pt 紧凑行 | 反馈、标签和操作在一个扫描单元内完成 |
| 屏幕状态 | 狭窄的孤立白色 pill | 与页面同宽的状态卡 | 状态属于页面上下文，不应像浮动徽章 |
| 诊断入口 | 蓝色入口条和白色诊断卡重复表达 | 入口保留为 disclosure header，内容使用同一卡片层级 | 一个动作只保留一个主要容器 |
| 中文术语 | `App` 与“应用”混排 | 统一为“应用” | 减少停顿和术语切换 |

## 间距与几何令牌

生产 UI 只从 `crates/snug-app/src/theme.rs::tokens` 取间距和形状。标准间距是：

`4 / 8 / 12 / 16 / 24 / 32 / 48`

使用规则：

- 4：图标与标签、网格 tile 内部、状态点与文字。
- 8：相邻控件、分组标题与内容、卡片之间的短间隔。
- 12：字段内边距、紧凑的 section gap。
- 16：页面边距、卡片内边距、主要分组之间的距离。
- 24：大型区块之间的呼吸空间。
- 32/48：仅用于大型页面分段或桌面窗口布局，不用于单个控件的随意留白。

平台几何例外必须使用命名令牌：

| 令牌 | 值 | 用途 |
| --- | ---: | --- |
| `TOUCH_TARGET` | 56 | 触控命中区，不等于视觉表面 |
| `BUTTON_HEIGHT` | 44 | 普通文字按钮的视觉/交互高度，避免整行按钮压过 tab |
| `FIELD_HEIGHT` | 44 | 输入字段和设置行 |
| `CARD_PADDING` | 16 | 卡片内容边距 |
| `CARD_RADIUS` | 16 | 卡片圆角 |
| `CONTROL_RADIUS` | 12 | 字段、分段控件和普通控件 |
| `TOUCH_ACTION_SURFACE` | 36 | 图标按钮/动作胶囊的视觉表面 |
| `TOUCH_ACTION_ICON` | 20 | Phosphor 图标绘制尺寸 |
| `MOBILE_GRID_ICON` | 56 | 资源库网格图标 |
| `MOBILE_GRID_TILE` | 100 | 资源库网格 tile 高度 |

36pt 视觉面对应 18pt 半径，这是由视觉面高度推导出的 pill 例外；不应在组件内重新写半径或间距。

## 字体层级

| 层级 | 大小 | 字重/行高 | 用途 |
| --- | ---: | --- | --- |
| Display | 28 | Semibold / 1.15 | 资源库页面标题 |
| Page title | 22 | Semibold / 1.2 | 设置页顶栏、紧凑标题 |
| Section | 18 | Medium / 1.3 | 卡片分组标题 |
| Body | 16 | Regular / 1.4 | 可读正文、应用名称 |
| Label | 14 | Medium / 1.3 | 标签、分段选项、网格名称 |
| Caption | 13 | Regular / 1.35 | 说明、窗口数量、辅助信息 |
| Small | 12 | Regular / 1.35 | 日志、版本、次要元数据 |

桌面资源库单独使用 14/12pt 的紧凑层级。禁止用标题字号承载按钮、状态或说明文字。

## 组件变体和状态

### Surface

- `Card`：`card` 背景、16pt 内边距、16pt 圆角；只用于真实内容分组。
- `Field`：`field` 背景、12pt 圆角；搜索和文本输入共享同一高度。
- `Segmented.Touch`：56pt 命中区、40pt track、12pt 圆角；选中项使用 `segment`，不再把整个命中区涂满。
- `Segmented.Desktop`：44pt 命中区、32pt track、8pt 圆角。
- `Disclosure`：标题行负责展开/收起，展开内容只出现一次，不再套第二个等义标题容器。

### 交互状态

| 状态 | 表面 | 文字/图标 | 边框 |
| --- | --- | --- | --- |
| Rest | `card` 或 `field` | `text` / `text_weak` | 无 |
| Hover/Pressed | `card_hover` | `text` / `tint` | 可选 accent |
| Selected | `selected_fill` | `accent` / `tint` | 1pt accent |
| Focus | 原状态不变 | 原状态不变 | 1.5pt accent 内描边 |
| Disabled | 原表面降透明度 | weak text | 不添加新装饰 |
| Destructive confirm | error 表面 | 白色或 error foreground | 不与普通 selected 混用 |

图标统一使用现有 Phosphor 字体，默认 20pt、同一笔画重量；禁止在单个页面重新选择 emoji、不同圆角或不同图标尺寸。

## 可用性原则落地

- **可供性**：可点击元素保留稳定的表面、悬停和 focus 反馈；图标按钮仍有可访问名称和 tooltip。
- **反馈**：选中、禁用、保存中和诊断采集中都有明确的颜色/文字状态，不靠颜色单独传达。
- **约束**：图标导航与分段控件保留 56pt 命中区，文字按钮和字段使用 44pt；达到边界的字号按钮直接禁用；只读预览不分配可变更动作。
- **映射**：返回、切换屏幕、打开设置等动作在顶栏保持固定位置；资源库搜索、筛选、结果顺序符合用户的阅读方向。
- **别让我思考**：合并开关说明、去掉孤立 status pill、统一“应用”术语；用户不需要在页面间寻找状态解释。

## 外部参考的取舍

这套程序是 Rust/egui 原生桌面应用，因此只移植能改善交互而不会引入一套平行 Web 运行时的模式：

- **Magic UI / Motion / anime**：采用短时、可中断的淡入淡出和 hover/focus/pressed 反馈；不把持续循环动效放进资源库，避免干扰扫描和触控。
- **Radix Primitives**：保留“一个控件、一个状态源”的分段控件、开关、Disclosure 和 focus ring 语义，并为自绘控件补齐 `WidgetInfo` 可访问名称。
- **cmdk**：加入 `Ctrl/Cmd+K` 快速操作面板，支持搜索、上下键、Enter 执行、Esc 关闭和关闭淡出。
- **react-toggle-dark-mode**：沿用本地 `浅色 / 深色 / 跟随系统` 三态配置；颜色通过同一份 Palette 令牌切换，而不是页面各自改色。
- **react-dropzone / ECharts**：当前产品没有文件投递入口或数据分析页面，暂不强行加入；避免为了“使用组件”增加无效入口和依赖。

## 验收清单

每次修改视觉组件后，至少检查：

1. 资源库运行中、全部应用、搜索和深色预览；
2. 设置的通用、交互、屏幕和诊断页；
3. 桌面资源库和桌面设置；
4. 键盘 focus、鼠标 hover、只读预览和窄屏换行；
5. 关键命中区仍为 56pt，且 `cargo test -p snug-app --locked --no-fail-fast`、`cargo build -p snug-app --locked`、`git diff --check` 通过。

当前参考截图：`target/ui-audit/current-{all-latest4,running-latest3,general-latest4,interaction-latest4,diagnostics-latest4,screens-latest5}.png`；深色资源库：`target/ui-audit/current-dark-compact.png`。
