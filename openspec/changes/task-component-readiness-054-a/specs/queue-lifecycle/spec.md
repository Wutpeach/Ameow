## MODIFIED Requirements

### Requirement: FIFO3 与终态权威

队列 SHALL 最多持有三个媒体执行 slot，准备独立占有；Held 保留 slot/lease。只有真实进程/文件结算及外层 owner join 后释放 slot 并启动下一个必要组件已就绪的 FIFO 任务。每次逻辑执行 SHALL 只发布一个终态，旧 Job/attempt/revision 的观察不得复活已结束状态；集合显式续作遵循 artifact-delivery 的 attempt 例外。

#### Scenario: 三个执行中有一个最终失败

- **WHEN** 失败执行的 owner 已实际 join 并完成文件结算
- **THEN** 该 slot 才可交给下一 FIFO 任务；仅进程退出不能提前补位。

## ADDED Requirements

### Requirement: 缺失组件等待与后备续接
必要组件缺失 SHALL 在媒体 slot 之外等待，保留原任务身份与冻结意图，补齐后自动继续。Generic 只有原有单次后备资格成立并完成实际结算及 owner join 后才停放后备段；恢复保留同 Job/attempt、原授权快照及匿名身份，不重跑 primary，不新增终态。撤销、取消和停止释放内存等待材料。

#### Scenario: 图库缺失而视频健康
- **WHEN** 较早图库任务等待组件，后来视频任务的必要组件已就绪
- **THEN** 视频可执行；图库补齐后原任务自动执行而不重新提交。

#### Scenario: 后备组件稍后就绪
- **WHEN** primary 明确 unsupported、未 admission 且真实结算，secondary 尚未就绪
- **THEN** 等待不占媒体 slot；就绪后只执行 secondary，画质、目录、授权与逻辑 attempt 保持冻结。
