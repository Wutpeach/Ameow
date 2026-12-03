---
version: 1
slug: "src-notes-window-rs"
primary_target: "src/notes_window.rs"
related_targets:
  - "src/notes_editor.rs"
  - "src/notes_native.rs"
  - "src/notes/model.rs"
  - "src/notes/store.rs"
---

# Notes

Mode: Operate. Windows 与 macOS 桌面原生工具窗口。用户在浏览器、视频或设计工作旁记下文字与截图，再回到原工作。

## Direction contract

THESIS: 一次专注当前一篇，常态让正文占据主要空间。浏览、格式和管理按需展开，不恢复集中管理窗口或常驻知识库侧栏。

OWN-WORLD: 沿用 main374d1441 的轻中性材质、细轮廓、系统字体和局部中性反馈。颜色由现行 Rust tokens 传入；正文可读性优先，图标沿现有 SVG 体系，不引入另一套材质或圆环。

STORY: 普通呼出继续最近篇并可立即写；新建是明确独立动作。标题由正文首个非空行产生，搜索按需帮助回到另一篇，真实保存错误在操作附近提供重试。

FIRST VIEWPORT: 初始约400×440的可调整窗口，顶部为当前标题、浏览/搜索、新建和必要操作，正文为主区。格式与低频导出/删除由就近菜单展开，预览临时覆盖正文并可Esc退出。位置尺寸记忆，不随输入增高；保留所属平台窗口惯例。

FORM: seed: none (pinned)。批准稿指定“常态只呈现标题、浏览/搜索、新建、必要操作与正文”，并要求“沿当前设计体系制作”，不重开风格或工具条探索。窗口数据与Full、下载目录独立，失焦仍浮动且不持续抢焦点。

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Verification boundary

Notes 使用同一 Ameow 宿主内的 Rust/GPUI 原生编辑层，不接 WebView。窗口隐藏与功能停用须可区分：隐藏继续最近笔记，停用先保存再释放本工具窗口、输入、后台任务和快捷键，不影响下载或笔记数据。启用/打开不受下载引擎准备失败阻挡；未使用时按需持有资源，不扩展为多进程或插件界面。

实际Rust值与设计正文/sidecar随实现同步。原生中文输入、焦点、剪贴板和图文保存按平台留证；工程检查不能代替本人输入手感。生产界面已接入同宿主，原生编辑器直接投影稳定块与合并文本run，不展示Markdown源码或probe诊断栏。所有文字、格式、图片共享一份选区与事务历史。常态无保存成功状态条；保存失败提供局部重试，退出结算时临时遮住编辑以防迟到输入。待办勾使用本窗口明确的主文字颜色，不改变共享SVG。

冻结 a94300dc 的 Mac 实测覆盖中文组合提交/取消、跨段反向替换与统一undo/redo、图片移除恢复、逐篇history和写失败恢复。后续修复的 Windows 隐藏原生像素、模拟回调与消息捕获各有独立证据，不等同真实键盘或最新Mac输入通过。最终产品UX、候选框定位和两端系统剪贴板/拖入/选择仍由对应平台继续验收。

## Window layout refinement

顶部44px统一一行入口，正文15px／22px、水平20px／垂直16px留白，段落只保留窗口8px块间距。格式与更多改为右上232px浮层，保留正文与反向选区；26px菜单行按排版、图片、导出／删除分组，方向键和Tab可达，Esc／外部点击返回编辑。小窗口菜单滚动，禁止组合未决和退出锁期间改格式。搜索／最近删除共用标题返回与紧凑两行结果，不新增常驻工具条或保存成功栏。所属平台标题栏、阴影与窗口操作不作推断或改动。本轮隐藏GPUI像素与受控输入验证单独留证，真实操作手感和本人UX仍待审。
