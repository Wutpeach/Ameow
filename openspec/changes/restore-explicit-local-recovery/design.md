# Design

## Context

动机与批准范围见 proposal.md。原有错误传播把纯诊断当成启动和引擎结果处理的前置；设置已有轻量偏好保存，扩展已有代次与序号，重试已有冻结意图和去重。

## Goals / Non-Goals

复用现有所有权与状态形状，在原调用点解除无关前置。不建立第二套状态、准备服务或恢复账本，不处理 #120 和暂停的 #114。

## Decisions

- launcher audit 在原边界尽力写入，保留固定短告警。业务状态与 Mac 恢复 journal 继续返回真实错误。
- yt-dlp、gallery-dl 和组合 Adapter 先保留实际执行结果，纯诊断复制失败仅影响诊断可用性。原生输入/final 和真实 settlement 判断继续作为必要条件。
- shortcut 归入既有 preferences_only 判定，继续走原子 persist_preferences。实际输出目录改变仍走完整保存。
- Sessions 成功路径去掉旧 report_failure 前置。新快照沿原 nextSequence 与 grant/source 发送，成功响应后才清错。
- b23 没有既有身份时沿普通新 Job Retry 重新解析。已有身份仍由原受理边界核对，原冻结输入和去重不变。

## Risks / Trade-offs

- 辅助诊断可能缺失。只保留可得安全事实，缺失明确记录，不影响真实错误。
- 首次未知短链无法证明未改指。用户已接受显式重新解析的取舍，例外不延伸到已知身份。
- 隔离夹具不证明用户 App、浏览器或 Mac 原生流程。报告分别列明测试边界，由版本 Lead 整合后交本人验收。

## Migration Plan

无数据迁移或新依赖。分项本地提交交版本 Lead 接入，其统一收敛交叉文件和 main；回退可撤销对应提交。
