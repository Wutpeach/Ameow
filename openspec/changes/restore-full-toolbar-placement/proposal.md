## Why

恢复PR149之前的工具栏位置，保留本人已认可的入场效果。2026-12-04用户原话：“感觉工具栏的位置好像还是之前的好一些，不过这一回的入场动效好多了，你把位置调整回来吧。”来源为Cindy主聊6ab73dcd-a4bd-4b02-b82f-de717b34fcb2的本轮授权转交，Refs #146。

## What Changes

- 恢复工具轨道原点为Full右边+12px、顶部+8px，替代齐顶和8px可见净距要求。
- 绘制、GPUI/native命中、名称桥接及共同磁吸继续共用原点；保留Full右边为桥接起点。
- 保留360ms smoothstep、40ms不封顶错峰、实际视口就绪门槛及其余既有反馈。

## Capabilities

### Modified Capabilities

- desktop-interaction：恢复已知旧定位，保留其余工具条行为。

## Impact

仅Full工具条定位及设计/规范同步，无新依赖或真实工具动作变化。本人认可的是入场效果，不扩为全产品UX通过。
