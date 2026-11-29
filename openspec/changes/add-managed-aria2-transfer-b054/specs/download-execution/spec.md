## ADDED Requirements

### Requirement: 可选受管整文件加速

系统 SHALL 在可信 aria2 可用且实际输入适用时通过 yt-dlp 官方外部下载器接口传输普通 HTTP(S) 整文件，默认每文件最多四路目标连接、每次一个当前文件。提取、选流、认证与合并仍归 yt-dlp；进度 SHALL 来自真实传输且不具备成功权威。MUST NOT 新建 Range 内核、修改 FIFO3 或承诺固定提速。

#### Scenario: 独立音视频文件

- **WHEN** yt-dlp 实际选出合资格的独立视频和音频
- **THEN** 保留所选双流、实际 Cookie/请求头与有效路由，分别传输并沿原合并、核验和无覆盖发布路径交付；进度区分原 primary 与音频阶段。

#### Scenario: 原生传输语义不兼容

- **WHEN** 输入具有 aria2 不能保持的原生 chunk、请求体、impersonation 或 HTTPS 代理语义
- **THEN** 当次使用健康原生执行器，不拒绝媒体，不隐式直连，不以登录或全局 CookieJar 非空作为一概排除条件。

#### Scenario: 取消或错误

- **WHEN** aria2 活动传输被取消或退出失败
- **THEN** 通过原受管进程所有权与资源结算屏障停止子进程并处理当前 attempt 临时文件，不发布未验证产物，也不新增另一套应用重试框架。

### Requirement: 原生点播分片有限并发

系统 SHALL 为适用 yt-dlp 原生点播 HLS/DASH 分片设置并发四；MUST NOT 将分片并发描述为普通 HTTP 文件的多连接加速或全应用 socket 上限。片段继续 FFmpeg 路径，图库继续其原生下载器。

#### Scenario: 分片与区间分流

- **WHEN** 实际 downloader 选择原生点播分片或 FFmpeg 区间
- **THEN** 适用分片使用四个并发任务；FFmpeg 区间保持原有有限请求、模式、认证和媒体验证。
