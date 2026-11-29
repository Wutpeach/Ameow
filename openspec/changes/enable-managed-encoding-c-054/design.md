# Design

## Context

见 proposal.md。沿用 ExecutionContext、可信租约、进程监督器、TransferProgress、Job/attempt 和原终态权威。现有后处理 hook 包含 copy/remux，不能直接充当编码证据。

## Goals / Non-Goals

目标为真正编码提供可观察阶段和默认硬件选择。保留兼容 MP4、音轨、尺寸、帧时序与独立验证。不涉及 #114 网络设置、自动下载重试或发布。

## Decisions

- 扩展 TransferPhase 为 Transcoding、ClipTranscoding、TranscodeRecovery，避免引入第二套生命周期。自有 Python 编码操作发出有界闭集 begin/end/recovery 记录；单进程递增 run 防止旧结束清除新编码。
- 普通编码不发布猜测比例；精确取数保留原生媒体时间、倍率与新鲜期，新编码 run 重置高水位。选择记录更新只替换选流事实。
- EncodingPreference 为 Auto/Hardware/Cpu，保存并在受理时冻结。能力与偏好分别存放；检测永不改写显式选择。
- 探测在后台下载执行线程通过已有可信工具和监督器进行，普通 UI 启动不等待。短片实际编码、ffprobe 目标核验与完整解码全部通过才认可；以工具身份、设备/驱动和时间限制缓存，失败继续软件。相比只枚举编码器，这能排除编译支持但无设备/驱动的情况。
- CPU 恢复局限于尚未返回最终失败的自有编码操作，且先等待原 FFmpeg；仅闭集编码器错误可以触发一次。取消、网络/认证/提取和未知错误保留原失败。

## Risks / Trade-offs

- 短探测不代表所有尺寸/素材均可用 → 实际明确硬件编码错误可一次软件恢复，最终独立核验保持。
- 硬件体积可能更大 → 用户已接受速度优先，继续采用 H.264、目标尺寸/帧率/音轨，无等体积门槛。
- 单台 Windows 验证不代表 Mac → Mac 由 Lead 在实际设备协调，不宣称跨平台通过。
