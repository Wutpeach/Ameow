# Tasks

## 1. 实体入场

- [x] 1.1 修改 Entry 普通入场 alpha 门槛与 cubic ease-out，并更新定向测试覆盖错峰、反向、退出、Reduced 和绘制命中连续性；运行 full_toolbar 与 full_surface 定向测试。
- [x] 1.2 同步 DESIGN.md 和 sidecar，核对正式 delta 保留原门槛、退出、遮罩和减少动态要求；严格验证 change。

## 2. 原生整合

- [x] 2.1 使用当前源码隔离 HWND 捕获同交互、同区域 Normal/Reduced 连续证据及反向过程，检查导出片段并完成无继承历史的独立 motion 复核，记录未测边界。

## Workflow follow-up

- 同步正式规范并归档变更；ready PR 安全 squash 合 main、根 main 仅 ff-only，准备 default-feature 普通 bins。
- #146 保持 Open，本人手感待验；完整报告与证据在指定交接目录。
