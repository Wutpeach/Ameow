# Design

## Context

现有 yt-dlp Adapter 已有独占插件目录、官方进度模板、可信 ExecutionContext 与受监督子进程。#113 提供可选工具的租约和背景准备。

## Goals / Non-Goals

以官方 Aria2cFD 负责传输、Cookie、头、HTTP 代理和输出文件。保留私有解析在 Adapter 内，不加 UI 或第三站点后端。

## Decisions

考虑 Rust 自建传输桥和固定 Python 原生边界桥。采用后者，数据形状继续使用 info_dict 与 _hook_progress，不增加核心事件。仅受管 before_dl 插件可装载；实际格式不兼容时保持原生。默认 x4/s4/j1，原生分片 N4。

可选工具使用 context.optional_tool("aria2c.exe")，本轮没有可信可选租约时不注入路径，可选项失效不阻断健康原生路径。Windows 使用固定官方包。Mac 使用固定官方原版源码、AppleTLS 和系统 zlib，减少私有依赖闭包。真实构建归档经打包器核对清单后放入 App，来源 bundle://aria2c.tgz，复用共享准备的复制、校验、解包、探测和租约，不新建公开资产服务。

## Risks / Trade-offs

- HTTPS-to-proxy、原生 chunk 或请求语义不同 → 具体输入走原生；不依站名或登录状态 blanket gate。
- 原生进度钩子不提供 aria 持续字节 → 在官方子进程调用边界解析有限字节摘要并调用相同 progress hook；不采样稀疏文件大小。
- Windows 官方旧静态依赖 → 保留准确许可、源码与 TLS 限制，公开再分发补齐完整对应源码材料。
- Mac 产物无法从 Windows 推断 → 必须实际 Mac 构建，最终 hash/来源由真实回执填写。

## Throughput checkpoint

- Blocking first steps：固定现有工具/插件边界，先完成输入身份和构建脚本。
- Independent workstreams：桥接代码与资产/规范独立处理。
- Shared mutable state：本树插件文件归唯一实现者，运行时 Rust 归 A 的独立树，Lead 最终整合。
- Smallest safe decomposition：一个桥接实现者加本线程资产/验证；不再分裂同一生命周期。
