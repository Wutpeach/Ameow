## Why

修复 #146 本人体验反馈中的点击残留焦点圈与滚动末端渐隐突变。原六项工程已合入，但本人 UX 尚未通过。

## What Changes

- 鼠标点击保留真实焦点，仅键盘操作显示焦点提示；按压使用短促、可中断的压下与恢复反馈。
- 两端渐隐随剩余滚动距离提前平滑退去，反向连续恢复；减少动态保留短淡变。
- 保留悬停尺寸、固定命中、名称、滚动终点与工具命令，不改 Full/Compact 或磁吸节奏。

## Capabilities

### Modified Capabilities

- desktop-interaction：工具条输入方式对应的焦点提示、按压反馈及两端渐隐连续性。

## Impact

影响 full_toolbar.rs、full_surface.rs、Full 输入方式记录及设计参考。复用现有 Scalar 和稳定图标缓存，无新依赖。只做 Windows 定向原生验证，本人手感和未测平台保留未知。Related #146。
