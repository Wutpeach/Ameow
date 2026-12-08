# Design

## Context

见 proposal.md。Entry 当前以 gentle 切换 smoothstep，alpha 与 Y 共用 easing；ToolbarFrame、像素合成及 hit_span 共用 Entry 采样。Full 在 presented surface 达到188.8px且实际视口留够122px后才 show。

## Goals / Non-Goals

**Goals:** 普通入场保持完整实体感，以 cubic ease-out 下滑，保留同源绘制与命中。

**Non-Goals:** 不调整静态布局、Full/Compact、hover、press、focus、磁吸或 Reduced 语义。

## Decisions

- 2026-12-08用户四张参考覆盖12px假设。显示边界沿用顶部16px绘制余量；首屏最后可见项的46px阴影carrier完全置于边界外，五项共同上移195px。较低落位先40ms启动避免交叉；仍为每项360ms、首屏五项520ms，隐藏下项不延迟首屏。
- 数据形状仍为每项 Entry 的 alpha/Y 起终点、起始时刻、时长；将 gentle 标记改为普通实体入场标记。起点尚未经过时返回零 alpha，其后直接为1；位移统一复用既有三次缓出。
- 只有从零透明度打开的普通项使用实体门槛。中断退出后的半透明项保留从当前 alpha 到1的恢复插值，避免反向产生透明度跳变；Y 始终从当前值接续。
- 像素carrier按固定边界硬裁切；hit_span夹到同一边界，原生region按可见span建立。名称和名称桥接同样裁切，落定阴影/hover余量保留。
- 不在 renderer 或 hit-testing 另造透明度判断；退出、Reduced 70ms、滚动 mask、disabled 保留。切换 Reduced 时从已采样 alpha 重定时，并移除位移。
- 复用产品 HWND、DWM thumbnail 和 WGC 连续证据，Normal/Reduced 使用相同区域与指令；合成驱动不代证物理输入或本人手感。

## Risks / Trade-offs

- [完整实体感突出错峰起点] → 保留360/40节奏；195px来自真实首屏几何，等待本人判断。
- [未开始项被重入提前点亮] → 验证每项尚未经过起点时的 alpha 和命中。
- [仅 Windows 证据] → 保留 Mac 未运行边界。
