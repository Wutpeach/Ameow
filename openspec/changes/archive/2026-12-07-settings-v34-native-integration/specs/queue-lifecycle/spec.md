## MODIFIED Requirements

### Requirement: FIFO3 与终态权威

队列 SHALL 使用已确认的同时下载数限制媒体执行 slot，默认三个、允许一至六个，准备独立占有。提高上限 SHALL 允许按既有就绪 FIFO 补位；降低上限 SHALL 保留现有 owner、Held slot 和 lease，等待真实结算及外层 owner join，数量降至新上限以下才补位。每次逻辑执行 SHALL 只发布一个终态，旧 Job/attempt/revision 的观察不得复活已结束状态；集合显式续作遵循 artifact-delivery 的 attempt 例外。

#### Scenario: 三个执行中有一个最终失败

- **WHEN** 失败执行的 owner 已实际 join 并完成文件结算
- **THEN** 该 slot 才可交给下一 FIFO 任务；仅进程退出不能提前补位。

#### Scenario: 运行期间降低并发

- **WHEN** 六个 slot 已持有，用户将同时下载数保存为一
- **THEN** 已运行任务不被取消，Held 不被提前释放；队列等待真实结算至没有 slot 持有后才启动下一就绪 FIFO 任务。

#### Scenario: 提高并发上限

- **WHEN** 用户将同时下载数从一保存为六，且必要组件已就绪
- **THEN** 新上限按同一队列的受理顺序用于后续补位，不创建另一下载队列或绕过进程结算。

## ADDED Requirements

### Requirement: 下载偏好同一确认与投影

同时下载数、单任务连接或分片并发上限、素材下载合计字节速率 SHALL 保存在统一 Settings.download，默认分别为三、四、不限。连接值 SHALL 为一、二、四、八或十六；有限速率 SHALL 使用每秒整数 byte，界面 MB 使用十进制一百万 byte。设置 SHALL 原子落盘成功后才发布；失败保留旧设置和执行策略。旧配置缺省加载默认值，保存 SHALL 保留未知的顶层及下载偏好字段。GUI、CLI、host SHALL 使用同一确认 owner 与同一设置投影。

#### Scenario: 无效下载偏好

- **WHEN** 保存零并发、不支持的连接值或零有限速率
- **THEN** 拒绝保存且不替换原设置文件、不发布新偏好、不调整运行中的总预算。

#### Scenario: 旧配置及未来字段

- **WHEN** 旧配置没有下载偏好，或存在当前版本不识别的顶层或下载字段
- **THEN** 加载有效默认值，后续保存已知偏好时保留未知字段。
