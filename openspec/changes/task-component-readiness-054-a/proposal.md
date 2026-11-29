# Proposal

## Why
图库组件故障不应阻塞已健康的视频能力。0.5.4 按 #113 已确认决定，让必要组件按需准备、可选增强缺失时沿引擎原生能力尝试，并修复旧 wheel 复用的 EOF 缺陷。

## What Changes
- 按任务必要工具就绪派发，背景准备共用一个 owner，原任务自动续接。
- Deno 和 aria2 为可选可信工具，冻结本次实际租约与调用。
- 健康安装记录配合轻量检查，异常定向复核；首次安装和更新继续完整验证及必要探测。
- 组件暂时网络故障每轮最多三次，间隔 15/60 秒；同运行去重，无持久重试账本。

## Capabilities
### New Capabilities
无。
### Modified Capabilities
- runtime-management: 按需就绪、轻量安装信任及后台有限重试。
- queue-lifecycle: 缺组件等待、可执行 FIFO 与 Generic 同 attempt 后备续接。

## Impact
runtime、preparation、queue、AutomaticAdapter、yt-dlp 调用与 Mac 取消声明。保持现有资源所有权、隔离环境、原生画质和手动选版；不修改站点、不发布发行。
