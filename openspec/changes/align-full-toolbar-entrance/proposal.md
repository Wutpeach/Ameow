## Why

修复 #146 本人继续反馈的工具栏位置与入场观感：常态首圆钮以可见圆轮廓齐Full顶边，工具更靠近主体；Full先清楚成形，圆钮再柔和出现。

## What Changes

- 用28px可见圆轮廓建立静止首项锚点，首版可见净距8px；hover仍以原中心放大。
- 只重排工具条入场，使用柔和起落的专用曲线与逐项错峰；快速反向接续当前态，Reduced保持同时短淡入，随Full直接收起时同步隐藏以免闪到Compact位置。
- 保留184px视口、真实-60px终点、固定命中、名称及上一轮按压/焦点/边缘渐隐。

## Capabilities

### Modified Capabilities

- desktop-interaction：工具条可见轮廓锚点、共同坐标与Full之后的入场编排。

## Impact

影响Full工具条呈现及其设计参考/正式行为。复用原生Rust/GPUI、稳定图标缓存和已有输入owner，无新依赖。数值仍为待本人审阅候选。Refs #146。
