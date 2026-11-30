# Proposal

## Why

完成 #120 已授权的五项局部修复，让取消、清理、已接受入口和所选下载器恢复不被无关预算、内容或 DNS 检查阻断。保留真实执行、可信身份和资源结算边界，并将候选容量与认证搜索的失败原因区分清楚。

## What Changes

- F4：普通写继续保留 1024 个原始回执及防重放；取消和指定 Held 清理返回当前状态，以任务状态与清理代际收敛，不消耗普通额度。
- F5：仅 Windows accepted current 的根 CLI/host 改为完整签名身份、目录成员规则和目标 EXE 内容校验，并持有保护至子进程退出。其他首次、trial、GUI、下载安装校验继续全量。
- F9：先选择真实 Route，由同一值决定目的地检查及引擎参数；静态代理解析域名，Direct 保留本机 DNS/公网检查。
- F6：显式恢复可为当前所选下载器同版本重取一次官方 checksum/signature。认证且完整核本地资产后才原子替换可安全读取的坏普通 proof。
- F7：分离受管目录容量、浅枚举和 128 次昂贵认证发现预算；无关文件、控制文件及 staging 不占容量。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `desktop-control`：普通写防重放与当前状态恢复的不同关联语义。
- `release-integrity`：accepted current 配套入口的局部内容校验。
- `download-execution`：Direct/Proxy 的 DNS 责任和同路由守卫。
- `runtime-management`：同版 proof 显式修复与候选计数诊断。

## Impact

影响 control/queue、Windows app_update 分派、下载 Adapter/network 和 runtime 准备 owner。同步相关规范、CLI 帮助和工程说明；公开指南先提供可审稿。无需新增依赖、网络设置、代理类型、GC 账本或版本号；#114、#125、#102 和 F5 GUI 放宽、F7 历史自动清理不在范围。不变更已发布 v0.5.4、Tag、资产或 feed，不启动发行或站点部署。
