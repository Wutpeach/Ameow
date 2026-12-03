---
version: 1
slug: "src-notes-window-rs"
primary_target: "src/notes_window.rs"
related_targets:
  - "src/notes_chrome.rs"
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

FIRST VIEWPORT: 初始约400×440的可调整窗口，顶部为当前标题、浏览/搜索、新建和必要操作，正文为主区。顶栏自绘并隐藏系统装饰；只有标题空白拖移，X保存后隐藏。T式排版入口默认收起，固定在34px底栏右侧，展开工具位于左侧，T原位收回；低频导出/删除在动作查询，预览临时覆盖正文并可Esc退出。位置尺寸记忆，不随输入增高，保留resize和系统阴影。

FORM: seed: none (pinned)。批准稿指定“常态只呈现标题、浏览/搜索、新建、必要操作与正文”，并要求“沿当前设计体系制作”，后续用户明确增加默认收起的排版条、完整自绘chrome和同窗查询浮层；沿现有材质实施。窗口数据与Full、下载目录独立，失焦仍浮动且不持续抢焦点。

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Verification boundary

Notes 使用同一 Ameow 宿主内的 Rust/GPUI 原生编辑层，不接 WebView。窗口隐藏与功能停用须可区分：隐藏继续最近笔记，停用先保存再释放本工具窗口、输入、后台任务和快捷键，不影响下载或笔记数据。启用/打开不受下载引擎准备失败阻挡；未使用时按需持有资源，不扩展为多进程或插件界面。

实际Rust值与设计正文/sidecar随实现同步。原生中文输入、焦点、剪贴板和图文保存按平台留证；工程检查不能代替本人输入手感。生产界面已接入同宿主，原生编辑器直接投影稳定块与合并文本run，不展示Markdown源码或probe诊断栏。所有文字、格式、图片共享一份选区与事务历史。常态无保存成功状态条；保存失败提供局部重试，退出结算时临时遮住编辑以防迟到输入。待办勾使用本窗口明确的主文字颜色，不改变共享SVG。

冻结 a94300dc 的 Mac 实测覆盖中文组合提交/取消、跨段反向替换与统一undo/redo、图片移除恢复、逐篇history和写失败恢复。后续修复的 Windows 隐藏原生像素、模拟回调与消息捕获各有独立证据，不等同真实键盘或最新Mac输入通过。最终产品UX、候选框定位和两端系统剪贴板/拖入/选择仍由对应平台继续验收。

## Window layout refinement

40px自绘顶栏，28px命中与15px字形。左侧按动作查询、笔记搜索、新建排序，右侧仅隐藏X；标题按窗口中心对齐、窄窗省略。标题／中段空白使用原生Drag命中声明，Windows走HTCAPTION，Mac保留原生移动调用；按钮、正文、底栏与查询遮罩隔离。正文15px／22px、水平20px／垂直16px，段落统一8px间距。34px底栏始终保留，T按钮固定底部右侧，展开与收起不改变正文几何，工具串内不放关闭X；选中态派生自编辑Snapshot。标题／列表180px小菜单在入口附近，笔记／最近删除／动作查询以共用居中浮层叠在正文之上。输入在顶、内部滚动、底部轻键盘提示，遮罩首点击不穿透，取消恢复原反向选区与滚动。切篇先可靠保存；失败保持原篇。Ctrl/Cmd+K继续链接，不新增虚假动作快捷键。

Motion有限进入160ms／退出100ms，hover120ms／90ms，小菜单140ms／90ms，减少动态直达终态。隐藏清提示、动效和焦点；组合输入与退出barrier优先。Windows本轮完整窗口WGC和原生style／矩形证明无系统标题带，受控派发证明局部交互及实际保存失败恢复；不是Windows真人OS输入或系统拖移验收。Mac本轮未编译／运行，本人UX继续待用户体验。
