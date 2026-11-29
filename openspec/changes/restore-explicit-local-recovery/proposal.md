# Proposal

## Why

辅助诊断失败、旧下载目录离线和旧同步错误补报会阻断本可继续的操作。用户已批准在 0.5.4 修复 #116、#117、#118、#119，并允许首次尚未知作品身份的 b23 Failure 显式重新解析。

## What Changes

- 启动器 audit 和纯下载诊断副本尽力保留，失败不覆盖原业务结果。
- 只修改或清空快捷键复用轻量偏好保存，不重新验证旧输出目录。
- 扩展恢复同步直接发送更大 sequence 的快照，成功回执后才清错。
- 未知身份的 b23 Failure 显式 Retry 创建新执行并重新解析，保留冻结输入与已知身份校对。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `queue-lifecycle`：快捷键偏好保存和未知短链的显式重试例外。
- `download-execution`：纯诊断副本失败不替代原引擎结果。
- `browser-sessions`：旧失败补报不作为新同步前置。
- `release-integrity`：辅助启动日志失败不阻断必要启动、恢复和重启。

## Impact

影响现有 launcher/session、queue/settings、automatic、yt-dlp、gallery-dl Adapter 和扩展 Sessions。复用原机制，不新增依赖、恢复账本、自动媒体重试或 Cookie 权限。状态、握手、必要 metadata/final、真实产物及进程结算继续可靠处理。Mac 恢复 journal 保留权威。版本 Lead 统一整合，技术验证与用户验收分别记录。
