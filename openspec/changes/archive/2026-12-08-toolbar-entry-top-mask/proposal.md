# Proposal

## Why

用户已实际体验并认可 PR157 的整体入场效果，随后根据同组参考第3张要求入口上方增加渐变蒙版。本次只柔化固定显示边界，不重调已认可运动。

## What Changes

- 显示区上入口增加短的空间alpha渐变，顶边透明、向下完整显现，进入后的实体感保留。
- 圆底、图标、阴影与出现中的名称共用边界规则；与滚动遮罩取较低透明度，不重复叠乘，落定首钮和阴影不额外变淡。
- 不改变时序、位移推导、反向、终态、命中边界或Reduced无位移语义，不提供参数UI。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `desktop-interaction`: 工具栏固定上入口的空间渐变与实体、遮罩边界。

## Impact

涉及现有工具栏mask、原生renderer及名称paint、局部测试、DESIGN与sidecar。复用原生捕获设施，不新增依赖或网页实现。
