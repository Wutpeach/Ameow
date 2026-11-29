## ADDED Requirements

### Requirement: aria2 可选可信组件

系统 SHALL 将 aria2 作为有固定来源、版本、资产哈希、执行文件哈希与必要探测的可选受管工具，使用既有准备 owner 和可信租约。缺失、损坏或未就绪的 aria2 MUST NOT 被执行，也不得阻止其余必需组件健康的原生路径。准备、恢复与重试共用既有组件机制，不另建重试 owner。

#### Scenario: 只有 aria2 不可用

- **WHEN** 当前原生下载所需组件健康且 aria2 缺失或校验失败
- **THEN** 原生下载继续，后台补齐使用共享准备机制；不搜索 PATH 或调用未经校验的 aria2。

#### Scenario: 双平台构建身份

- **WHEN** 提供 Windows x64 或 Apple Silicon Mac aria2 候选
- **THEN** 保留其真实归档与执行文件身份、实际来源、构建和许可材料；Mac 构建需核实际架构、系统库闭包与最低部署目标，未执行的平台不冒称验证通过。
