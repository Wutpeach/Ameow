# Product

<!-- impeccable:product-schema 1 -->

## Platform

adaptive

Ameow 是 Windows x64/MSVC 与 Apple Silicon macOS 的 Rust 桌面应用。这里的 adaptive 指两端遵守所属系统的输入、窗口和快捷键惯例；不是移动端范围。

## Users

在浏览器、视频和设计等日常工作中，需要快速下载、截取已有视频片段或随手记录文字与截图的人。首位实际使用者通过根 main 的普通开发入口体验。

## Product Purpose

围绕具体日常任务提供随叫随到的小工具，帮助用户快速开始、专注当前对象、完成后自然回到原工作。核心操作、保存、取消、恢复和失败处理须完整可靠。

## Operating Context

Compact 收起外观与 Full 下载操作共用现有状态权威；后台多任务队列持续工作。独立工具窗口可以与原应用并存，不因 Full 收起一并消失。用户正常工作时避免抢前台、移动指针或重构建占满机器。

## Capabilities and Constraints

Notes 首版支持多篇但一次编辑一篇、直接基础格式、截图/图片、本机自动保存、正文搜索、最近删除恢复和单篇可携带导出。显示时保持在普通应用窗口之上，失焦保留，不提供普通窗口模式或置顶开关。普通呼出继续最近笔记，新建是独立动作。笔记与下载目录独立。

Notes 集中管理窗口已取消。首版不做云同步、外部 Markdown 目录双向编辑、知识库结构、AI、提醒、表格、嵌入块、新截图工具或 OCR。编辑器和内部格式属于通过真实原生输入/保存试验后决定的实现选择。

## Brand Commitments

保留 Ameow 已确认猫咪与现行桌面设计体系。Raycast Notes 是便笺使用体验参考，Pane 固定源码仅作实现研究；不补齐参考产品的全部能力。

## Product Principles

- 以具体日常任务决定范围，主动取舍。
- 保持常态信息与反馈轻巧克制，低频操作按需展开。
- 可靠完成核心流程，必要错误必须可解释、可恢复。
- 专注当前对象不限制后台多任务、队列或独立工具窗口。
- 技术验证与本人体验分开记录，未体验不填 UX PASS。

## Evidence on Hand

已批准的 Notes 首版计划与批准回执位于 `D:/Ameow-handoffs/notes-v1-implementation-20261202/`；当前行为合同在 OpenSpec，真实设计值见 DESIGN.md 关联 Rust 源码。历史 Demo、其他平台检查及构建成功不能充当本次原生 UX 验收。
