# Proposal

## Why

必要编码目前没有真实橙色反馈，并始终使用 CPU。完成 #108/#109，让用户看见真实编码阶段，并在受管工具确认硬件可用后默认加速。

## What Changes

- 真实 CPU/GPU 音视频编码事件驱动 Full 和队列，普通编码未知比例，精确区间保留原生比例与倍率。
- 受管 FFmpeg/FFprobe 实际短编码、读取和完整解码探测，能力缓存独立于显式偏好。
- 下载设置提供自动、GPU、CPU，受理时冻结；硬件明确编码错误后在同受控执行内至多恢复一次 CPU，取消不恢复。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `download-execution`: 可信硬件能力与输出兼容边界。
- `progress-presentation`: 真实编码事件、未知进度及精确编码事实。
- `queue-lifecycle`: 同次执行内有限编码恢复，冻结编码偏好。

## Impact

受管输出 Python、yt-dlp 进度解析、进度模型、Full/队列、下载设置、编码探测模块。无发行、网络连接设置或部署。
