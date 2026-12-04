# Design

## Context

见 proposal.md。基线原生日志证明模型 geometry 领先于实际 HWND/GPUI viewport；固定200/r20材质又越过动态形状。工具栏现有mask_alpha仅供测试，滚动终点按count-4推导，名称原生区域没有scroll_y。

## Goals / Non-Goals

保持原6px spring和Full200终态，以实际drawable约束当前表面，使用同一份工具局部几何计算内容、滚动、渐隐和命中。不修改命令、工具窗口或生命周期。

## Decisions

- 表面继续请求原模型曲线的native尺寸；Render使用已应用HWND与GPUI视口可容纳的Geometry。材质复用稳定200px膜纹理，GPUI paint_image的bounds与GPU Corners采用当前surface/radius；geometry不进入SVG准备缓存键。备选是扩大窗口或延迟揭示，均不能修复坐标来源。保留Render借用结束后再做原生调用的安全路径。
- ToolbarPresentation继续唯一拥有滚拖和悬停标量，补充viewport、row_y、max_offset、hit_span和mask_alpha。末吸附允许小于34px，停止把可见数量写死为四。
- SVG renderer只按主题/DPI准备稳定的七图标和轻阴影。动画帧复用这些像素，通过既有tiny-skia变换及小画布合成，对整个46px宽工具绘制层应用真实alpha mask，并只缓存当前最终图；圆底、图标与焦点一起渐隐。透明GPUI按钮保留动作、可访问名称和固定命中。备选逐项opacity不能产生圆钮穿越边缘的连续像素渐隐。
- 工具绘制层扩大余量，34px命中不变，28→36圆与14→16图标同步。名称独立于mask，在原名称时序下使用局部97%中性底片。所有工具绘制和桥接直接使用已有visual_offset，独立工具窗口不继承。

## Risks / Trade-offs

- 初版把变化的geometry和工具SVG加入缓存键造成原生动画卡顿，已撤销这条每帧SVG路径。有限tiny-skia合成缓存相同帧并释放旧图，休止不持续绘制。没有新增运行时依赖。
- 模型和像素测试不能证明DWM呈现。Lead使用同一离屏原生夹具保存前后连续帧与窗口读数；Mac、真实指针和本人UX另列，不从模型通过推断。
