## Context

现有 FocusHandle 同时服务鼠标后的键盘接续与可见描边；按压只有语义索引，没有连续呈现值。渐隐以隐藏内容的布尔边界切换。产品决定见 proposal.md。

## Goals / Non-Goals

保留动作即时派发、固定命中和既有滚动 owner。只改变按压呈现、焦点提示与渐隐强度；独立工具窗口、Full 展开曲线和磁吸不参与。

## Decisions

- 状态由 ToolbarPresentation 单独持有。每项增加有限 Scalar 按压量，MouseDown/键盘按下、释放、取消和拖动统一改目标；渲染帧采样该量并纳入图像缓存。普通模式 80ms 压下、110ms 恢复，圆底和图标以中心缩小最多8%，轻阴影减弱；减少动态只保留65ms颜色与阴影淡变。
- 实际 FocusHandle 不变。输入方式只控制提示可见性，鼠标按下、移动、滚轮切回鼠标，键盘输入恢复提示。删焦点调用会破坏既有 GPUI 接续，因此不采用。
- 正常滚动直接用实际剩余距离计算两端强度，在一个34px pitch内 smoothstep 退去，无第二个滚动弹簧。Reduced 的位置保持立即吸附，仅用65ms Scalar 淡变强度，反向从当前样本接续。将连续强度用于绘制缓存和命中裁切，不用终点 bool 切 mask。
- 图标与阴影仍仅在主题/DPI变化时准备。逐帧只合成原小画布；按压和淡变都纳入有限 request_animation_frame 收敛。

## Risks / Trade-offs

- 压下幅度和节奏是待本人审阅候选，不以技术检查替代 UX。
- 原生证据使用隔离 HWND、WM 定向输入和真实 DWM/WGC 合成；不等同物理键鼠、高 DPI或Mac实测。
