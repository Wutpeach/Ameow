# 截图与录屏工程接口

本指南维护 Rust/GPUI 截图、标注、PIN 和录屏工具的接入边界与验证方法。正式行为见 [截图 delta](../openspec/changes/native-screen-capture-recording/specs/screen-capture/spec.md) 和 [录屏 delta](../openspec/changes/native-screen-capture-recording/specs/screen-recording/spec.md)，交付范围由 Issue [#110](https://github.com/Wutpeach/Ameow/issues/110) 及 [#137](https://github.com/Wutpeach/Ameow/issues/137)、[#138](https://github.com/Wutpeach/Ameow/issues/138)、[#139](https://github.com/Wutpeach/Ameow/issues/139)、[#140](https://github.com/Wutpeach/Ameow/issues/140) 跟踪。

以下是实施接入合同，不能据此推定代码已合入或平台验证已通过。基线 `35542348` 尚无这些库模块。实施者应随接口落地更新本页的符号与限制，将具体运行回执留在任务证据。构建、负载与普通开发入口沿 [CONTRIBUTING](../CONTRIBUTING.md)，本指南不新增发行流程。

## 模块与所有权

| 边界 | 所属内容 | 宿主责任 |
| --- | --- | --- |
| `ameow_next::screen_capture` | 桌面与区域像素、窗口和元素候选、图像剪贴板 | 覆盖层前冻结桌面、按实际 display scale 转换坐标 |
| `crate::capture_editor`、`capture_annotation`、`capture_pin` | GPUI 编辑窗口、原图与对象历史、PIN 持久状态 | 提供输出目录、工具状态目录、语言及主题，协调启停与退出 |
| `ameow_next::screen_recording` | 原生录制、系统声音、来源结算、预览帧、导出 | 持有会话，后台调用阻塞方法，呈现控制条与预览 |
| `src/main.rs`、设置及快捷键 | Full 真实入口、偏好确认、专属注册、退出协调 | 不把 Full 收起当成工具停用，不由窗口可见性决定采集生命期 |

截图不准备下载引擎。录制只取得所需媒体租约，不调用完整下载准备。新增图像 feature、原生依赖、许可和实际包体增量随实施记录，不再捆绑一套媒体工具链。

## 截图库合同

坐标为虚拟桌面原生物理像素，`x`、`y` 可为负。图像为 RGBA，字节长度与宽高匹配。矩形运算使用 checked 边界和裁切，不能按一个全局 DPI 转换全部屏幕。

```rust
pub struct PixelRect { pub x: i32, pub y: i32, pub width: u32, pub height: u32 }
pub struct PixelImage { pub width: u32, pub height: u32, pub rgba: Vec<u8> }
pub struct DesktopSnapshot { pub bounds: PixelRect, pub image: PixelImage }
pub struct CaptureCandidate {
	pub bounds: PixelRect,
	pub label: String,
	pub window_id: Option<isize>,
	pub is_element: bool,
}
pub fn capture_desktop() -> Result<DesktopSnapshot, String>;
pub fn capture_region(rect: PixelRect) -> Result<PixelImage, String>;
pub fn candidates_at(x: i32, y: i32) -> Result<Vec<CaptureCandidate>, String>;
pub fn copy_image(image: &PixelImage) -> Result<(), String>;
```

`capture_desktop` 在本次覆盖层创建前调用。候选可预缓存或原生排除自有覆盖窗口，不能把工具遮罩识别成目标。`is_element` 表示真实内部元素来源，不是根据整窗任意切出的子矩形。剪贴板返回成功才呈现复制成功。

编辑器启动输入包括已冻结 `DesktopSnapshot`、当前确认的输出目录、独立工具状态目录和界面语言、主题。精确启动与停用函数由编辑器模块交接后补入本页，不能将此处描述作为已存在函数名。图像编码复用锁定 `image` 依赖，PNG feature 由 Cargo 整合统一处理。

## 编辑与 PIN 状态

截图文档持有原图、选区、对象、当前参数和撤销历史。圆盘与完整工具条发出相同命令；显示缩放只改变视图，复制、保存时从原像素和当前对象合成。马赛克需要进入成品像素。局部键和删除动作先让位给文字、属性表单及 IME 组合。

PIN 恢复材料包含原图、可编辑对象及仍打开状态，独立于下载输出目录。主动关闭移出恢复集合，宿主退出只保存仍打开状态。保存确认绑定实际版本，失败保留唯一内容与重试。缺屏恢复的位置应可找回。这里的恢复材料不是永久截图历史图库。

## 录制库合同

`CaptureRect` 与截图矩形语义一致，但公共类型不依赖截图模块。Windows display/window ID 分别为原生 HMONITOR/HWND，macOS 为 CGDirectDisplayID/CGWindowID。宿主通过 `available_targets` 取得目标，不把屏幕名称当作稳定原生身份。

```rust
pub struct CaptureRect { pub x: i32, pub y: i32, pub width: u32, pub height: u32 }
pub enum RecordingTarget { Region(CaptureRect), Display(u64), Window(u64) }
pub struct CaptureTarget { pub id: u64, pub label: String, pub bounds: CaptureRect }
pub struct RecordingTargets { pub displays: Vec<CaptureTarget>, pub windows: Vec<CaptureTarget> }
pub fn available_targets() -> Result<RecordingTargets, String>;
pub struct RecordingOptions {
	pub target: RecordingTarget,
	pub destination: PathBuf,
	pub system_audio: bool,
	pub fps: u32,
}
```

`destination` 在启动前冻结，恢复会话目录位于该位置，录制期间不跟随下载目录变更。`fps` 合同范围为 1 至 60，建议值 30，不代表已测帧率保证。实际原生输入使用有限缓冲流式写入，不能把全部长录帧留在内存。

| 类型或方法 | 合同与调用约束 |
| --- | --- |
| `MediaRuntime::prepare(cache_root: PathBuf) -> Result<Self, String>` | 可克隆的可信 FFmpeg/FFprobe 租约。后台准备，仅媒体子集。 |
| `RecordingSession::start(options: RecordingOptions, runtime: MediaRuntime) -> Result<Self, String>` | 启动原生采集 owner，宿主持有会话，准备与启动不阻塞 GPUI。 |
| `RecordingSession::snapshot(&self) -> RecordingSnapshot` | 非阻塞读取实际阶段、用时、声音状态、来源、恢复目录和错误。 |
| `RecordingSession::stop(&self)` | 非阻塞、可重复的停止请求，可来自控制条、快捷键或退出。 |
| `RecordingSession::wait(&self) -> RecordingSnapshot` | 请求停止并等待结算，只能在后台调用。 |

`RecordingPhase` 为 Starting、Recording、Stopping、Ready、Failed。`SystemAudioStatus` 为 Disabled、Starting、Capturing、Captured、Unavailable(String)。声音状态描述实际采集，不由开关或文件扩展名推导。`RecordingSnapshot` 包含 `phase`、`elapsed: Duration`、`system_audio`、`source: Option<RecordedSource>`、`recovery_directory: PathBuf` 与 `error: Option<String>`。

工程合同选择 Windows Graphics Capture 加 WASAPI render-endpoint loopback，macOS 选择 ScreenCaptureKit 屏幕与系统声。固定桌面裁切不能满足独占窗口目标，只有 AVFoundation 的路径不能证明系统声音。实现不采麦克风，不依赖 macOS 15 专属录制输出 API。各平台权限、最小化窗口和源变化仍需实测，不能由 API 选择推出支持结论。

## 来源、预览与导出

```rust
pub struct RecordedSource {
	pub path: PathBuf,
	pub recovery_directory: PathBuf,
	pub duration: Duration,
	pub width: u32,
	pub height: u32,
	pub has_system_audio: bool,
}
pub struct TimeRange { pub start: Duration, pub end: Duration }
pub struct PreviewFrame {
	pub width: u32,
	pub height: u32,
	pub rgba: Vec<u8>,
	pub at: Duration,
}
impl RecordedSource {
	pub fn full_range(&self) -> TimeRange;
	pub fn preview_frame(&self, runtime: &MediaRuntime, at: Duration, max_width: u32)
		-> Result<PreviewFrame, String>;
}
pub enum ExportFormat { Mp4, Gif { max_width: u32, fps: u32 } }
pub struct ExportOptions { pub range: TimeRange, pub destination: PathBuf, pub format: ExportFormat }
```

以上代码块是签名摘录，不是独立可编译示例。`PathBuf`、`Duration` 分别为 `std::path::PathBuf` 和 `std::time::Duration`。

宿主持有同一来源和用户手动选段，默认 `full_range()`。GPUI 播放时钟推进 `at`，后台 `preview_frame` 返回有限大小的一帧，不读取全部录制进内存。MP4 保留实际录得的系统声音，GIF 没有音轨。GIF 默认尺寸及帧率由实际样本确定，不能把建议值写成测量结论。

| 类型或方法 | 合同与调用约束 |
| --- | --- |
| `ExportJob::start(source: RecordedSource, options: ExportOptions, runtime: MediaRuntime) -> Result<Self, String>` | 从结算后的来源启动单次编码 owner，准备在后台执行。 |
| `ExportJob::snapshot(&self) -> ExportSnapshot` | 非阻塞读取实际导出阶段和结果。 |
| `ExportJob::cancel(&self)` | 请求取消，不删除来源或清空宿主选段。 |
| `ExportJob::wait(&self) -> ExportSnapshot` | 后台等待实际任务结算。 |

`ExportPhase` 为 Encoding、Complete、Cancelled、Failed。`ExportSnapshot` 包含 `phase`、`elapsed: Duration`、`output: Option<PathBuf>`、`error: Option<String>`。失败重试以相同来源及选段新建 job，不重录。切换格式也沿用来源和选段。最终输出原子无覆盖发布，完成状态只对应实际可用文件。

## 退出与恢复

`RecordingSession` 的 Drop 请求停止并等待结算，`ExportJob` 的 Drop 取消并等待。宿主在后台显式停止或取消并等待后，再释放最后句柄，避免 GPUI 线程承担阻塞析构。会话在控制条、Full 或预览窗口收起时仍由宿主工具状态持有。

来源结算失败不等于 Ready。`recovery_directory` 保留可恢复材料，`source` 只有在存在实际可用来源时才可用于预览或导出。取消、失败、关闭预览或正常宿主退出均不隐含删除唯一素材授权。恢复入口要能找回保留的来源，而非仅给出没有后续操作的错误文字。PIN 保存、录制停止、导出取消与现有下载退出各自回执确认，超时或强杀本身不能证明资源已释放。

## 验证方法与证据范围

验证使用自有窗口、独立设置与输出，保留用户原始素材和现有文件。日常先做受影响的定向检查，不因规范编辑启动 Cargo 重任务。实际需要构建时按 CONTRIBUTING 串行使用共享 target、4 jobs 和低构建优先级。普通开发入口仍为根主线 `cargo run --locked`，Mac 沿既有开发 App；先备齐匹配输入，不另造验收包。

| 能力 | 需要观察的结果 | 不能替代的证据 |
| --- | --- | --- |
| 截图与选区 | 真实桌面边界、复制图像和落盘像素，实际多屏及缩放组合 | 合成图、单屏成功或窗口消息模拟 |
| 内部元素 | 实际网页或应用的元素边界，结构不可用时仍可手选 | 仅整窗枚举或手工构造候选 |
| 标注与圆盘 | 五组连续标注、旧对象编辑、撤销、IME、屏边与快划退层 | 网页 v10 原型或静态命中单测 |
| PIN | 两张中关闭一张，重启只恢复仍打开一张且可编辑，缩放后原像素导出 | 只保存扁平 PNG 或同进程重开窗口 |
| 三种录制范围 | 区域、整屏、窗口的真实内容，窗口移动与源关闭的实际结果 | 固定桌面裁切冒充窗口采集 |
| 系统声音 | 实际播放声音进入成品，可听且声画同步，关闭及不可用状态准确 | 设置开关、空音轨或 FFprobe 只报告音轨存在 |
| 轻量预览与输出 | 停止后直接预览，整段及手动选段 MP4，真实 GIF 独立查看循环播放 | 仅文件存在、扩展名或编码进程退出码 |
| 失败与退出 | 取消、同名冲突、不可写、空间不足、源丢失、重复停止、退出结算和唯一源重试 | 定时等待结束、强杀或只有 fixture 的成功 |

短录与有界长录记录实际时长、输入、目的地、程序身份及资源观察方法，不给未经测量的性能承诺。Windows 与 Apple Silicon macOS 分别记录系统版本、权限、目标应用、屏幕组合和未测项。macOS 最低 13 的声明不等于所有旧系统经过验证。

任务证据保留源码完整 SHA、工作树差异、程序路径及哈希、实际运行命令和失败前驱。画面证据裁到可审查范围。编译、fixture、原生采集与本人体验分别表达；只有用户明确确认的手感记为本人通过。具体运行结果不长期堆积在本页。
