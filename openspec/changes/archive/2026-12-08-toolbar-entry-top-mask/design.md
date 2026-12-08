# Design

## Context

见proposal.md。既有工具carrier在相对Y=-16硬裁切，滚动mask按最终内容坐标采样；首钮落定后46px载体的最上缘为-3。名称通过独立GPUI canvas和底片绘制，父容器已共用硬边界。

## Goals / Non-Goals

**Goals:** 入口固定空间渐变，所有可见材质协调，保留已认可整体运动。

**Non-Goals:** 不恢复时间淡入，不加桌面遮挡底色，不重调时序、行程、反向、布局、交互与Reduced。

## Decisions

- 数据仍为现有每帧位移与逐像素alpha。添加固定12px空间渐变，覆盖Y=-16至-4，向下线性0→1；落定首钮完整carrier最低上缘-3，因而不削淡其阴影或hover轮廓。
- 在原layer mask循环以真实呈现Y采样入口mask，与原滚动mask取min后只乘一次，继续以最终坐标过滤隐藏下项。Entry alpha不变。
- GPUI没有公共任意alpha mask接口。名称复用canvas绘制，在渐变范围按物理像素行用content mask绘制底片和文字，并对二者使用同一个空间alpha；完全显现区域一次绘制。最多只对12逻辑px边界分行，不给落定名称增加逐行绘制。
- GPUI/native命中保留既有硬裁切和可见span合同，不新加交互门槛或参数UI。Reduced仍无位移，落定区域mask恒为1。

## Risks / Trade-offs

- [名称局部重复绘制] → 只在经过短渐变带时分行，正文与底片在同一canvas及clip中绘制，落定后回单次绘制。
- [入口和滚动双重变淡] → min组合并用局部像素与mask测试核对，不采用alpha相乘。
- [柔边主观宽度] → 12px位于原顶部余量内，真实连续证据先核，最终细节仍交本人体验。
