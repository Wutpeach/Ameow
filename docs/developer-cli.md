# CLI 开发入口

本指南只描述 debug 开发执行。普通桌面控制的安装、版本可用性见[用户指南](../site/src/content/docs/docs/cli.mdx)（[English](../site/src/content/docs/en/docs/cli.mdx)），完整命令契约见 [cli.md](cli.md)。开发入口使用包含该能力的当前 main 源码，没有 GUI 设置开关，也不能在 release 构建中开启。

## 准备独立开发目录

已有包含该能力的检出时，直接进入该目录。若需要新建独立检出，下面的目录名可自行替换，先安装 [CONTRIBUTING](../CONTRIBUTING.md) 要求的工具链：

~~~sh
git clone https://github.com/Wutpeach/Ameow.git AmeowCliDev
cd AmeowCliDev
git switch main
~~~

这些命令适用于 PowerShell 和 zsh/bash；它们在新目录检出 main，不要求切换日常开发树。

## 构建一次，运行场景

开发和 Agent 回归复用同一个固定 target：

~~~sh
cargo build --locked --features dev-tools --bin ameow-cli --target-dir target
~~~

Windows PowerShell：

~~~powershell
./target/debug/ameow-cli.exe dev --help
./target/debug/ameow-cli.exe dev scenario --root evidence/dev-success --case success
~~~

Mac zsh/bash 的文件名不带 `.exe`：

~~~sh
./target/debug/ameow-cli dev --help
./target/debug/ameow-cli dev scenario --root evidence/dev-success --case success
~~~

每次选择新根目录。命令创建 settings.json、runtime/、output/、evidence/，保存结果后退出。
普通构建拒绝 dev；dev-tools 在 release 编译时被拒绝。它不创建桌面 owner、控制 socket、托盘或生产更新会话。
普通控制 CLI 的用法与任务生命期见 [cli.md](cli.md)。

## 固定离线场景

随后调用同一 EXE（以下为 PowerShell，Mac zsh/bash 去掉路径中的 `.exe`）：

~~~powershell
./target/debug/ameow-cli.exe dev scenario --root evidence/dev-retry --case retry
./target/debug/ameow-cli.exe dev scenario --root evidence/dev-cancel --case cancel
./target/debug/ameow-cli.exe dev scenario --root evidence/dev-stop --case stop
./target/debug/ameow-cli.exe dev scenario --root evidence/dev-held --case held
./target/debug/ameow-cli.exe dev scenario --root evidence/dev-timeout --case timeout
~~~

| case | 验证内容 | 预期退出 |
| --- | --- | --- |
| success | 正式队列、活动重复拒绝、生成真实文件、验证和无覆盖发布、Stop | 0 |
| retry | 首次 transfer 失败，再调用正式 retry，保留旧失败与新任务关联 | 0 |
| cancel | 正式 cancel，等待权威 Cancelled 与资源释放 | 5 |
| stop | 活动期间正式 Stop，等待 Cancelled、slot 释放及 stopped | 5 |
| held | 注入 Adapter owner panic，正式核心保留 Held；取消受理仍未结算 | 6，stopped=false |
| timeout | 到期请求 Stop，保留超时原因并核对实际结算 | 6，stopped=true |

这些都是 **synthetic-adapter-core**：使用固定 Data Adapter、正式协调器/Runner/验证发布，生成真实小文件；不执行原生下载器或联网。
held 的异常在正式核心的 owner panic 捕获边界产生，保留本次 runtime/workspace；它不证明 Windows Job/macOS fork 的原生清理路径。
原生进程 Held 的证据仍来自 Windows 的 [进程监督测试](../tests/windows_process_supervisor.rs)、[取消测试](../tests/windows_cancel_managed.rs) 和 macOS 的 [取消测试](../tests/test_macos_transfer_cancellation.py)，不能用合成场景替换。

## 真实任务

~~~powershell
$Url = Read-Host '要下载的公开媒体 URL'
./target/debug/ameow-cli.exe dev run --root evidence/real-run --url $Url --quality balanced --timeout 120
~~~

Mac zsh/bash：

~~~sh
printf 'Public media URL: '
IFS= read -r url
./target/debug/ameow-cli dev run --root evidence/real-run --url "$url" --quality balanced --timeout 120
~~~

`scenario` 使用离线固定输入；`run` 使用自己的真实 URL，调用正式 AutomaticAdapter、组件准备/校验和任务规则，可能联网，不改变下载器的选流或可下载性判断。请传入实际媒体 URL，其可下载性取决于站点与下载器。
最多 16 个重复的 --url；提交顺序固定。--quality 为 highest（默认）、balanced、saver，output 固定在本次根的 output/。

可组合的定向动作，以下 PowerShell 沿用上面的 `$Url`，第二个链接另行输入：

~~~powershell
./target/debug/ameow-cli.exe dev run --root evidence/cancel-run --url $Url --cancel-job 1 --cancel-after-ms 1500
$Url2 = Read-Host '第二个公开媒体 URL'
./target/debug/ameow-cli.exe dev run --root evidence/stop-run --url $Url --url $Url2 --stop-after-ms 2000
./target/debug/ameow-cli.exe dev run --root evidence/retry-run --url $Url --retry-failed --duplicate-first
~~~

cancel-job 是从 1 开始的输入序号。retry-failed 对每个输入最多显式重试一次，沿用正式 Failure/Partial 重试规则；重试创建新 ID 时保留 previous_task_id。
Gallery 续作保持同一任务 ID，等待新的 attempt；其回归同时覆盖 Failure 和 Partial，不把重试前终态当作本次完成。
取消或停止动作的 applied/受理事件都不表示终态。普通成功/Partial/Failure/Cancelled 退出分别为 0/3/4/5；参数错误为 2，开发启动/隔离拒绝为 9。

--timeout 默认 120 秒，--settle-timeout 默认 10 秒，均为 1–3600 秒。运行超时请求正式 Stop，退出 6；Stop 宽限期结束仍未结算时保存真实状态并退出 6。
Held/owner lost 一经观察立即写事件并输出 stderr 提示。工具不调用强杀，不把进程退出当作资源结算；非 stopped 结果必须按未确认处理。
外部 Ctrl+C/kill 不保证结果写完；缺少 result.json 即未完成，不能凭父进程退出码推导任务或后代已清理。
本入口不接受后续附着、任务续跑或持久历史；需要 GUI 联动时用普通控制 CLI。

根目录不能与生产 runtime 或安装域重叠，也不能复用已有运行目录。唯一允许的预置内容是自己拥有的 runtime/ **副本**；不要把生产缓存或其他任务目录作为本次根。
运行仍重新验证缓存、签名/组件身份和 Ready 条件。不要复制生产设置、认证材料或其他任务的应用/target。

## 本地真实媒体 fixture

--fixture-media-port PORT 仅对三个固定地址 http://example.com/ameow-issue33-1.mp4（以及 -2、-3）选择 127.0.0.1 上的端口；其他 URL 仍走正式系统路由。
这是显式 dev-tools debug 门槛，复用更新验证的固定本地媒体源，不开放任意本地 URL、代理或数据域。指定该端口时，所有输入必须属于上述三个固定地址；identity.transport 明确为 fixed-local-fixture。

复用 scripts/test_app_update_media_server.py。其根目录需 source.mp4、master.m3u8 和 hls/；可用已校验组件 ffmpeg 生成自己的小视频：

下列生成命令使用 FFmpeg 的 libx264；请使用包含该编码器的已验证组件，或选择本机 FFmpeg 实际提供的编码器。这不改变正式下载与验证路径。

~~~powershell
New-Item -ItemType Directory evidence/media/hls
ffmpeg -f lavfi -i testsrc2=size=96x64:rate=12 -t 2 -c:v libx264 -an evidence/media/source.mp4
ffmpeg -i evidence/media/source.mp4 -c copy -f hls -hls_time 1 -hls_playlist_type vod -hls_segment_filename evidence/media/hls/segment%03d.ts evidence/media/hls/index.m3u8
Set-Content -Encoding ascii evidence/media/master.m3u8 @('#EXTM3U','#EXT-X-STREAM-INF:BANDWIDTH=100000,RESOLUTION=96x64','VARIANT')
python scripts/test_app_update_media_server.py evidence/media
~~~

服务器将实际端口写入 server-port.json。在另一终端读取该端口，再运行：

~~~powershell
$Port = (Get-Content evidence/media/server-port.json -Raw | ConvertFrom-Json).port
./target/debug/ameow-cli.exe dev run --root evidence/local-real --url http://example.com/ameow-issue33-1.mp4 --fixture-media-port $Port --timeout 60
~~~

服务器对较大 .ts 传输保留 release-1/2/3 文件门槛；相应 release 文件放行该任务，stop 文件让服务器结束。它只提供固定本地文件，不转发外网。
fail-1/2/3 文件启用对应任务的 HTTP 503 故障；另建 recover-1/2/3 文件后恢复，失败前驱与恢复标记均保留。先观察正式 Failure/资源结算，再恢复并重试，才能验证失败→重试，而非下载器内部 HTTP 重试。
必要时先复制自己已验证的匹配 warm runtime 到新根 runtime/；缺失组件仍按正式规则准备，fixture 端口不改组件来源。
此回归标为 production-adapter + 固定本地路由，核对真实媒体、hash、slot 和退出，不能称为公网或 GUI 验收。

## 结果与证据

stdout 只有一条 JSON（不要求 --json）；stderr 为即时人读提示。自动保存：

- evidence/identity.json：随机 instance、PID、编译时 source_commit/source_sha256、实际 EXE SHA256、target、场景性质和期限。
- evidence/events.jsonl：单调 seq/elapsed_ms、instance、mutation request_id、task_id、重试关系与变化的状态；最多 2048 条，截断在最终结果标明。
- evidence/result.json：与 stdout 相同，含 exit_code、owner_settled、stopped、每任务 resources_released/slot、失败类别和已交付文件的字节/hash/verified_on_disk。

任务 ID 绑定本次 instance，不可用于普通桌面控制。source_commit 表示构建时提交，source_sha256 覆盖编译时跟踪与新增源码/构建输入；源码后来提交或文档变化不能改写旧 EXE 身份。
结果只记录域内相对文件路径、输入序号和受控状态，不记录 accepted URL、原始下载器输出、域外私有路径或认证内容。
最多核对 1024 个文件；超过时 files_truncated=true 且不报完整成功。业务 runtime 中的原始本地诊断和 settings 不属于可直接公开的脱敏结果。

## GUI 与工具替代

有 GUI 的真实联动使用普通 ameow-cli --instance-root NEW_ROOT --app APP submit/list/show/cancel/retry/wait/diagnose，见 [cli.md](cli.md)。
原生合成布局/故障注入使用 [Gallery](preview.md)，不创建真实下载 owner。Mac 焦点、粘贴与实际点击仍需真实原生手势；无 GUI 或固定截图均不能代验。

| 现有入口 | 职责与取舍 | 替代命令或保留验证 |
| --- | --- | --- |
| examples/download_job.rs | 单任务、定时取消；迁入 CLI 后删除 | dev run --root NEW --url URL，含 quality、cancel-after-ms 与正式停止 |
| examples/download_queue.rs | 多任务、重复/取消/停止与诊断；迁入后删除 | dev run 多 --url、--duplicate-first、--cancel-job、--stop-after-ms；自动状态与失败类别 |
| examples/macos_live_download_probe.rs | Mac 单任务真实下载；重复能力删除 | Mac 同一个 dev run，实际文件核对及 stopped/资源结果 |
| examples/runtime_update.rs、issue33_component_probe.rs | 显式组件更新/恢复、原生组件故障取证；保留 | dev run 不覆盖这些动作，按各 example 参数定向执行 |
| examples/macos_text_probe.rs | AppKit 文本/原生焦点；保留 | Mac 原生单项探针，不以 headless 代验 |
| examples/app_update_fixture.rs、release_fixture.rs | 公共测试密钥签名、包/Launcher/Ready fixture；保留 | app-update-fixture debug 构建及原签名/Ready 检查 |
| scripts/gallery.py、src/preview-scenes.json | 指定 EXE 实编目录、单场景/批量、ACK/截图/总览；保留 | python scripts/gallery.py --list / --scene NAME --capture NEW.png |
| scripts/native_capture.py、preview_capture.py | 原生 HWND、DPI、裁图与输入共享库，被 Gallery/UI 多处调用；保留 | test_gallery_tools.py 与受影响原生检查 |
| scripts/test_gallery.py、test_gallery_native.py、test_gallery_tools.py | Gallery 隔离/输入/截图/工具契约；保留 | 按 preview.md 选择；tools 不占桌面 |
| scripts/windows_validate.py、test_windows_validate.py、UI_REGRESSION.md、polish_f_core.py | 原生动作像素与反馈，polish 包装固定 hover；保留 | UI_REGRESSION.md 定向命令；CLI 不覆盖像素判据 |
| scripts/windows_cross_monitor.py、windows_shadow.py、windows_telemetry.py | 跨屏、阴影、窗口遥测；保留 | 自有窗口对应平台实测 |
| scripts/test_gpui_compatibility.py、test_gpui_migration.py | 控件键鼠、焦点/原生兼容；保留 | 对应原生流程，不以数据场景替代 |
| scripts/check_ring_motion.py、glow_removal_validate.py、test_mascot_native.py | 环/表面/猫动效与原生录像；保留 | 受影响动效定向录制和像素检查 |
| scripts/test_notices_scrollbar.py、test_tooltip_placement.py | 原生滚动条/tooltip 布局交互；保留 | 对应实际窗口检查 |
| scripts/verify_brand_icons.py、derive_macos_menu_bar_template.swift | 品牌源资产验证与 Mac 模板导出；保留 | 资产/原生菜单栏专项，不迁入任务 CLI |
| scripts/test_app_update_media_server.py | 固定受控媒体 fixture；共用保留 | 上述 --fixture-media-port，仍服务更新回归 |
| scripts/test_app_update_native.ps1、test_app_update_ui_native.ps1 | Launcher/更新事务、受限 token/Ready 与原生 UI；保留 | 原 app-update-fixture 路径/权限/签名要求 |
| scripts/package_portable.ps1、package_windows.ps1、package_macos.sh、test_release_preparation.ps1、test_windows_delivery.ps1 | 构建、许可、发行与交付；保留 | 原发行 CI/签发流程，不属于本次旧开发入口删除 |
| Ameow Docs Sync 专用同步、测试与调度检查脚本 | 已退役并移除 | 文档随获授权任务维护，统一走 [Ameow 专属 Skill](../.agents/skills/ameow-release-prep/SKILL.md)；旧审阅状态保留历史事实，不恢复 PR53 |

上述三个 example 的历史参数不再兼容；替代命令统一使用完整根，避免继续提供默认生产 runtime 或任意 output 的工程入口。
`runtime_update` 支持 `--downloader yt-dlp|gallery-dl`（默认 yt-dlp），配合 `--query`，或显式 `--runtime-root`、`--output` 与 `--action upgrade|restore|verify`；升级另需 `--version`。它使用正式队列的同一组件切换门，获取、恢复和停止均须实际结算。
不删除忽略的证据/缓存、交接、真实失败材料、旧工作树或已拒绝清理的任何路径。

## 回归

~~~powershell
cargo test --locked --test developer_cli
cargo test --locked --features dev-tools --lib control::dev::tests
cargo test --locked --features dev-tools --test developer_cli
~~~

第一项验证普通构建拒绝 dev。后两项分别验证核心/参数/日志边界和真实子进程的六个离线场景及退出。
正式下载器、本地媒体、原生进程守卫与 GUI 的实测覆盖以具体候选的验证记录为准。

## 使用现有 owner 只解析

0.5.3 开发版提供正式 `inspect`；普通使用和非交互示例见 [CLI 参考](cli.md)。以下 `dev inspect` 示例仅适用于仍提供该开发入口的 debug + dev-tools 构建，实际支持以 `--help` 和当前构建为准。

先构建匹配的桌面 owner 与 CLI：

~~~powershell
cargo build --locked --features dev-tools --bin ameow --bin ameow-cli --target-dir target
~~~

只解析连接已经运行、已明确授权用于本次操作的 Ameow owner。现有正式授权仍由扩展/应用的正式会话流程管理；本命令不新建匿名运行根、不复制 Store、不导入或导出 Cookie。没有该站点授权时沿正式匿名路径尝试，不声称登录成功。

以下只查询默认运行域。只有在明确选择该域且已有 owner 时执行；运行中的普通构建/旧候选可能不支持 inspection_v1：

~~~powershell
./target/debug/ameow-cli.exe --json --no-start components
$InstanceId = Read-Host '从 owner.instance_id 复制本次明确选择的实例 ID'
$Url = Read-Host '本次获准解析的单作品 URL'
./target/debug/ameow-cli.exe --json dev inspect $Url --instance-id $InstanceId --quality balanced
~~~

已有隔离 owner 使用同一个 instance-root 查询和提交，root 必须是该 owner 的真实运行域：

~~~powershell
$InstanceRoot = Read-Host '已有且获准使用的 owner 运行根'
./target/debug/ameow-cli.exe --json --instance-root $InstanceRoot components
./target/debug/ameow-cli.exe --json dev inspect $Url --instance-root $InstanceRoot --instance-id $InstanceId --quality balanced
~~~

将回执 task_id 用于同一域的 show、wait、cancel；隔离域的每条后续命令继续带 --instance-root。wait --timeout 仅结束等待；需要停止解析时显式 cancel。Held 的 retry 是同任务清理重试，受理后继续 wait，直到权威终态与 resources_released=true。未释放时不当作完成。

解析使用正式共享组件准备、可信租约、单 attempt Jar 与撤销观察；默认保存目录不可用不阻挡只解析。它可能联网、准备组件并产生 owned 临时文件；不承诺网络硬预算或在固定秒数内结算。单 URL、单 quality、yt-dlp 单作品有效，集合明确拒绝，不回退为 Gallery 或下载整段。

成功 phase 为 Inspected。摘要只保留已校验的 site/id/part，标题留空；duration_seconds、selected 中尺寸、视频 codec、audio_present、bytes 与 size_source 缺失为 null。selected 最多八项，是本次原生解析的选流预测；不会启动 transfer、媒体验证或发布。失败保留正式阶段/类别，可通过 diagnose 查看安全诊断。共享准备细节在 components。

run/scenario 继续是独立无 GUI 开发域，不附着现有 owner、也不借用正式认证。需正式登录态或 ClipRange 的真实下载使用普通 submit（区间参数 --start-ms/--end-ms，owner 协商 clip_v1）；本批未增加 dev run 区间参数、认证导入导出或 Ctrl+C 治理。

本地合成媒体脚本保留独立的 app-update-fixture 驱动 session_media_fixture，服务合成认证与编码回归，不恢复已退役的通用 download_job/download_queue 开发入口，不能代替真实账号验收。固定本地媒体路由和原生正式队列适用于 Windows 与 Mac；`--encoding auto|hardware|cpu` 选择保存并冻结的编码偏好，`--cancel-on-encoding` 在队列实际观察到普通或精确编码后请求正式取消。`--timeout-seconds 1..300` 提供有限执行期限，随后最多等待20秒真实Stop；超时未结算必须保留证据，不能凭进程返回判定清理成功。

显式 `--progress-timeline NEW_PATH` 只记录已接受的有界标量观察；编码事件保留闭集 run/state/kind/encoder，不包含路径、命令或错误原文。普通输出及区间执行仍经过生产 Adapter、可信 runtime 租约、进程监督器、独立 verifier 与发布；脚本直接运行FFmpeg仅可用于生成/审计本地合成素材，不能冒充产品执行证明。
