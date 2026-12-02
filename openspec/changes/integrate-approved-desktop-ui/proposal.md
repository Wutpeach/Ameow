# Proposal

## Why

用户已批准 Artifact 33 的整版桌面 Demo，并要求将其接入主分支。原生产品需要统一 Full、设置、菜单和提醒的表面与控件，同时把外置工具条连接到真实已有动作。

## What Changes

- 在原生 Rust/GPUI 中落地批准稿的中性表面、紧凑设置和一致控件，保留原状态环、Compact 及真实业务状态。
- Full 内部菜单和提醒使用连续、可反向的短动效，info 常态为纯图标。
- 添加只随 Full 出现的外置工具条，按真实动作数量布局，提供稳定命中、名称、必要滚拖及减少动态反馈。
- 保留所有设置页、持久化、错误恢复、键盘与真实隐藏和退出语义。

## Capabilities

### New Capabilities

无。工具条属于现有桌面交互边界。

### Modified Capabilities

- `desktop-interaction`：补充批准稿的表面、设置、工具条、菜单、info 与动效要求。

## Impact

影响 `src/main.rs`、原生窗口几何、`context_menu`、设置呈现、`tokens` 与受影响的 Gallery 场景。正式要求由 OpenSpec 保存，视觉值同步 `DESIGN.md` 与 `.impeccable/design.json`。不新增截图、录屏、便签或字幕业务，不改变下载器、发行版本、更新源和签发资料，不部署站点。
