# 编码与真实进度

下载设置的「视频编码」提供自动、GPU、CPU；CLI 对应 `settings set encoding auto|hardware|cpu`。旧配置默认自动，设置通过原保存 owner 确认后生效。任务在受理时冻结编码选择，已有任务及其显式重试保留原选择。

自动与 GPU 都只采用当前机器实际可用的受管 H.264 编码器。首次视频执行在后台下载线程探测，界面启动不等待；CPU 选择跳过探测。Windows 顺序尝试 NVENC、QSV、AMF，Apple Silicon 尝试 VideoToolbox 并禁止其内部软件降级。探测通过 FFmpeg 实际生成六帧 1080p 视频，FFprobe 核对 H.264/yuv420p、帧数、尺寸和时长，再完整软件解码。全部经当前受管租约及进程监督器运行，不查询 PATH。

能力缓存仅存在于当前进程，与保存偏好分开。工具租约身份和路径、设备/驱动指纹是缓存键，最长一小时；重启重新探测。Windows 指纹使用系统显示设备与驱动版本，Mac 使用硬件型号和系统构建。缓存不保证每种输入和尺寸均可编码，实际成品仍独立核验。

只有必要的视频重编码才选用硬件；已有兼容视频/音频继续复制。输出维持 SDR 兼容 MP4、H.264 常规 8-bit 4:2:0/AAC、所选尺寸和帧时序/音轨。HDR 继续原有保留路径，不自动转 SDR。10-bit 或 BT.2020 本身不等于 HDR；BT.2020 配合明确 SDR transfer 且没有 PQ/HLG、HDR side data 或原生 HDR 标记时仍采用兼容输出，未知材料保留谨慎旧路径。硬件参数不承诺与 CPU 等体积或等质量；此版本采用速度优先取舍。

自有编码操作仅在明确硬件编码器错误、原 FFmpeg 已退出并排空后，在同一受控执行内恢复一次 CPU。普通处理复用 owned 输入，精确取数复用冻结原生区间并可能重读该区间。取消、网络/认证/提取、未知错误和已最终失败的下载器不触发此恢复。

Full 与队列根据实际编码 begin/end 记录呈橙色。普通编码未知百分比，精确编码显示原生已输出媒体时间比例及 × 倍率，两秒无新事实仅撤下数值。copy/remux、独立验证和发布不冒充编码；结束、取消、Held、终态及新任务撤下旧事实。编码结束和 FFmpeg exit 0 不具备成功权威。

定向验证使用 `scripts/test_compatible_mp4_native.py` 的 CPU/硬件与明确失败恢复选项、`scripts/test_encoding_events.py`（以实际文件为准），以及 Rust `download::encoding` 和 yt-dlp progress/UI 测试。实际工具测试的输入、命令和平台结果留任务证据；Windows 检查不构成 Mac 或本人体验验收。
