# Design

## Context

见 proposal.md。当前后台任务按 DwmFlush、图像、freeze_candidates 顺序完成才打开 GPUI；问题是整个等待链，不能误称采集直接运行于 UI 线程。Windows UIA 使用有界遍历与专用线程，但超时不是实测。EditorOwner 管理多屏 overlay peers，宿主只隐藏未恢复。

## Goals / Non-Goals

保持干净画面结算和真实内部元素能力，使慢提供者不阻挡手选。此次不引入永久采集线程、Qt、Ling 或 WebView，不改变录制和 Full 工具栏。

## Decisions

1. 数据形状为 CandidatePreparation，持有初始有序窗口快照及一次性后台查询。覆盖层前启动并固定根 HWND、PID 和 bounds，再取得像素；初始候选随像素打开，next_update 只在后台等待累计根批次，单槽保留最新未读结果。比每指针请求 live ElementFromPoint 简单，避免命中覆盖层与旧指针回调。保留 freeze_candidates 同步兼容入口。
2. Host 的 capture_serial 是会话权威；CaptureVisibility 保存本次隐藏之前的可见性。关闭回调与候选回调校验 serial；恢复以不激活显示完成，原隐藏保持。相比无条件 restore，避免打开用户原来隐藏的窗口。
3. 元素查询仅针对冻结根，验证 PID、位置与大小；变化即丢弃该根的迟到元素。UIA 无法给出桌面截图时刻的原子语义，动态内容内布局仍受平台提供者限制，必须记录，不声称绝对时刻一致。
4. Editor 只对自动候选应用结果；按下和人工调整锁定。真实选区立刻改变，显示矩形短暂插值，Reduced 无空间运动，休止不请求帧。
5. 像素镜只读取源图局部小块，不重传整幅截图；信息独立于尺寸角标。颜色与坐标键按选择模式仲裁，保留 IME 和属性优先。
6. 外侧拖动以开始时原框为基准取并集，允许离开后跨回但不缩小原框。标注对象保持图像坐标，命中控制点和编辑优先。

## Risks / Trade-offs

- UIA 提供者阻塞超过预算 → 保留已有 BUSY、超时与一次 owner，手选不受影响；不把丢弃 receiver 误称 provider 已结束。
- 跨屏混合 DPI 和动态内部布局 → 复用实际映射，定向几何和像素检查；未测环境明确未知。
- 消息注入及离屏原生渲染不能证明物理手感 → 连续图像证据仅标实际范围，本人 main 体验独立。
- 默认帮助密度 → 仅定位模式显示相关提示，标注阶段不常驻。
