# Proposal

## Why

普通 HTTP 整文件现有原生路径串行取数；提高原生分片数无法补足这个缺口。按 #107 已接受方向接入可选受管 aria2，保留提取、认证、资源结算与成品核验。

## What Changes

- 合资格 HTTP(S) 整文件通过 yt-dlp 官方外部下载器接口传给可信 aria2，默认每文件 4 路、一次一个文件。
- 原生点播分片并发 4；区间、图库与 FIFO3 保持原有责任。
- 真实 aria 进度桥送现有中性进度，取消、错误和临时文件仍由受管执行结算。
- 增加 Windows 固定资产与 Mac 官方源码构建、身份和许可材料。

## Capabilities

### New Capabilities

无。

### Modified Capabilities

- `download-execution`：可选整文件加速与原生分片并发。
- `runtime-management`：可选 aria2 的可信身份与不阻断原生路径。

## Impact

影响 yt-dlp Adapter、应用固定插件、双平台运行时清单和构建许可文档。运行时就绪由 #113 独立实现并由 Lead 整合。不增加设置 UI、后端、传输内核或发行授权。
