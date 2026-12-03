# Design

## Context

见 proposal.md。a46fa94d 中普通与 fixture 各有 WindowOptions，且普通 appears_transparent=false；Panel::Format 替换顶层菜单内容，编辑器与保存 owner 已稳定。GPUI 当前平台支持自绘标题栏、应用接管拖移、边缘调整与系统阴影；已有 Motion 提供有限轨迹与减少动态。

## Goals / Non-Goals

**Goals:** 共用窗口 builder，当前文档单 owner，固定正文视口，8项保护保全。Windows 整窗实证；Mac 未实测明确标记。

**Non-Goals:** 不新增文档格式、数据版本、UI运行时、发行或跨工具重构。

## Decisions

- 窗口配置集中在 Notes 模块，由普通和 fixture 调用；显式自绘标题栏和应用拖移，仅标题区域触发原生移动。保留 GPUI 正常可缩放窗口与系统阴影，优先使用平台现有装饰隐藏能力，不另造全窗 Win32 消息代理。
- View 持有界面偏好与 Motion；新 View 的 Aa 初始收起，同 View 隐藏恢复保留，重启默认收起。底部固定高度，Aa 入口和排版命令在同一区域替换，不改变正文几何。相比动态增高底栏，这能直接避免光标跟随／滚动校正跳动。
- FormatAction 继续驱动现有编辑／history，Panel 明确区分动作查询、笔记查询、最近删除、标题和列表子菜单；选中态从 Snapshot 派生，不维护第二份格式真值。两个查询浮层复用一份查询Input、列表cursor／scroll与遮罩，退出层缓存仅供绘制。已知动作使用有界枚举，不引入通用registry。
- 搜索切篇使用单个pending目标，等当前篇及其导入保存确认后切换；保存失败撤销pending并在原浮层显示重试，原会话不动。原有普通新建和编辑／退出owner保持，不借查询重写存储。
- 界面状态即时提交，Motion 仅投影显隐、短位移和控件底片；退出时缓存的菜单仅绘制且不能接收命令，锁／组合 guard 保持原 owner。120–170ms进入、约100ms退出；减少动态静态收敛，不常驻定时器。
- 使用已有 WGC 工具对 owned 离屏可见窗口采集完整帧，记录样式、WindowRect／ClientRect和前台PID；客户区 raster 只补布局细节。旧新用同一份种子数据的独立副本，避免删除样本漂移。

## Risks / Trade-offs

- 原生窗口隐藏装饰可能影响 resize 或 Mac traffic lights → 核锁定平台来源、Windows真实样式／矩形与 owned resize，Mac未实测不填通过。
- 点击排版可能改变焦点与反向选区 → 命令读取原 Snapshot，受控事件与保存／undo回归核对；真实IME手感另留本人体验。
- 动画退出层遮住正文或迟到反转 → 活跃Panel唯一权威，退出层只画不拦截，连续帧与减少动态验证。

## Migration Plan

保持当前数据原样，以有界提交和 ready PR 整合 main，安全快进根开发树，仅构建受影响 GUI。恢复使用提交历史，不覆盖原 dirty 或用户数据。
