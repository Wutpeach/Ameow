## ADDED Requirements

### Requirement: 实际可用硬件编码与显式偏好

系统 SHALL 仅在受管工具的短编码、输出目标探测及完整解码通过后默认使用硬件 H.264 编码。能力检测 SHALL 在后台进行且不阻塞普通启动；缓存 SHALL 独立于保存的自动/GPU/CPU偏好，并因工具、设备/驱动变化或过期而更新。仅必要视频编码选择硬件，copy/remux 不编码；保留兼容 MP4、选中尺寸、帧时序及音轨目标。

#### Scenario: 枚举存在但设备不可用
- **WHEN** FFmpeg 声明编码器但实际短编码或媒体核验失败
- **THEN** 不标记硬件可用，使用 CPU；不覆盖用户显式偏好，不阻塞普通启动。

#### Scenario: 用户固定 CPU
- **WHEN** 用户选择 CPU 后重启或更新能力缓存
- **THEN** 后续受理任务保持 CPU 选择，自动检测不改写该偏好；旧设置默认自动。

#### Scenario: 硬件实际可用
- **WHEN** Windows NVENC/QSV/AMF 或 Mac VideoToolbox 的当前受管工具实际探测通过且偏好允许
- **THEN** 必要视频编码可使用该编码器，已有兼容轨道继续复制；不以与 CPU 等体积作为准入要求。
