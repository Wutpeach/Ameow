# 开发文档

安装和使用 Ameow 请阅读[使用手册](https://wutpeach.github.io/Ameow/docs/)。本目录面向贡献者，开发环境与常用命令见 [CONTRIBUTING](../CONTRIBUTING.md)。

| 入口 | 用途 |
| --- | --- |
| [Ameow 专属 Skill](../.agents/skills/ameow-release-prep/SKILL.md) | 项目执行、文档写作、体验验收与发行准备的统一入口 |
| [CLI 使用与安装](../site/src/content/docs/docs/cli.md) · [English](../site/src/content/docs/en/docs/cli.md) | 版本可用性、包内入口和日常调用；[完整调用契约](cli.md) |
| [CLI 开发入口](developer-cli.md) | 隔离有限执行、离线场景、证据与旧工具替代 |
| [预览指南](preview.md) | Windows Gallery、原生场景与截图工具 |
| [原生 Notes](notes.md) | 图文数据、工具生命周期、保存与隔离原生验收入口 |
| [原生截图与录屏](screen-capture.md) | 采集、可编辑标注与 PIN、系统声、手动预览及 MP4/GIF 接口 |
| [组件按需准备](component-readiness.md) | 必要工具、可选增强、后台有限重试与隔离验证 |
| [规范维护](spec-maintenance.md) | OpenSpec 更新与验证范围 |
| [浏览器会话](browser-sessions.md) | 扩展加载、站点授权、自动同步及隔离验证 |
| [发行构建](../distribution/packaging.md) | 构建输入、签名、许可材料与发行检查 |
| [Windows 交付](../distribution/windows-delivery.md) | 安装版、便携版及更新资产 |
| [Mac 打包脚本](../scripts/package_macos.sh) | Apple Silicon 应用包入口 |

正式行为要求见 [OpenSpec](../openspec/README.md)，设计参考见 [DESIGN.md](../DESIGN.md)。
