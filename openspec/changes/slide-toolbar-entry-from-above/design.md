## Context

当前row_center以(1-alpha)*4从下方收回；透明度与空间位置绑在一起。既有184px像素载体、track clip与native region均从轨道顶部开始，会裁负Y的首圆。

## Decisions

- 在现有Entry内保存y_from/y_target，与alpha共享原360ms smoothstep/40ms起点但各自采样。fresh从-12到0；退出100ms从当前Y到原+4，快速反向从当前Y回0。Reduced位移为0，关闭同步撤工具/名称，不改全局Scalar。
- 既有46px宽小画布增加16px顶部绘制余量并上移载体；仍在Full原生窗口既定尺寸内。图标/阴影缓存保持原样，travel进入实际frame cache与有限动画判断。
- 每个item在最终内容坐标先做边缘alpha再平移，隐藏项按最终中心剔除，避免下方隐藏内容因负Y穿进首屏。首项顶部余量保留完整圆底/图标/阴影。
- GPUI track保留34px宽和同一scroll owner，子命中跟随entryY，邻项在当前中心之间分界防重叠；hover大小不影响位移/命中。名称、focus与native桥接同坐标，上方区域仍由既有安全native调用提交。

## Risks / Trade-offs

先以12px及原alpha看原生画面，只在可辨后位移仍不足时调整本工具条映射。Windows离屏WGC仍有采样缺口，原PNG与source身份绑定，疑似形变先核像素，不推导物理帧率或本人UX。
