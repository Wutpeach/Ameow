# 浏览器会话

本指南描述当前 main 的浏览器会话能力。使用应用配套的完整包或匹配源码构建；扩展通过本地加载使用。

## 构建和加载

在同一个工作树和固定 target 中构建普通应用与原生桥接：

~~~powershell
npm ci --prefix browser-extension --ignore-scripts
npm --prefix browser-extension run build
cargo build --locked --bin ameow --bin ameow-cli --bin ameow-browser-host
./target/debug/ameow.exe
~~~

macOS 的可执行文件没有 .exe 后缀。当前已接入 Edge、Google Chrome 和 Chromium 的扩展/注册路径，manifest 声明最低 Chromium 120；共享协议不等于各品牌或最低版本均已实测。Windows Edge已有独立运行证据，Chrome路线另以官方Chrome for Testing的精确版本做隔离验证，普通品牌Chrome日常安装/商店流程、独立Chromium与Mac浏览器链路分别列未验。Firefox当前尚未接入，仅提供方案，是否实施待定。各平台/品牌实测及Firefox最小适配见[浏览器覆盖说明](browser-session-browsers.md)。扩展固定 ID 为 icedkidcbbbijndplfofcbhikohlcool，原生 host 为 org.ameow.browser_sessions。

在 Ameow **设置 → 组件** 点击“配置扩展”，配置当前产品包的桥接，再复制本次配置成功后显示的扩展路径。在 Edge/Chrome 的扩展管理页启用开发者模式并加载该目录。路径尚未确认时不能复制；配置、路径读取或复制失败可在原处重试。返回或 Escape 回到组件页并恢复入口焦点。下方操作演示与真实配置分开，不操作浏览器、不申请站点授权。

配置回执分别说明注册落盘和组件自检，实际浏览器连接由扩展握手确认；自检仅 Ping，不读取会话 Store、Cookie 或 Keychain。Windows 会把可可靠表示的组件路径写为同一文件的普通 Win32 路径，不支持的路径明确失败。开发构建目录是 browser-extension/dist；完整产品包携带 browser-extension，Mac 包位于 Contents/Resources/browser-extension。不要单独移动注册后的桥接可执行文件。

安装或更新时，Ameow 请求所有 HTTP 和 HTTPS 网站的访问权限，不含本地文件和浏览器内部页面。请按浏览器提示确认。扩展只向已适配的 HTTPS 主机注册工具，不扫描其他网页。网站访问不等于登录态授权。

只有需要桌面下载器使用本站登录态时，才在普通网页打开 Ameow 扩展，确认站点及子域范围，在「登录态同步」中点击授权。扩展仅为已授权站点读取对应 Cookie，经本机桥接同步，用于本站必要的认证访问。浏览器的 Cookie 变更通知用于使关联页面的画质缓存失效及触发已授权站点同步。不会把会话上传云端。同步按公共后缀表确定边界；不会因为媒体位于另一个站点而扩大授权。每个浏览器 profile 的扩展安装保有独立来源 ID，一个站点只使用一个来源。Popup 只显示当前站点，未授权时由同一个主按钮授权并同步，已授权时点击同步；改用来源只在显式授权时通过原授权代次协议替换，移除从站点菜单进入。页面工具与会话授权独立，使用方法见[页面视频与片段下载](video-clips.md)。

## 同步和管理

已授权站点在 Cookie 变化后合并同步，浏览器启动补同步，另以一分钟周期补偿遗漏事件。桥接只在浏览器通信时运行；会话同步不启动完整 GUI，用户在页面主动点击下载时可经桌面控制入口按需启动普通应用。桌面未运行时仍能保存当前用户受保护的离线缓存；缓存是最近同步的会话，不证明网站当前仍接受登录或会员权益。刷新同步的是浏览器已有会话，不替用户重新登录。

设置显示真实授权站点的品牌徽章，站点菜单可移除或按需查看安全诊断。报告保留来源、上次成功缓存时间、最近同步结果、可用数量与排除分区数量，不复制 Cookie 值、账号、私密 URL 或原始异常。Popup 仅提供诊断复制，不展开日志；复制失败不显示成功，可原处重试。

扩展保存安全失败码；连接恢复时直接发送更大序号的新快照，不让旧失败补报阻挡新同步。状态查询或缓存读取成功不会冒充新的同步成功。旧缓存继续保留，新的 Cookie 同步成功回执才清除对应失败。移除只停止 Ameow 使用并删除其保存的会话；不会退出网站或更改浏览器原始 Cookie。移除同步授权不会移除安装权限或关闭工具条，关闭工具条也不影响同步。浏览器撤销权限会通知桥接；桥接暂不可用时保留待处理状态并补交。已开始的对应下载按原有取消和资源结算停止。

Popup 的“就绪 / Ready”只表示本次完整、有效的原生桥接响应，不表示桌面在线、网站登录有效或会员权益可用。首次打开时页面工具和会话分别读取，查询失败可分别重试，不因打开 Popup 授权、同步或写偏好。短时状态读取可在同一 profile 复用有空闲及最长存活边界的连接，每次仍读取新状态，不跨 profile 复用会话结果，也不增加永久保活服务。

已加载扩展的版本、构建身份及能力与活动文件分别记录。准备更新资产不表示活动文件切换，替换磁盘文件也不表示浏览器已加载新代码；只有浏览器实际报告匹配身份才清除待重载状态。身份报告仅含产品身份，上报失败不改变授权或下载，也不证明连接当前存活。

Windows 上，首次启用自动重载需在扩展管理页手动加载一次包含此能力的版本。后续更新使用同一个解压目录。浏览器启动、安装或原有一分钟同步等事件完成后，扩展检查本地构建变化。打开了页面工具支持的站点、扩展窗口，或正在授权、同步、撤销、提交时会推迟。先处理好切片草稿，关闭相关页面后等待下一次同步即可。不会刷新已有标签页。浏览器可能推迟闹钟。

正式安装由 Windows 桥接按已确认版本的签名清单核对整个活动目录。扩展通过短连接读取该目录临时生成的随机文件，确认自己加载的是同一份解压目录。权限、最低浏览器版本或启动配置变化时不自动重载。每个浏览器配置对同一目标只尝试重载一次。若仍提示“需要重载扩展”，请核对设置中显示的路径，在 `edge://extensions` 或 `chrome://extensions` 中手动重载 Ameow，自行核对新增权限。旧页面工具如果失效，保存输入后只刷新该页。旧桥接、无法核验、商店版和 macOS 不走此自动流程。

开发复测仅用独立工作树、隔离浏览器配置和测试桥接。运行 `npm --prefix browser-extension run build -- --reload-dev` 生成 `browser-extension/dist` 和目录外的 `reload-dev.local` 文件清单。只有该工作树编译的调试桥接在没有相邻产品扩展时才使用它。加载 A 后修改源码，再用同一命令生成 B。核对同一来源从 A 待重载到 B 回报，不能只核对磁盘版本。请勿让测试桥接注册为日常 Host。

非分区 Cookie 保留域、host-only、path、secure、HttpOnly、过期及会话语义。分区 Cookie 不展平进 Netscape Jar，扩展和设置说明排除结果。站点的设备/IP 绑定、风控、地区或付费限制仍可能影响原生下载器；通用授权不是下载支持白名单。

## 下载与存储边界

Windows 使用当前用户 DPAPI；Mac 使用应用专属 Keychain 密钥和 AEAD。站点数据库、桥接目录及临时认证目录按当前用户保护，不读取浏览器数据库或自行解密浏览器加密。

普通链接的 yt-dlp 尝试从有效授权建立独立 Jar，供解析、选流、传输与内部重试使用。补充取页和当前页离线解析均不接收这个 Jar。浏览器随后同步不会替换它；后端自己的 CookieJar 更新留在 attempt 内，不回写受保护的浏览器来源。显式失败重试取得新快照并重新解析，画质和目录继续沿用原任务意图。没有授权时沿用匿名下载。

主动下载单个完整作品时，只有 yt-dlp 明确报告不支持、尚未接纳作品并已结束，Ameow 才可能补充读取作品详情页。对已授权的站点，宿主每跳核对作品、站点、域名、路径、Secure 和有效期，只发送匹配的 Cookie。短链不借用授权，请用作品详情链接。切换账号或撤销授权后，旧任务不会改用新账号继续下载。页面要求登录时，请登录原站并在扩展中同步该站点，再用详情链接手动重试。普通 403、验证或限流不会触发补充取页。

离线组件在独立临时目录中通过标准输入接收作品文档，不接收请求头或授权文件。目录隔离不提供系统沙箱。后续媒体请求不附加同步 Cookie。浏览器当前页仍使用本人点击时提供的作品数据，浏览器自身可能已登录，无需为此开启同步。

Cookie 原文不进入 argv、业务状态或持久诊断。认证响应的自由标题在截断、身份发布和交付命名前按本 attempt 的 Cookie 值及常见 URL 表达保护，保留原始快照值与引擎 Jar 后续值；正常标题继续保留。认证下载不保存原始引擎 stdout/stderr/JSON；保留资源结算事实和仅含尺寸、帧率、码率及已知 codec 的媒体观察。临时 Jar 随已有工作区清理屏障释放。失败继续使用原失败状态、复制安全诊断和显式重试；没有失败卡授权按钮或授权后自动重试链。

ameow-cli --json sessions 只读查看站点与同步事实。它连接现有桌面实例，不启动下载或导出 Cookie。

## 产品打包

Windows 的 scripts/package_portable.ps1 同时构建桥接与扩展，将它们加入 schema 3 的受校验完整包材料。Windows 单 EXE 应用更新保留现有边界，桥接和扩展随完整安装包/便携包更新；应用启动会刷新已经安装的桥接注册位置。Mac 的 scripts/package_macos.sh 要求应用、updater、CLI 与桥接均为匹配最低系统版本的 arm64 文件，扩展随完整应用包签名。

~~~powershell
./scripts/package_portable.ps1 -TargetDirectory D:/task/ameow-target -OutputDirectory D:/task/ameow-inputs
~~~

Mac 在普通 Apple Silicon 构建环境运行：

~~~sh
MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --locked --bin ameow --bin ameow-updater --bin ameow-cli --bin ameow-browser-host
./scripts/package_macos.sh ./target/debug/ameow /absolute/new/Ameow.app
~~~

## 隔离验证

~~~powershell
cargo test --locked --lib session
npm --prefix browser-extension test
node browser-extension/tests/native.e2e.mjs D:/task/new-edge-fixture
~~~

Edge E2E 只创建自己的 profile、合成 Cookie 和测试 host 注册。默认工具条测试加载正式权限清单，不预授站点访问。自动化不代表浏览器原生确认 UI 的验收。测试通过真实 Native Messaging EXE、正式桌面 owner 和 Rust CookieJar 检查首次授权、变化、重启、删除及撤销。调试 host 的 AMEOW_BROWSER_TEST_INSTANCE 只在 debug 生效；普通产品的注册、存储及 Adapter 不依赖它。

复审定向回归入口：`node browser-extension/tests/native.e2e.mjs D:/task/new-sync-fixture --sync-status-only` 检查失败结果到桌面和确切恢复；`scripts/test_session_title_privacy.py --help` 给出本地 HTML/HLS 回显标题、截断和正常名称的正式交付检查参数，需要上述 feature 构建的 driver 和本任务已有隔离 warm runtime。`cargo build --example browser_bridge_manifest` 后，`node browser-extension/tests/installed.e2e.mjs D:/task/new-handshake-fixture D:/task/ordinary-product target/debug/examples/browser_bridge_manifest.exe` 对普通 release 包使用生产清单构造/组件自检，再由独立 Edge profile 验证真实 Native Messaging 握手及同一 helper 的路径负例；只发送 Ping，不读取 Store 或 Cookie。新入口默认生成唯一专属测试注册名并在结束移除，也可显式选择chrome-for-testing及可执行路径，详见浏览器覆盖说明；旧证据中固定.fixture的清理和身份记录保持原样。

实际下载 fixture 使用已有 debug 更新 fixture 的固定 example.com 代理路由；服务器不会转发外部请求，不修改系统代理。它运行正式下载内核、官方 yt-dlp/FFmpeg/verifier，检查 2160p 合成交付、匿名 1080p、attempt 冻结、来源刷新、失败脱敏和真实撤销结算：

~~~powershell
cargo build --locked --features app-update-fixture --example session_media_fixture
python scripts/test_browser_session_media.py --root D:/task/new-media-fixture --driver target/debug/examples/session_media_fixture.exe --host target/debug/ameow-browser-host.exe --ffmpeg C:/tools/ffmpeg.exe --ffprobe C:/tools/ffprobe.exe
~~~

Mac 的 scripts/package_session_check_macos.sh /absolute/new/check-directory 只准备可从 Finder 启动的专属合成验证包，不启动 GUI 或访问 Keychain。它使用产品存储代码和桥接，检查两个可执行文件访问、快照、刷新和撤销；其身份及覆盖边界与完整 GPUI/浏览器验证分开记录。只有用户本机明确启动后才运行，回执仅含安全状态及哈希，清理限定测试 root 对应的专属 account。

会员验证仅在用户自愿且具备相应账号权益时，在本地从真实站点主动授权，再对同一新样本分别核对匿名/授权可见格式、实际选择和成品。凭据不经过聊天，fixture 不代表真实会员通过，也不能追溯证明未知旧链接的唯一根因。
