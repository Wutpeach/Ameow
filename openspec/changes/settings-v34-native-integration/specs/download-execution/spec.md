## ADDED Requirements

### Requirement: 原生单任务连接策略

单任务连接偏好 SHALL 在新的媒体执行调用中映射到 yt-dlp 原生 concurrent-fragments 与合资格 aria2 单文件 split/max-connection-per-server，同一文件列表并发保持一。gallery-dl 的串行下载、原生 HTTP 串行路径及 FFmpeg 区间输入 SHALL 保留实际原生能力，不制造站点承诺、额外媒体字段门槛或应用选流。现有 downloader 进程 SHALL 完成本次已采用的连接策略，下一次调用使用最新已确认设置。连接/分片上限不是整个应用 TCP socket 数量或必达数量。

#### Scenario: 四连接改为八连接

- **WHEN** 当前下载器执行仍在运行，连接偏好保存为八
- **THEN** 当前进程保持原策略，后续执行采用原生八分片或八连接参数；不可用的加速组件仍沿原生路径。

### Requirement: 真正共享的素材带宽预算

所有队列媒体引擎及其 HTTP(S) 下载子进程 SHALL 经同一 queue owner 的共享字节调度，不得给每个任务重复传入同一有限 rate 后声称合计限速。调度 SHALL 按任务轮转，避免单任务凭更多连接挤占其他任务。合计速率修改 SHALL 作用于已运行及未来 HTTP(S) 流，包括原生重试和 Adapter 后备。元数据与 TLS 传输开销可保守计入该预算；组件获取/更新 SHALL 沿独立运行时策略。调度 MUST NOT 改写原生元数据、未知字段、格式选择或原生身份。

#### Scenario: 非 HTTP 媒体传输

- **WHEN** 原生下载器选择 RTMP 等非 HTTP 媒体传输
- **THEN** 保留原下载能力与选流，不新增准入阻断；该传输不受 HTTP(S) 合计预算限制。限速 info 明确所有下载任务共用速度上限、仅适用于 HTTP/HTTPS、其他协议不受限制，不宣称覆盖全部协议。

#### Scenario: 瞬时速率观察

- **WHEN** 用户或验证器观察短时网络采样
- **THEN** 以共享预算、已转发合计字节和有界调度突发解释结果；记录允许的 socket/kernel 缓冲，不承诺每个瞬时采样都严格等于设置值。

#### Scenario: 两个任务共享合计速率

- **WHEN** 两个任务同时下载各十五万 byte，合计速率设为每秒十万 byte
- **THEN** 两任务共享一次预算而不是各获得十万；实际传输时间与合计字节及有界调度突发相符，两个任务均有可观察进展。

#### Scenario: 运行中改为不限速

- **WHEN** 有活动流等待有限总预算，用户成功保存不限速
- **THEN** 同一活动流继续传输并释放旧预算等待，无需取消或重新提交。

### Requirement: 带宽代理隔离与路由保真

带宽代理 SHALL 仅绑定本机 loopback，每次执行使用独立随机凭据，拒绝缺失或其他执行的代理认证，向上游转发前移除 Proxy-Authorization。代理 SHALL 保留 Adapter 已验证的 Direct 或静态 HTTP(S) 上游路由，不支持的路由或上游错误不得隐式直连；源站 TLS 保持端到端验证，HTTPS 上游代理另行验证系统信任链与主机名，不得禁用证书校验。请求头、连接及取消资源 SHALL 有界；取消和 owner 结束 SHALL 关闭活动 socket 并 join 代理所有者，清除任务带宽等待，不得占住重试预算。

#### Scenario: 本机其他进程访问端点

- **WHEN** loopback 客户端缺失凭据或使用另一执行的凭据
- **THEN** 返回代理认证拒绝且不建立上游连接。

#### Scenario: 限速等待中取消并重试

- **WHEN** 任务正在等待预算时取消，之后显式重试
- **THEN** 取消的代理及活动 socket 完成释放，移除其预算等待；重试使用同一合计预算且能继续传输。
