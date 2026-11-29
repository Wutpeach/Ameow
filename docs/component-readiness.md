# 按任务准备下载组件

队列按冻结任务的实际工具放行。视频所需工具健康时即可执行，图库组件失败只影响依赖图库的任务。缺组件的任务保留 ID、画质、目录及适用的顺序，在后台准备成功后自动继续；准备不占三个媒体执行槽。

yt-dlp 视频依赖受管 yt-dlp、FFmpeg 和 ffprobe，Mac 还依赖受管 Python。只解析只要求 yt-dlp 及平台必要运行环境。图库使用受管 gallery-dl、FFmpeg/ffprobe 和 Mac 的固定 Python/wheel 闭包。

Deno 和 aria2 为可选增强。Deno 不可用时显式关闭 JS runtime，保留原画质选择，由 yt-dlp 的实际结果反映可用格式；不借用系统运行时或自动改画质。aria2 不可用时使用原生下载。每次执行冻结已有的实际工具租约，后来准备成功不重跑已最终失败的媒体。

首次获取及真实更新保留完整性校验和必要版本探测。成功安装后保存安装记录，日常按存在性和必要元数据轻量检查；异常再完整核验受影响项。正确内容的元数据变化可以重新接受。健康旧目录优先共用，修复在新的受管目录完成，不覆盖活动租约。

暂时网络失败每个固定资产每轮最多三次，包含首试，失败后分别等待 15 秒、60 秒。同一运行中的任务共享预算；重启开启新轮。固定坏包最多一次全新获取。权限、磁盘和本地复制问题不靠重复下载。没有持久化重试预算文件。预算耗尽后可在现有组件入口手动重试；媒体本身的最终失败仍需明确重试。

Generic 的单次后备资格保持原规则。primary 已明确不支持、未发生身份受理并完成实际结算后，如果 secondary 缺组件，原 owner 清理并 join 后释放媒体槽，保留同一逻辑 attempt。只在内存保存有界的原授权快照；继续时只运行 secondary，撤销或取消会释放等待材料。

组件状态和复制诊断区分已就绪工具、当前失败项及安排的后台重试。Held、owner lost、取消、停止及手动版本选择继续采用原有所有权和安全切换规则。

Mac 可选 aria2 使用 App 内固定的 Resources/runtime/aria2c.tgz，沿现有获取、哈希、解包与探测路径启用；开发二进制不在 App 中时可以缺少该可选增强。

## 定向验证

Windows Cargo 操作遵循 CONTRIBUTING 的串行、四 jobs、低优先级构建要求。运行时 fixture 位于 runtime_readiness_tests.rs；队列测试覆盖无关故障放行、原任务恢复及同 attempt 登录快照续接。genuine_video_delivers_without_gallery_or_deno_while_gallery_waiter_keeps_its_identity 为显式忽略的真实工具测试，需要 AMEOW_RUNTIME_TEST_ROOT 指向已有受管组件缓存，使用公共 MDN CC0 视频；它不获取组件、不读取用户登录态，输出和 Job 数据在独立临时目录。Mac 取消与依赖树检查必须在真实 Mac 上运行。
