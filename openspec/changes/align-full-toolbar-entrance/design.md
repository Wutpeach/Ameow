## Context

旧命中框原点距Full右边12px，28px圆边再内缩3px，因此实际净距15px。旧轨道原点低8px，首圆顶又内缩6px，因此实际低14px。旧入场共用快速ease-out且84ms封顶，后四项同起。

## Goals / Non-Goals

绘制、命中、名称、focus、mask与native region继续使用同一toolbar_origin。Full/Compact及磁吸曲线、工具动作、点击反馈和滚动owner保持。

## Decisions

- 可见圆顶=Full可见顶边，净距候选8px。由圆半径14与34px命中框推导原点：水平为Full右边+5px，垂直为Full顶部-6px；既有46px画布、gutter和6px共同磁吸保留。hover上缘自然高4px。视口/content不变，终点仍-60px、内部末端余量不变。
- 工具条专用Entry轨迹持有from/target/at/duration/curve；其他反馈继续用原Scalar。没有改全局Scalar，以免改变已接受的hover/按压/Full行为。
- fresh入场等本帧presented surface达到Geometry::at(0.92)的188.8px，并且HWND/GPUI可绘制宽度已包含原有122px工具扩展；本帧主体达到该阈值后申请该既有宽度，原生调用仍在Render借用释放后安全提交。工具未显示前不扩充命中region，入场alpha为0的起始帧再同步工具region。反向时只要旧工具仍可见就立即接续，避免重等阈值造成断层。每项360ms、相邻40ms、不封顶，采用smoothstep柔和起落；首屏五项520ms内结束。隐藏项不构成首屏等待或输入屏障，滚动不重新触发show。
- Reduced保持70ms同时淡入，无位移或逐项等待；Full直接收起时工具同步隐藏并清名称，不在Compact位置画退出残影；中途启用时重新采样当前态、取消剩余错峰，有限帧请求仍收敛。

## Risks / Trade-offs

- 360/40ms、0.92与8px是本轮候选，原生连续画面先检查，本人手感仍待审。
- 原生WGC与定向WM输入不代证物理键鼠、真实高DPI/多屏或Mac。
