# Proposal

## Why

用户认为外置工具栏入场不够利索，要求取消普通入场透明度变化，并以缓出位置变化保持恒定实体感。用户随后提供四张连续参考，要求从工具栏显示区上方外侧滑入，经真实裁切逐渐露出；此决定覆盖 #146 旧12px、smoothstep及淡入描述，最终手感仍由本人体验。

## What Changes

- 普通首次入场在每项错峰起点后直接保持完整实体感，Y 采用三次缓出；以实际显示区推导足够的上移行程；保留360ms、40ms，较低落位先启动，避免长行程中相互穿越。
- 保留实际呈现/绘制就绪门槛、尚未开始及关闭项不可见不可命中，以及退出、滚动遮罩、禁用和 Reduced 行为。
- 中途反向从当前位置与退出透明度连续恢复；不重播已完成入场。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `desktop-interaction`: 普通工具栏入场实体感、缓出曲线与反向连续边界。

## Impact

涉及 src/full_toolbar.rs 及定向测试、DESIGN.md、.impeccable/design.json 和桌面交互规范。复用真实原生 renderer 的隔离连续捕获，不新增依赖、配置或网页 Demo。
