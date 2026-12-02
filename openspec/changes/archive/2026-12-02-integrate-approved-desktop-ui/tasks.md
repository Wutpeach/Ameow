# Tasks

## 1. 批准源与实现边界

- [x] 1.1 核批准 HTML 的 SHA256 和字节数，保全根已有改动，记录在交接目录 preserved-start 与 APPROVAL-SCOPE.md。
- [x] 1.2 映射真实工具动作并检查 GPUI 材质能力，以 Full Worker 的实现计划和原生能力证据核对。

## 2. 紧凑设置

- [x] 2.1 接入深浅表面、580×440 布局、主题卡、托盘胶囊及文字菜单，保留所有设置页和保存动作，以定向检查和原生多页截图核对。
- [x] 2.2 核长内容、等待、失败与键盘菜单不抽动或裁切，记录实际运行结果和未测限制。

## 3. Full 与外置工具

- [x] 3.1 接入 200×200 主体、中性表面、原环和纯图标 info，以深浅真实布局及受影响状态截图核对。
- [x] 3.2 实现真实工具动作、共同 hover 生命周期和有界滚拖，以固定命中、拖动不误点、菜单保存及生命周期定向检查核对。
- [x] 3.3 实现共享画质底片、浮层和工具名称连续动效，以快速反向、Unicode grapheme、减少动态及休止无唤醒的定向检查核对。

## 4. 整合与交付

- [x] 4.1 同步 DESIGN.md、sidecar 和正式桌面行为规范，运行 OpenSpec 严格校验并读回实现对照。
- [x] 4.2 在整合源码上运行必要编译和受影响功能检查，查看原生证据，报告真实覆盖与未测范围。
- [x] 4.3 提交任务分支、推送并合入远端 main，根 main 安全快进且保全 hash 不变，准备匹配日常构建并生成自包含 REPORT.md。

## Workflow follow-up

- 用户从根 main 执行 cargo run --locked 做产品 UX 最终体验。Demo 已接受不等于原生本人验收通过。
- 按现有方法同步主规范；本轮不归档其他历史 change。

## 当前验证范围

- 设置、画质确认权威、工具呈现与窗口 region 等 66 个不同定向测试分阶段通过，最终保存提示顺序增量已重新 build 及浅深 normal/failure 原生截图核对。
- 实际设置 ACK/复启、双入口画质同步与真实本机下载保留准确前序候选身份；最终 Windows 窗口 client/region 与提醒图形有独立回读和截图。
- Windows 物理跨区/拖拽、读屏、多显示器、Mac、连续动态像素/FPS 与 idle repaint 测量未执行；长错误/系统失败等仅按报告列出的实际范围核对。不得将合成场景或旧候选提升为本人 UX 验收。
- 准确源码、EXE 哈希、审查与限制集中保存在 D:/Ameow-handoffs/ui-main-integration-20261202/REPORT.md。4.3 已完成：PR #131 合并为 fe38d888，根 main 已安全快进；普通 GUI/CLI/Host 四 jobs 构建退出 0，保全 hash 不变。回执为同目录 main-sync-receipt.json 与 ordinary-build-receipt.json。
