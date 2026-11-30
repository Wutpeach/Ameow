# Tasks

## 1. 控制恢复

- [x] 1.1 分离普通 mutation 回执与取消/指定 Held 清理，验证 1024 满额、重复动作与状态变化的真实队列回归。
- [x] 1.2 同步 CLI 帮助、docs/cli.md 和中英文可审稿，核对普通回放与恢复当前状态的表述及实际接口。

## 2. 已接受配套入口

- [x] 2.1 保留 accepted current 来源并限制目标内容核验，验证 accepted 无关损坏可运行、目标/目录异常拒绝、pending page.js 仍拒绝及 guard 生命周期。

## 3. 代理域名解析

- [x] 3.1 向目的地守卫与两 Adapter 引擎参数传同一真实 Route，验证 Proxy 不要求本机 DNS、Direct 仍检查、canonical/bypass/PAC/字面限制和失败不直连。

## 4. runtime 恢复与容量

- [x] 4.1 复用显式恢复 owner 修复所选同版坏普通 proof，验证真实验签、完整本地资产核验、原子写入以及失败/离线/取消/坏签名/资产不符的旧状态保留。
- [x] 4.2 分离目录容量与浅枚举/128 认证预算，验证无关条目、primary/lease 优先、预算与统计诊断及无历史自动删除。

## 5. 整合

- [x] 5.1 执行受影响 Rust 测试和接口/集成检查，核实际编译身份并保存失败前驱和修后日志；不把隔离 fixture 当完整原生验收。
- [x] 5.2 核规范与最终实现一致，通过严格规范校验，提交并按授权整合到远端 main，保留根原六项 tracked dirty、.codex 和共享 target。
- [x] 5.3 在指定 handoff 保存五项最终行为、SHA/PR、验证及未测边界、最短本人体验清单并回传主聊。

## Workflow follow-up

- 依项目既有方式同步规范并归档已完成变更；公开指南待审稿后再上线。
- 保存报告与证据后结束本任务 Workers，保留 Lead 交付工作树等待主聊核验。

## 完成记录

- 实现 b04779a44600daa95327615c3049b921dd7bd026；PR #127 合并到 main，合并提交 df1bad2841a779f2d00d84a7c5cf9a46390be98a。
- Windows 定向回归、真实官方 EXE 同版 proof 修复与隔离 CLI/host 入口通过；同一实现在 Apple Silicon Mac 的三个目标编译检查和七组 74 项测试通过。本人 GUI 体验、Mac 完整 runtime 恢复及真实代理媒体链未作为已通过项。
- 四项主规范与 delta 读回一致，13 项主规范严格校验通过；根六项原 tracked dirty 保持原哈希，.codex 与共享 target 保留。
- 交付报告及中英文公开可审稿保存在 D:/Ameow-handoffs/issue120-implementation-20261130/；公开稿尚未上线。产品版本、已发布资产与站点不变。
