# 截图与录屏工程接口

本指南维护 Rust/GPUI 截图、标注、PIN 和录屏工具的接入边界与验证方法。交付范围由 Issue [#110](https://github.com/Wutpeach/Ameow/issues/110) 及 [#137](https://github.com/Wutpeach/Ameow/issues/137)、[#138](https://github.com/Wutpeach/Ameow/issues/138)、[#139](https://github.com/Wutpeach/Ameow/issues/139)、[#140](https://github.com/Wutpeach/Ameow/issues/140) 跟踪。

以下接口对应当前任务分支的原生实现，具体编译、平台权限和功能覆盖仍以准确源码及运行回执为准。构建、负载与普通开发入口沿 [CONTRIBUTING](../CONTRIBUTING.md)，本指南不新增发行流程。

## 模块与所有权

| 边界 | 所属内容 | 宿主责任 |
| --- | --- | --- |
| `ameow_next::screen_capture` | 桌面与区域像素、窗口和元素候选、图像剪贴板 | 覆盖层前冻结桌面、按实际 display scale 转换坐标 |
| `crate::capture_editor`、`capture_annotation`、`capture_pin` | GPUI 编辑窗口、原图与对象历史、PIN 持久状态 | 提供输出目录、工具状态目录、语言及主题，协调启停与退出 |
| `ameow_next::screen_recording` | 原生录制、系统声音、来源结算、预览帧、导出 | 持有会话，后台调用阻塞方法，呈现控制条与预览 |
| `src/main.rs`、设置及快捷键 | Full 真实入口、偏好确认、专属注册、退出协调 | 不把 Full 收起当成工具停用，不由窗口可见性决定采集生命期 |

截图不准备下载引擎。录制只取得所需媒体租约，不调用完整下载准备。新增图像 feature、原生依赖、许可和实际包体增量随实施记录，不再捆绑一套媒体工具链。

## 截图库合同

Windows 坐标为虚拟桌面原生物理像素，`x`、`y` 可为负。macOS 混合 Retina 显示器使用 `DisplayMapping` 像素图集：原点使用活动显示器的最大 backing scale，各屏内部保留原生像素。截图、候选及录制按同一 display ID 和映射转换，不能按一个全局 DPI 转换全部屏幕。图像为 RGBA，字节长度与宽高匹配，矩形运算检查边界和裁切。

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

`capture_desktop` 在本次覆盖层创建前调用，另有真实 `capture_window(window_id)`。Windows 宿主后台以 `prepare_candidates()` 固定窗口根并启动一次性后台查询，像素和初始窗口候选就绪后打开覆盖层。后台补充 UIA 元素及查询起点最前窗口内通过身份、几何和遮挡校验的可见跨进程原生子窗；`freeze_candidates()` 保留同步兼容入口。鼠标移动只查询当前会话已取得的冻结结果，不重新查询覆盖层下的实时目标。Mac 保留原同步 AX 路径，不能据此声明 Mac 进入加速。查询失败保留手选和原始警告，`is_element` 表示真实内部元素来源。剪贴板返回成功才呈现复制成功。

窗口根保留原始顺序、身份和边界，内部结果校验目标仍有效且边界未变。界面内部动态布局与屏幕像素没有跨 API 原子快照保证。Windows 后台从冻结的 Z 序窗口查找光标目标，优先下钻光标所在分支，逐步发布更细的候选。候选仍按当前指针命中，手选和拖动优先。迟到元素仅更新同一 `capture_serial`。Windows 采集前仍调用 `DwmFlush`。Windows 普通截图允许宿主及 Full 内的角落入口入镜，快照和选区创建成功后收起宿主。需要隐藏便签、刚关闭选区及录屏区域选择时，先保留 32 ms 的显隐结算。截图关闭或失败后按进入前可见性安静恢复，退出结算拒绝后仍能恢复待还原显示。

需要定位等待时设置进程环境 `AMEOW_CAPTURE_TRACE=1`，stderr 输出从触发起的隐藏、合成器结算、窗口候选、像素、覆盖层打开和元素就绪阶段。`overlay_opened` 仅表示窗口创建返回；实际首帧与可处理输入要结合原生渲染证据，不能把该日志当作屏幕已经可操作。计时不输出像素、窗口标题或桌面内容。

`EditorOwner::new(root)` 建立 PIN store。`open_prepared(snapshot, candidates, output, language, night, reduced, radial, cx)` 打开编辑器，`select_region_prepared(snapshot, candidates, language, night, callback, cx)` 只选录制区域。两个入口都显式接收宿主备好的初始候选。Windows 普通截图在起始指针屏打开交互覆盖窗，按下后由该窗持续接收跨屏拖动。其他参与屏共享原图和选区，只显示拖动预览，离开选区后隐藏；松手在起始窗保留完整物理选区。录制区域回调用 `Option<PixelRect>` 表示完成或取消。`restore` 恢复仍打开的 PIN，`set_radial` 切换工具入口，`has_open_work` 供非交互更新判定，`settle` 保存 PIN 并拒绝丢弃未处理截图。图像编码启用锁定 `image` 的 PNG feature，无新增图像运行时。

Windows 覆盖窗创建返回后，在前台执行器中释放 App 借用再进行原生样式、摆位和 cloak 下的显示准备。`SetWindowPos` 可同步回调显示器变更，不能从 `open_window` 构造回调或 App update 内直接调用这段准备；之后重新进入窗口 update 同步边界并安排首图呈现。排队准备前已关闭或转为 PIN 的窗口不再处理。回归应从异步 App update 呼出，并覆盖实际显示器坐标；仅在 Application 初始回调内创建离屏窗口不能覆盖这类重入。

## 编辑与 PIN 状态

截图文档持有原图、选区、对象、当前参数和撤销历史。圆盘与完整工具条发出相同命令；显示缩放只改变视图，复制、保存时从原像素和当前对象合成。马赛克需要进入成品像素。局部键和删除动作先让位给文字、属性表单及 IME 组合。

新配置和缺少 `radial_menu` 的配置默认使用完整工具条，已保存的模式继续生效。在「设置 → 截图与录屏 → 编辑器操作方式」切换。确定选区后可按 Q 画箭头、W 画形状、E 用画笔、R 遮挡、A 写文字、S 添加序号。再按同键展开属性，第三次或 Esc 收起，工具继续可用。数字 1–5 仍依次选箭头、形状、画笔、文字和序号。鼠标再次点击当前工具回到选择，点图标外侧的小箭头、右键或按 P 调整属性。悬停半秒可看名称与快捷键。默认鼠标用于选择已有对象。圆盘可由局部 Ctrl+Tab 或左下入口呼出，不因选区形成自动展开。PIN 保留中键与可见入口，就近编辑不要求复用截图圆盘。

框选前，按 WASD 或方向键移动指针，每次 1 个源像素。按住 Shift 时每次移动 10 个像素。按住鼠标拖动选区、端点或调整手柄时也能微调。松手确定选区后，W、A、S 恢复为工具键。单独轻按 Shift 切换色值格式。

属性跟着主条向选区外展开。点击加减、左右拖动数值或聚焦后按方向键微调。画完后在画布上滚动，可调刚完成或选中的对象。连续滚动可一次撤销。无选中时只预调下一笔。PIN 的滚轮仍用于缩放。

| 工具 | 属性 | 滚轮 |
| --- | --- | --- |
| Q 箭头 | 直线、单向或双向，箭头实心或开放，可用虚线 | 线宽 |
| W 形状 | 矩形、椭圆，矩形可调圆角。空心或浅填充可用虚线，实色不显示描边控件 | 描边粗细 |
| E 画笔 | 普通、荧光、软笔，圆头或方头。普通和荧光可用虚线 | 笔宽 |
| R 马赛克 | 矩形或自由涂抹，可调涂抹笔刷大小。选中已有遮挡后改手势只影响下一笔 | 像素化粒度或模糊强度 |
| A 文字 | 字体、粗体、斜体、下划线、描边和底色。点文字、描边或底色再选色，再点当前描边或底色可关闭。双击文字可修改 | 字号 |
| S 序号 | 数字或字母、实心或空心。绘制前设置起始值，选中后可修改该序号。字母在 Z 后继续 AA | 字号 |

Q、W、E 可按住 Ctrl（Mac 用 ⌘）滚动调不透明度。R 不受颜色、虚线或不透明度影响。**模糊和像素化都不能保证隐藏敏感信息。** 复制和保存输出合成后的像素。可编辑 PIN 保留原图与历史，不能当作脱敏文件分享。分享前请检查成品。

完整工具条中，点保存图标或按 Ctrl/Cmd+S 直接保存。点右侧小箭头选择另存为，或按 Ctrl/Cmd+Shift+S。下次主点击仍然保存。调整选区或绘制后，撤销与重做在选区上角出现。选中对象后可删除。

拖画时从已合成的画面裁出局部预览，临时对象不进入可持久化的文档。松手提交一次，Esc、右键和失焦取消当前拖动。普通截图点击复制、按 Enter 或双击已确定选区的空白处，写入成功后退出，失败保留编辑。文字、序号、已有标注、控制点和录屏选区优先处理各自的交互。Ctrl/Cmd+C 和 PIN 内复制保留窗口。未标注的选区直接从冻结图裁取。带标注的输出先在原图上按顺序合成指针和标注再裁切，保留马赛克的取样边界。

贴图后直接看图。拖动图片移动窗口，滚轮缩放。右键在指针旁打开菜单，小图也能使用。按 Esc、点到菜单外或切换窗口会收起菜单。Windows 上按 Ctrl+C 复制、Ctrl+S 保存、Ctrl+Shift+S 另存为、Ctrl+0 恢复原始像素大小、Ctrl+W 关闭贴图。Mac 上把 Ctrl 换成 ⌘。

右键选「标注」或按空格进入编辑，原来的标注仍可选中修改、撤销和重做。点「完成」、再按空格或逐层按 Esc 回到纯图。文字输入时空格用于打字。纯图下 Esc 保留贴图。阴影、菜单、编辑控件和显示缩放不会写入成品。

新建 PIN 沿用当前窗口，后台按同一张贴图串行保存。原图、标注、撤销历史、窗口位置和缩放沿用现有 JSON 格式。新记录用可选的 `image_only` 标记纯图边界。旧记录按原窗口扣除 38px 顶栏后计算图像位置及缩放。相同版本和位置无需重写。正常退出或停用等待在途写入，失败时保留窗口并提供「重试保存」。主动关闭等在途写入结束后移除恢复记录。保存完成前异常终止进程仍可能丢失最近改动。

宿主将偏好原子保存至工具数据根的 `screen-tools.json`，PIN 位于 `screenshots/pins/`。截图与录屏共用启停，旧两个布尔值按 OR 读取并在成功保存时归一；开始采集全局键为 Ctrl+Alt+Shift+S，录制期间停止键为 Ctrl+Alt+Shift+R。所有键位集中在快捷键页，失焦或 Tab 保存、Esc 取消、X 清空，保留注册失败回退；圆盘的 Ctrl+Tab 只在截图编辑局部生效。现有工具组合与专属组合双向核冲突。复制或保存只把完成的文档版本标为已处理，随后编辑重新触发退出保护。

`screen_tools::radial_layout::RadialLayout` 是设置与截图编辑器共用的八固定槽类型，序列从北顺时针，每槽可空；运行绘制、命中、越圈手势和局部键不得自行压缩空位。`screen_tools::SelectionOptions` 持有指针、定位辅助、帮助，`EditorOwner::set_selection_options` 通过宿主保存回调发布确认值；回调延后派发，避免保存后广播回同一编辑器时重入。`reactivate_screenshot` 返回 true 表示恢复现有文档，不再次取屏。工具内属性保存在 `capture-properties.json`，只影响后续对象；另存为直接使用现有无覆盖PNG输出。

框选前可在左下切换录屏。完整工具条选定区域后，点击摄像机进入录前配置。已有标注时会先提示录屏不包含标注，取消可继续编辑。圆盘模式保留左下录屏入口。点「选项与帮助」或按 F1 可展开和收起包含指针、定位辅助与当前快捷键。Esc、右键或点画布先收起帮助。旧配置的 selection_help 字段保留，帮助展开状态只属于当前窗口。录屏选区沿用这条入口，提供确认、取消和定位辅助。已开启圆盘的实例选完区域可点「圆盘」或按 Ctrl+Tab。

候选快照中的局部不可访问、窗口变化和部分读取仅供诊断，不改变吸附与手动框选。辅助功能权限不足时提示可手动框选，确定选区后提示消失。复制、保存等操作失败在左下提示，可在当前编辑器重试。

普通截图在新配置或缺少指针字段时默认关闭指针，I 可切换并保存。定位辅助在新配置或缺少该字段的配置中默认开启，已有保存的开关值继续生效，可用 F 在工具内切换。像素镜在寻找、框选和调整时采样冻结源图，稳定编辑时收起。F1 说明 Shift／C／P 操作；工具、属性和 IME 输入优先。确定选区后在默认选择模式外侧按下，起手时超出的边随指针移动。拖回旧边界以内可以收窄，相对边固定，最小一像素，已有对象坐标保留。角标只显示尺寸；候选视觉过渡不延迟点击命中，减少动态直接切换。

`screen-tools.json` 与标注默认值保存均先读取并校验现有文件，保留嵌套未知字段。最终编码大小在创建替换文件前受16KiB／64KiB边界约束，损坏或超限时保留原字节与确认状态。

## 录制库合同

选择窗口或区域只限定画面。开启系统声音会录入系统播放的其他声音，录制私密内容前可关闭该选项。新录制的指针轨迹只在离开画面时写一次无位置、无按键的隐藏标记，范围外按下后按住移回不会补记点击。旧轨迹不会被改写。

录制目录中的原片、声音、轨迹和找回信息与导出文件分开保存。放弃会从找回列表移除该项，不删除本地文件。可编辑 PIN 的历史也可能包含遮盖前的图像，分享时请使用核对过的扁平图片。持续编码积压时会停止并提示，已写入的视频尽量封装供找回，不会自动更改帧率或画质。

`CaptureRect` 与截图矩形语义一致。Windows display/window ID 分别为原生 HMONITOR/HWND，macOS 为 CGDirectDisplayID/CGWindowID；Mac 录制区域复用截图库的 `DisplayMapping`。宿主通过 `available_targets` 取得目标，不把屏幕名称当作稳定原生身份。Mac 当前区域须位于单块显示器内，跨屏区域返回可重选错误。混合缩放与负原点的几何用例不代替真实桌面验证。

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
| `MediaRuntime::prepare_with_control(cache_root, &Control)` | 同一媒体子集准备，支持取消；不准备下载器或 JavaScript 运行时。 |
| `RecordingSession::start(options: RecordingOptions, runtime: MediaRuntime) -> Result<Self, String>` | 启动原生采集 owner，宿主持有会话，准备与启动不阻塞 GPUI。 |
| `RecordingSession::snapshot(&self) -> RecordingSnapshot` | 非阻塞读取实际阶段、用时、声音状态、来源、恢复目录和错误。 |
| `RecordingSession::stop(&self)` | 非阻塞、可重复的停止请求，可来自控制条、快捷键或退出。 |
| `RecordingSession::wait(&self) -> RecordingSnapshot` | 请求停止并等待结算，只能在后台调用。 |

`RecordingPhase` 为 Starting、Recording、Paused、Stopping、Ready、Failed。`SystemAudioStatus` 为 Disabled、Starting、Capturing、Captured、Unavailable(String)。声音状态描述实际采集，不由开关或文件扩展名推导。`RecordingSnapshot` 包含 `phase`、`elapsed: Duration`、`system_audio`、`source: Option<RecordedSource>`、`recovery_directory: PathBuf` 与 `error: Option<String>`。

`RecordingSession::start_with_controls` 接收 `RecordingControls`，`pause`／`resume` 使用同一媒体时钟并跳过暂停期间的画面、声音与指针样本。Windows使用无指针WGC底图与被动鼠标事件监听，Mac使用ScreenCaptureKit底图和只读事件tap；Mac点击采集需要真实输入监控权限。`tracks.json` 记录实际可用轨道，`pointer.jsonl` 保存有时间戳的指针／点击事件。指针输出是按位置合成的统一箭头，不保证原生光标形状变化。

`RecordedSource::captured_tracks` 提供真实轨道可用性，`ExportJob::start_with_tracks` 按 `ExportTracks` 输出；缺失轨道不能凭开关补回。`prepare_preview` 建立可复用 `PreparedPreview`，避免每帧重新扫描完整事件轨道；关闭预览释放缓存，进行中的解码仅持有自己的引用。截图、准备和录制共同持有便签采集隐藏，取消获取后仍等原生任务结算再恢复。Mac自身进程过滤器按实际可见便签及隐藏偏好选择，异步更新成功后才发布已安装集合。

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

宿主持有同一来源和用户手动选段，默认 `full_range()`。后台 `preview_frame` 返回有限大小的一帧，不读取全部录制进内存。有系统声的 MP4 预览使用 `AudioPreview::start(source, runtime, start, end)` 的原生音频输出及位置快照；`stop` 非阻塞，`wait` 在后台结算。GIF 预览无声。切换格式、定位、导出及关闭先停止播放。当前 GIF 默认 960px/12fps，界面可选宽 640/960/1280 和 8/12/20fps；这些是当前可审设计值，不代表小字清晰度或性能已获本人认可。

选段只由用户手动决定，不自动裁掉或建议裁掉头尾。独立声画、鼠标和点击轨道只支持保留或移除，不扩展为专业多轨或特效编辑器。无声来源仍可导出 MP4；旧来源已经烘焙的鼠标不能宣称可独立移除，未采集的轨道不能通过输出开关补造。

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

录制开始在目的地下建立唯一 `.ameow-recording-*` 会话目录，可信运行时根保存定位 catalog。`recoverable_sources(destination)` 与 `recoverable_sources_from_catalog(cache_root)` 支持输出目录改变后的找回，未结算条目可 `retry_finalize(runtime)`。预览用 `save_selection` 保存范围，并原子保存 `preview-options.json`；失败保留待写范围、阻止窗口关闭和退出，提供重试。宿主强持有录制 Entity，窗口丢失时仍由实体轮询停止和结算，采集器及进程不依附 Full。显式退出按请求 ID 与类型先结算工具，再交 Notes 的 ExitPermit；非交互更新遇到在途内容直接拒绝。

普通关闭和菜单退出先通过 `screen_tools_before_stop` 做可撤销的工具结算，再保存 Notes，最后才发送不可逆下载 Stop。工具或 Notes 拒绝时恢复编辑、快捷键与本地退出意图，下载仍可接单；异步结算完成后续接 `stop_and_exit`。真正退出阶段才停止工具控制器。CLI 与更新保留各自的 ExitPermit 请求 ID，旧请求不能授权新动作。

文件选择器属于忙碌状态，自动更新不得在选择器打开时重启。显式退出等待已有选择完成或取消；已选的另存操作完成导出后才能授权，失败则拒绝并保留来源。选择器的晚完成回调不能重复创建导出。选段写失败通过宿主拒绝当前退出，重试保存后可重新申请，不让失败停留在无限等待状态。

Mac 的屏幕录制权限与 AX 权限分别呈现。激活设置窗口只查询状态，请求屏幕录制权限仅由用户点按触发；打开系统设置不等于授权。缺 AX 仍可手选，缺屏幕权限则保留真实错误及重新尝试入口。

## 验证方法与证据范围

普通 Windows 开发版可从根目录以进程环境变量 `AMEOW_CAPTURE_TRACE=1` 启动，复现一次截图后查看 stderr 中的 `capture_trace` 和 `capture_serial` 行。`trigger` 区分快捷键、工具条与录屏入口，从宿主处理命令开始计时。`native_window_created` 记录每个原生窗口创建阶段，`overlay_show_requested` 记录解除遮蔽请求，`first_input_dispatch` 记录收到第一次选区输入，`first_drag_update` 记录首个非零框选位移。系统热键派发前的等待与显示器实际呈现需另测。录屏可用 `AMEOW_RECORDING_TRACE=1` 获取 WGC 初始化、读回与复制汇总、编码管道写入及结算阶段。只在定位时启用，阶段记录仅包含数值和状态。

验证使用自有窗口、独立设置与输出，保留用户原始素材和现有文件。日常先做受影响的定向检查，不因文档编辑启动 Cargo 重任务。实际需要构建时按 CONTRIBUTING 串行使用共享 target、4 jobs 和低构建优先级。普通开发入口仍为根主线 `cargo run --locked`，Mac 沿既有开发 App；先备齐匹配输入，不另造验收包。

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

截图选区的隔离检查使用 `screen-tools-fixture,notes-fixture` debug features。定向单测为 `cargo test --locked --bin ameow --features screen-tools-fixture,notes-fixture capture_editor::selection::tests --jobs 4`；原生夹具先用相同 features 构建，再从普通优先级进程运行生成的程序：

```powershell
ameow.exe --screen-tools-fixture <全新绝对输出目录> --capture-selection-polish
ameow.exe --screen-tools-fixture <另一全新绝对输出目录> --capture-selection-polish --capture-dark
ameow.exe --screen-exit-fixture <全新绝对输出目录> --case capture-selection
ameow.exe --screen-tools-fixture <全新绝对输出目录> --capture-entry-proof
ameow.exe --screen-tools-fixture <全新绝对输出目录> --capture-monitor-proof
```

前两项用生成像素和隐藏离屏 GPUI 窗口覆盖候选、像素镜与输入仲裁；第三项覆盖宿主生命周期与自有 HWND 的安静显示原语。第四项使用生成的虚拟桌面尺寸像素与离屏自有窗口，经过生产 open_prepared、正常 GPUI 帧循环及 cloak 解除，核真实 HWND 边界、样式、首个消息拖框、Esc 和 PIN 转换；它不采集私人桌面，也不代证物理显示首帧或完整触发时延。Windows 库的 ignored `candidate_preparation_owned_ab` 和 `candidate_preparation_owned_geometry` 通过 `--lib` 单独运行，使用自有窗口的真实 UIA 和 GDI 区域，输出由绝对 `AMEOW_CAPTURE_PROBE_OUTPUT` 指定；其准备就绪时间不含 GPUI 首帧。

第五项要求横向相邻的双屏。用实际映射、生成的双色底图和离屏 HWND 核查单屏起始、跨屏显示、跨回隐藏、两向拖动与 PNG 裁切。读取真实 DWM cloak、窗口命中状态和起始窗鼠标抓取，输入只定向发送到夹具自己的窗口。

用生成图片复验 PIN 时，运行以下命令。三个输出目录必须全新，后两次使用第一步的隔离记录。第二步修改并关闭贴图，第三步验证不再恢复。不要传入日常数据目录。

```powershell
ameow.exe --screen-tools-fixture <新建目录> --capture-synthetic-source --capture-annotation-proof
ameow.exe --screen-tools-fixture <恢复目录> --capture-restore-from <新建目录>
ameow.exe --screen-tools-fixture <关闭后目录> --capture-restore-from <新建目录>
```

对照新建前、纯图、结束编辑、恢复原始大小和重启后的 PNG。右键菜单是单独的窗口。隐藏窗口可核对客户区、置顶状态和合成设置，系统外部阴影、真实拖动和切换前台的表现需在可见桌面另验。
