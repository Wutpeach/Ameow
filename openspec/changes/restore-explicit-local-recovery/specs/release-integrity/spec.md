## ADDED Requirements

### Requirement: 辅助启动日志不阻断恢复

启动器辅助 audit SHALL 尽力记录。日志打开、追加或同步失败 SHALL 留简短有界告警并继续原本可执行的正常启动、旧版恢复、Ready/accepted 处理及已 drain 后重启，保留真实业务结果。实际 state、授权与 Ready 握手、必要原生记录及进程结算 SHALL 继续可靠处理。Mac 更新事务 journal 承担恢复状态，MUST NOT 按普通辅助日志忽略。

#### Scenario: launcher 日志不可写

- **WHEN** 自有日志路径不可写或被共享拒绝，而版本和必要状态有效
- **THEN** 既有启动、回退和重启路径继续，真实 Ready/accepted 结果保留，不把 audit 失败作为业务失败。

#### Scenario: 恢复权威失败

- **WHEN** 实际 state、授权握手或恢复 journal 无法可靠处理
- **THEN** 沿原事务错误处理，不伪报启动接受、重启或恢复成功。
