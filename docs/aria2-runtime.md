# aria2 受管传输

aria2 是 yt-dlp 的可选外部文件下载器，不是第三个站点后端。yt-dlp 继续提取、选流、携带当前 attempt 的 Cookie 与请求头、安排独立音视频及调用 FFmpeg。aria2 不可用时，本次健康的原生路径继续；准备与重试归共享运行时 owner。

普通可适用的 HTTP(S) 整文件默认 `-x4 -s4 -j1 -k1M`。原生点播 HLS/DASH 默认使用 `--concurrent-fragments 4`。下载设置可将单任务连接上限改为 1、2、4、8 或 16，取得执行槽时冻结，并用于同次原生后备；正在执行的任务保持原值。它不是必达连接数或全应用 socket 上限。片段保持 FFmpeg，gallery-dl 保持原生串行能力，不承诺固定提速。

同时下载数默认为 3，可设为 1–6。提高后按就绪 FIFO 补位；降低时不取消既有任务，Held 也继续占槽，等待真实资源结算与外层 owner join 后再补位。合计限速默认不限，所有任务及其后备共用同一 HTTP(S) 字节预算，按任务轮转；运行中保存新值即作用于已有连接。MB 使用十进制一百万 byte，短时采样可能包含有界调度突发和 socket 缓冲。其他协议不受此限，组件获取另用运行时策略。

共享预算使用仅绑定 loopback、每次执行独立认证的代理，保留原已验证 Direct 或静态上游路由及 TLS 校验；代理失败不隐式直连。取消须关闭活动 socket、移除预算等待并 join owner。取消受理、超时或进程退出都不等于清理完成；未确认释放时保持 Held，已发布文件继续保留。

实际原生 chunk、请求体、impersonation、显式 Range、分片及 HTTPS-to-proxy 路径保留原生。YouTube 普通 HTTPS 格式目前带原生 chunk 选项，因此该路径继续原生，不能将 aria2 成功扩大成 YouTube 全站提速。HTTP 代理与媒体本身的 HTTPS 是不同条件。登录与非空 CookieJar 不构成一概回退条件；Cookie、请求头及代理交官方 Aria2cFD 构造。进度桥只验证过固定 yt-dlp 2026.11.23 的私有调用边界，用户选择其他引擎版本时保持原生 HTTP，待桥接与新版本一并验证后再启用。

## 固定输入与构建

Windows 使用官方 1.37.0 x64 build1 ZIP，完整包与执行文件的身份在 `assets/runtime-manifest.json`。官方包包含 GMP 6.3.0、Expat 2.5.0、SQLite 3.43.1、zlib 1.3、c-ares 1.19.1、libssh2 1.11.0 及 MinGW/GCC runtime；不能因独立 exe 而省略这些依赖的许可与对应源码。官方包 README 记录 TLS 1.3 不工作，不能把版本号当作现代 TLS 支持保证。

Mac 从官方原版 1.37.0 源码构建，不调用用户 Homebrew 或复制其 bottle。执行 `bash scripts/build_aria2_macos.sh /absolute/new-output-directory`，脚本验证官方源码 SHA-256，使用 AppleTLS、系统 zlib 和系统框架，关闭没有用于此 HTTP 路径的第三方库、BT、Metalink、WebSocket 与 libaria2。它仅在 Apple Silicon Mac 运行，最低部署版本为 13；保留工具链、SDK、configure、make、架构、依赖闭包和最低版本证据。

构建脚本产出未作生产签名的开发候选及归档哈希。固定源码与配方可重建，但尚不声明 bit-for-bit 可复现；最终生产签名会改变字节，发布清单必须采用实际交付字节。Mac 13 的静态最低版本检查不等于在 13 真机运行通过。

当前固定开发归档由 Mac 实机 CLT 编译产物生成，归档 715896 字节、SHA-256 9851918cdad1547b14590ffd42f0186bd85b8df2d34cef9fc191c3b1e0044ef3；aria2c 为 2017864 字节、SHA-256 c51a7b405c96b379c2c4d44c6648e1d4cb59a32b9a34ee3423a86d7a5070ade6。实际审计通过 arm64、minos13.0、AppleTLS 与系统库。该二进制在编译成功后复用并完成修正后的手动审计，不能记作原脚本端到端通过。归档内保留生成时的修正版脚本；仓库脚本另修复 CLT 环境记录及 lipo 参数顺序，未来重建须重新记录归档哈希。

Mac 清单的来源为本 App 内的固定归档 `bundle://aria2c.tgz`，运行时从 Contents/Resources/runtime/aria2c.tgz 复制后继续原有长度、哈希、解包、文件哈希和必要探测。它不表示公共下载资产已发布。正常开发 App 的打包命令可传第三个参数：

    bash scripts/package_macos.sh target/debug/ameow /absolute/new/Ameow.app /absolute/aria2-1.37.0-ameow-macos-arm64.tar.gz

打包器按当前 Mac 清单核归档和 aria2c 成员哈希，再将相同归档字节复制到 App。省略第三个参数仍可构建开发 App，并明确报告没有捆绑可选 aria2，此时健康原生下载继续。最终供本人验收的固定开发 App 应带本次已验证归档。更新编译器、SDK、源码或配方时重新构建、验证并更新归档及执行文件身份，不复用旧哈希；正式签名与公开再分发需另行准备实际交付输入和对应源码。

## 许可材料

`distribution/notices/aria2/` 保留实际官方包的 GPLv2 全文、AUTHORS、README.mingw 与包内 OpenSSL 许可。OpenSSL 文本存在不代表 Windows 包实际链接 OpenSSL。aria2 本体为 GPL-2.0-or-later，源文件中适用的链接例外继续保留；Ameow 只通过独立程序接口调用，不链接 libaria2。

dependencies/source-inputs.json 记录六个官方静态库的版本、实际来源与材料哈希，旁边保留 Expat、c-ares、libssh2、zlib 原始许可、GMP 双许可说明和 SQLite 原始 public-domain 声明。相同 GMP GPLv2 全文引用已有 COPYING，避免重复。Mac 的内嵌第三方说明沿现有清单加入 aria2 AUTHORS，并引用已经保留的完整 GPLv2 文本；归档也保留原始 COPYING。该依赖材料仍不等于完整的 Windows 编译器 runtime 对象清单。

上游对应原版源码为 `https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0.tar.xz`，SHA-256 `60a420ad7085eb616cb6e2bdf0a7206d68ff3d37fb5a956dc44242eb2f79b66b`，标签提交 `02f2d0d8472b3c38c29b4dba8c75ebd5fdd2899a`。Mac 的构建脚本与这些未修改源码组成实际构建材料，系统库按其系统分发。

开发提交不发布 aria2 二进制。若 Ameow 后续分发自己的二进制，必须在同一发行位置提供完整可等价取得的对应源码、实际依赖源码、补丁及构建材料，并完成依赖告知；只有上游链接或 GPL 文本不等于完成对应源码义务。Windows 官方静态包精确 runtime 对象和完整依赖源码供应仍需在公开再分发前补核。本轮没有 Tag、Release、生产签名或部署。
