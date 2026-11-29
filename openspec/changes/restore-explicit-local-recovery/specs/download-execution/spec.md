## ADDED Requirements

### Requirement: 纯下载诊断失败保留原执行结果

纯 stdout、stderr、settlement 诊断副本及 primary 诊断留存 SHALL 尽力写入，失败不覆盖原引擎成功、原失败原因或阻断合资格的后备路径。可得的有界安全事实 SHALL 保留，缺失诊断如实表示；MUST NOT 伪造写入成功、记录自由错误原文或放宽隐私与限额。必要原生 metadata、最终记录、身份、真实产物验证及进程资源结算 SHALL 继续可靠处理。

#### Scenario: 诊断目标不可写

- **WHEN** 纯诊断副本写入或 primary 留存遇到不可写目标
- **THEN** 继续处理实际引擎结果；原成功仍须完成必要验证，原失败保持其类别，符合条件的后备仍可执行，诊断缺失不冒充完整证据。

#### Scenario: 实际结算或必要记录失败

- **WHEN** 进程没有可靠结算、必要 metadata 或 final 无效、实际媒体验证失败
- **THEN** 沿既有真实失败与 Held 处理，不因诊断非致命而放行或提前释放资源。
