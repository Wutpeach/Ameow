# Design

## Context
当前所有下载共用整套 requirement 和单 Weak 租约，失败会挡住无关任务；参考 proposal.md。

## Goals / Non-Goals
按冻结任务需求复用健康安装。仅现有管理器支持多个可信需求和实际 source Arc 组合；不新建组件 store、完整环境矩阵或持久重试账本。

## Decisions
- 比较每种可选组合复制环境与复用已安装超集，采用后者。完整标记清单匹配当前需要的可信版本与哈希；只验证本次闭包，复用目录。
- 既有准备 owner 顺序检查本地缓存，及时公布租约；单 owner 补缺和等待有限退避。预算归 manager 内存，以固定资产哈希去重。重启自然新轮。
- 成功安装记录保存必要文件元数据；日常匹配即保留文件 guard，变化则重新内容验证并接受正确的新元数据。获取、更新和未完成安装仍完整验证。
- Generic 仅在已明确 unsupported 且未 admission、真实结算后，停放一次后备资格；原 owner join 后释放 slot。凭据只在有界内存保存原 grant/同一 CookieJar，匿名保持匿名。恢复只调用后备。

## Risks / Trade-offs
- 元数据信任接受同用户伪装文件信息的检测强度降低；获取完整性和进程结算保留。
- 原生 Mac 取消和 Python 依赖树需实际 Mac 定向验证，Windows 不作替代。
