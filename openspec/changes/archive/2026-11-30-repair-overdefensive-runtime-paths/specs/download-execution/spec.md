## MODIFIED Requirements

### Requirement: 保持受支持的有效网络路由

系统 SHALL 对运行时获取的每个 HTTPS 请求及重定向解析 Windows 路由；引擎 SHALL 在隔离环境中显式使用可表示的静态有效路由。Generic 执行 SHALL 先确定本次真实 Route，由同一值决定目的地守卫与引擎参数。Direct SHALL 保留本机 DNS 和公网地址检查；静态 Proxy 对域名 SHALL 交代理最终解析，同时保留 URL、明确本地域名与非公开字面 IP 限制。与接受来源无关的 bypass 不拒绝该来源；匹配来源的 bypass、PAC/自动配置、带凭据或不支持的代理、含糊的分 scheme 路由保持关闭式拒绝。MUST NOT 在失败后隐式直连，也不声称覆盖所有动态请求或 PAC。

#### Scenario: 引擎网络错误

- **WHEN** 下载器在同一次执行中处理 HTTP/连接错误
- **THEN** 系统保留该执行与 slot，等待真实结算；最终错误通过有证据的安全分类报告，未证明的代理/认证原因保持未知。

#### Scenario: 本机 DNS 失败而已有静态代理
- **WHEN** Generic 域名本机 DNS 无法解析，但已确定受支持的静态 Proxy
- **THEN** 不因本机 DNS 失败提前拒绝，向实际引擎传递同一路由，由代理解析；代理失败不转 Direct。

#### Scenario: Direct 或受限目的地
- **WHEN** 本次为 Direct，或 URL 为明确本地域名/非公开字面 IP
- **THEN** Direct 仍须通过 DNS/公网检查；受限目的地在代理下也拒绝，canonical 路由检查不改变。
