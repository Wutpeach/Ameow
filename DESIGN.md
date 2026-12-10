---
name: Ameow
description: 安静地呈现下载，以克制的图形、就近的反馈和一致的交互表达状态。
colors:
  blue-light: '#0285ff'
  blue-dark: '#3d9aff'
  orange-light: '#ef720d'
  orange-dark: '#f68f3c'
  green-light: '#199a4d'
  green-dark: '#3cbb72'
  red-light: '#e3474c'
  red-dark: '#ee5c61'
  error-text-light: '#b8323c'
  popup-action-light: '#006acb'
  popup-action-dark: '#3d9aff'
  popup-action-hover-light: '#005bab'
  popup-action-hover-dark: '#75b5ff'
  popup-action-text-light: '#ffffff'
  popup-action-text-dark: '#102338'
  popup-success-text-light: '#16733b'
  popup-success-text-dark: '#3cbb72'
  surface-light: '#ffffff'
  surface-dark: '#232427'
  neutral-light: '#62656b'
  neutral-dark: '#a5a8ad'
  border-light: '#ecedef'
  border-dark: '#2e3033'
  badge-light: '#f2f2f3'
  badge-dark: '#2b2c2f'
  primary-text-light: hsl(220 4.3902439024% 16%)
  primary-text-dark: hsl(217.5 4.6511627907% 90%)
  settings-film-light-start: '#fdfdfd'
  settings-film-light-end: '#f1f4f8'
  settings-film-dark-start: '#2d3037'
  settings-film-dark-end: '#282b32'
  desktop-menu-light: '#fafbfd'
  desktop-menu-dark: '#2f343e'
  full-film-light-middle: '#fbfbfb'
  full-film-light-end: '#f5f6f7'
  full-film-dark-start: '#303236'
  full-film-dark-middle: '#2c2e32'
  full-film-dark-end: '#282a2e'
typography:
  body:
    fontFamily: Segoe UI, Microsoft YaHei UI, sans-serif
    fontSize: 13px
    fontWeight: 400
    lineHeight: 20px
  title:
    fontFamily: Segoe UI, Microsoft YaHei UI, sans-serif
    fontSize: 15px
    fontWeight: 500
  caption:
    fontFamily: Segoe UI, Microsoft YaHei UI, sans-serif
    fontSize: 12px
    fontWeight: 400
    lineHeight: 18px
  floating:
    fontFamily: JetBrains Mono, Microsoft YaHei UI, monospace
    fontSize: 12px
    fontWeight: 400
  queue:
    fontFamily: JetBrains Mono, Microsoft YaHei UI, monospace
    fontSize: 10px
    fontWeight: 400
  queue-status:
    fontFamily: JetBrains Mono, Microsoft YaHei UI, monospace
    fontSize: 8px
    fontWeight: 400
    lineHeight: 14px
  desktop-label:
    fontFamily: Segoe UI, Microsoft YaHei UI, sans-serif
    fontSize: 11px
    fontWeight: 400
    lineHeight: 16px
  desktop-option:
    fontFamily: Segoe UI, Microsoft YaHei UI, sans-serif
    fontSize: 12px
    fontWeight: 400
    lineHeight: 20px
rounded:
  icon: 4px
  control: 6px
  dropdown: 8px
  panel: 12px
  field: 10px
  menu: 14px
  menu-item: 10px
  settings: 20px
  theme-card: 12px
  theme-preview: 8px
  full: 20px
  compact: 30px
  circle: 9999px
  settings-icon: 8px
spacing:
  xxs: 2px
  xs: 4px
  sm: 8px
  md: 12px
  lg: 16px
  xl: 24px
  xxl: 32px
components:
  page-video-toolbar:
    height: 32px
    typography: '{typography.body}'
    rounded: '{rounded.circle}'
  page-video-controls:
    typography: '{typography.body}'
  browser-popup:
    width: 240px
    padding: 12px
  button-standard:
    backgroundColor: '{colors.surface-light}'
    textColor: '{colors.primary-text-light}'
    typography: '{typography.body}'
    rounded: '{rounded.control}'
    padding: 0 12px
    height: 32px
  button-full-info:
    backgroundColor: transparent
    textColor: '{colors.neutral-light}'
    rounded: '{rounded.circle}'
    size: 24px
  button-popover-icon:
    textColor: '{colors.neutral-light}'
    rounded: '{rounded.icon}'
    size: 24px
  button-settings-icon:
    backgroundColor: transparent
    textColor: '{colors.neutral-light}'
    rounded: '{rounded.settings-icon}'
    size: 32px
  button-full-close:
    rounded: '{rounded.circle}'
    size: 28px
  button-state-action:
    rounded: '{rounded.circle}'
    size: 16px
  chip-queue-summary:
    backgroundColor: '{colors.badge-light}'
    textColor: '{colors.neutral-light}'
    typography: '{typography.queue}'
    rounded: '{rounded.control}'
    padding: 0 6px
    height: 22px
  input-path:
    textColor: '{colors.primary-text-light}'
    typography: '{typography.floating}'
    rounded: '{rounded.field}'
    padding: 6px 6px 6px 12px
  nav-settings:
    textColor: '{colors.neutral-light}'
    typography: '{typography.body}'
    rounded: '{rounded.field}'
    padding: 0 8px
    height: 36px
  full-toolbar:
    width: 34px
    drawWidth: 46px
    height: 184px
    visibleGap: 15px
    hitOriginGap: 12px
    hitOriginTop: 8px
    typography: '{typography.desktop-label}'
  notice-inline:
    textColor: '{colors.neutral-light}'
    typography: '{typography.caption}'
    rounded: '{rounded.field}'
    padding: 10px
  full-surface:
    size: 200px
    rounded: '{rounded.full}'
  full-toolbar-button:
    size: 28px
    hoverSize: 36px
    iconSize: 14px
    hoverIconSize: 16px
    rounded: '{rounded.circle}'
    textColor: '{colors.neutral-light}'
  settings-window:
    width: 580px
    height: 440px
    rounded: '{rounded.settings}'
  settings-field:
    width: 192px
    height: 32px
    rounded: '{rounded.field}'
    typography: '{typography.desktop-option}'
  settings-menu:
    width: 192px
    rounded: '{rounded.menu}'
    padding: 4px
  settings-menu-item:
    height: 31px
    rounded: '{rounded.menu-item}'
    padding: 0 9px
    typography: '{typography.desktop-option}'
  theme-card:
    rounded: '{rounded.theme-card}'
    padding: 4px
    typography: '{typography.desktop-label}'
  theme-preview:
    height: 57px
    rounded: '{rounded.theme-preview}'
  button-full-info-alert:
    size: 24px
    rounded: '{rounded.circle}'
    backgroundColor: transparent
    textColor: '{colors.red-light}'
  screen-capture-radial:
    size: 216px
    trackWidth: 4px
    toolSize: 44px
    iconSize: 24px
    labelHeight: 30px
    labelFontSize: 14px
    enterMs: 240
    exitMs: 110
    reducedMs: 65
  screen-capture-magnifier:
    width: 182px
    height: 218px
    columns: 15
    rows: 9
    cellSize: 10px
    typography: '{typography.caption}'
    rounded: '{rounded.dropdown}'
    padding: 6px
    pointerGap: 22px
  screen-capture-candidate:
    switchMs: 150
    reducedMs: 0
---

# Design System: Ameow

## Overview

**Creative North Star: “安静地呈现下载”**

Ameow围绕具体的日常任务提供随叫随到的小工具。每个工具用清楚的默认流程，帮助用户快速开始、专注当前对象、完成后自然回到原工作。功能范围主动取舍，核心流程保持完整可靠；界面优先呈现当前所需的信息与操作，低频能力按需展开，反馈及时而克制。新增能力以是否改善核心使用流程判断，不追求覆盖专业软件的全部功能。

桌面宿主与新增工具界面采用 Rust/GPUI。Ameow 可以常驻，下载、Notes 等工具共用轻量宿主，各自按需启停和持有窗口、输入、后台任务及快捷键资源；工具界面不引入 WebView。新增包体增长须克制，冷呼出与后台开销保持轻巧。隐藏保留续写，停用先保存再释放本工具资源，不删数据、不停止其他工具；Notes 启用与打开不依赖下载引擎准备成功。

Ameow 的界面小巧、精致，以轻中性雾面、细轮廓和局部柔光形成层次，有选择地使用高光与平底。圆环、图标、短标签和稳定布局呈现下载；操作靠近对象，状态反馈发生在原位。已经由图形、标题或当前值表达的信息，不再堆成副标题、长按钮或说明段落。Compact 只承担收起外观，下载信息集中在 Full；设置与诊断按需提供完整信息。专注当前对象不限制多任务、后台队列或独立工具窗口，小巧也不意味着固定窗口尺寸或牺牲可读性。

本文记录截至 2026-12-07 的用户确认边界与代码配置。Artifact 33 的材质与既有Full动效保留；设置布局和本轮工具行为以已通过的v34为准，主线接入已获授权。原生实现验证与本人最终体验分别记录。设计边界约束后续修改；具体实现值以 [tokens.rs](src/tokens.rs)、[download_ui.rs](src/download_ui.rs)、[settings_window.rs](src/settings_window.rs)、[settings_components.rs](src/settings_components.rs)、[settings_browser_sessions.rs](src/settings_browser_sessions.rs) 和对应 owner 为准。发现差异时先查用户最新决定与受影响实现，不能把偶发现象或旧证据中的废弃样式重新立为规则。

**Key Characteristics:**

- 围绕具体日常任务主动取舍范围，核心保存、取消、恢复与失败闭环完整可靠。
- Rust/GPUI 共用轻量宿主，各工具按需启停，隐藏与保存后停用分别表达。
- 密度紧凑，标题、状态、操作各司其职。
- 按容器选择形状，同类同密度操作保持一致。
- 以中性色承载操作，以语义色区分真实状态。
- 反馈就近、可解释，普通退出与正常准备过程保持安静。
- 普通控件动效克制，保留已验收的 Ameow 磁吸与形变手感。

## Colors

使用 frontmatter 的浅色、深色成对色值；新控件复用 Palette，不能在页面内另造相近色。组件 token 中的浅色引用是文档默认示意，深色实现必须切换到同名 dark 角色。

### Primary

下载蓝用于下载进度及既有主题中的焦点、选择语义。它不是所有图标按钮的常驻强调底色。

### Neutral

surface 承载窗口，badge 提供轻量底色，border 划分边界，neutral 承载辅助文字与普通图标，primary-text 承载正文。正文色由 neutral 保持色相与饱和度、调整亮度得到；浅色错误正文使用 error-text-light，深色使用 red-dark。

橙色表示转码，绿色表示成功，红色表示失败、部分失败及破坏性操作。它们是状态色，不是额外的品牌主色。

转码橙仅来自实际编码调用或精确编码的有效运行观察。普通兼容编码显示橙色未知进度弧和“转码中”／“Transcoding”；队列英语缩为“Encoding”，保留空的中性轨道。精确编码保留当前执行的新鲜媒体时间百分比和处理倍率，使用橙色环／轨道；数值缺失或两秒过期时撤下数字与填充，编码仍活动时保留橙色未知弧。受控恢复显示“重试转码”／“Retry encode”和原等待色，新的编码实际开始才再转橙。copy 合并、仅换封装、校验、保存及取消／停止／清理未确认继续各自事实与优先级。真实阶段切换不补满蓝环、不等待演示动画，也不新增最短橙色停留。

**The Neutral Action Rule.** 复制、重试和普通更新操作使用中性处理；关闭、取消、退出按其破坏性语义强调。页面处于失败状态不意味着整页按钮都要染红。真实错误可以使用语义色文字、图标与浅背景。

## Typography

设置与托盘使用系统 UI 字体；Full 浮层和队列保留 JetBrains Mono 与中文回退。Windows 使用 frontmatter 中的字体栈；macOS 代码声明 Helvetica Neue 与 PingFang SC，尚不构成原生验收。

正文使用 body，页标题使用 title，说明与提示条使用 caption。队列分别使用 queue 与 queue-status；这些微型字号只属于既有紧凑队列，不能扩散到设置页或浮窗操作。图标复用 [assets](assets) 中的现有资源，禁止用 emoji 或文本字符冒充图标。

**The Single Message Rule.** 标题表达对象，状态表达事实，按钮表达动作。删除重复解释与“刚刚检查”一类低价值尾注；保留用户做决定所需的真实错误、恢复方式和被截断内容。 辅助指引优先融入按钮、字段占位、录入／加载状态和按需提示，不在控件下散放小字。确有必要的冲突或失败说明，与可恢复操作组成就近、紧凑的提示条或小浮层，鼠标与键盘均可发现；不只留警告图标或仅悬停可见，也不把每句说明包成大卡。成功确认优先在控件内短暂反馈，不重复增加成功小字。

## Layout

### 窗口与密度

Compact 可见表面为 60px，圆角取 compact；Full 可见表面为 200px，圆角取 full。外侧 gutter 分别为 10px、14px，基础正方形 carrier 分别为 80px、228px。Full 工具条可见时，原生窗口向右增加 122px，容纳工具、名称和桥接命中区；主体仍为 200×200，Compact 的 carrier 与磁吸形变不变。表面尺寸、原生窗口边界与按钮点击范围是不同概念，不能互相替代。中间形变由 [model.rs](src/model.rs) 的 Geometry 管理；实际绘制按已应用原生窗口与 GPUI drawable 的较小视口呈现，材质复用稳定200px纹理，本帧 surface/radius 通过GPUI图像bounds和GPU圆角裁切呈现，原生尺寸继续按原曲线安全排队更新。动画几何不进入SVG准备缓存键。扩展和共同命中见 [full_surface.rs](src/full_surface.rs)。

Full 默认使用批准的 synth 中性底膜、细轮廓和弱纵向反射，状态光源为 25%，原环笔画与语义色保留。浅色底膜为白／#fbfbfb／#f5f6f7，深色为 #303236／#2c2e32／#282a2e；实际透明度与低强度源分布由缓存原生绘制维护，不为环体添加更重高光。工具按钮保持中性。

外置工具条仅随 Full 展开，按 2026-12-07 通过的设置 v34 提供目录、截图、录屏、便签和设置五项可配置入口，默认全部显示并按此排序。显隐、拖动排序、上下移动和默认操作保存后，绘制、命中、名称、焦点与原生区域读取同一有效顺序；全部隐藏时不保留外置透明命中。粘贴与队列保留在 Full 内部。圆钮 28→36px、图标 14→16px，仅目标放大且中心固定；命中与 pitch 固定 34px，绘制层宽46px，顶部另留16px绘制余量，位于既有原生窗口内。最终内容坐标决定逐项mask，负Y不将下方隐藏项带入首屏。命中保持34px宽并跟随呈现Y，邻项按当前中心分界；名称/focus/native映射同行。Full终态viewport184px；工具轨道恢复原位置，原点为Full右边+12px、Full顶部+8px。28px常态首圆可见顶部比Full低14px，可见水平净距15px；hover36px绕原中心放大，上缘仍比Full低10px。既有gutter/46px画布保留影子与6px共同磁吸余量；滚动不重设顶锚点，展开途中视口仍不超过表面减上下各8px。

名称在按钮右侧居中，以22px高、6px横内距、6px圆角、97%中性底片配成对浅深前景，独立于列表渐隐；禁用圆底96%、图标58%，命令仍禁用。图标与轻阴影只在主题或DPI变化时准备稳定像素，动画用既有tiny-skia小画布合成；圆底、图标及键盘焦点在正式renderer一起alpha渐隐到底层桌面。离端至少34px时保留原轮廓：上端0→8px恢复，下端140px前全不透明、150px为.35、176px为0；接近任一终点时按剩余距离在34px内smoothstep退去，反向连续恢复。Reduced位置立即吸附，遮蔽强度65ms淡变；不可见项无点击，命中裁切共用当前强度。

鼠标点击保留真实焦点供键盘接续，焦点圈仅在键盘操作时显示；鼠标按下、移动和滚轮恢复鼠标提示方式。按下80ms从当前外观压缩圆底与图标最多8%、减弱轻阴影并加中性底色，松手110ms回当前hover，移出、取消或有效拖动清除按压，快速连点连续重定向。Reduced不压缩，仅65ms颜色与阴影淡变。命令不等待动效，按压与渐隐样本纳入实际帧缓存和有限帧请求。

内容高度以最后中心加18px最大半径及2px正常底内距计算，末吸附允许小于34px，默认五项在184px轨道中完整显示，内容高度随有效项数计算。滚拖阻力、阈值、吸附和短名称时序保留，快速换目标从当前外观接续；Reduced使用静态目标放大及既有短淡变。Full、工具圆钮、名称、渐隐和焦点每帧共用原visual_offset与6px spring，原生命中、GPUI命中及名称桥接同步；独立工具窗口不跟随。禁止占位工具、全条背景、桌面取色或箭头。

设置 v34 使用144px侧栏的七项平级导航：常规、快捷键、功能与入口、下载、截图与录屏、便签、更新与维护。无品牌顶行、重复页大标题、页内大纲或贴底父组。快捷键集中一页，常规的启动与减少动态在上、外观居中、语言在底。更新与维护底部为关于区，名称版本紧贴、更新操作最右，项目及许可使用普通正文和右侧图标，区内不加分隔。沿用原生桌面布局与 spacing 尺度，不凭网页经验添加未经确认的移动端断点；子页返回入口位于标题前或同一标题行。

设置保持 580×440 的紧凑桌面布局，外窗 20px、字段与文字动作 10px、菜单 14px／内部选项 10px／内距 4px。同类标签／控件行使用 38px 最小高；文字菜单与快捷键字段共用 192px 右侧列、32px 控件高，字段值左对齐。必要多行内容可增高并沿原滚动与焦点可见机制处理。正文使用 13px，文字菜单值 12px，短标题使用 15px，v34分组标题使用14px／21px、600字重；主题和托盘紧凑标签使用 11px。不要为页面整齐裁掉必要说明或移动焦点顺序。

开机启动与语言各占一行。主题为浅色、深色、跟随系统三张原生缩略预览，卡片 12px、内图 8px、内距 4px；选中只一圈外轮廓。托盘图标为中性共享分段胶囊，复用现有跟随外观、Ameow Blue、Apricot 的真实 PNG，不另造样式。语言、默认画质与编码保留文字菜单。默认画质与 Full 菜单读取同一确认值，并走同一个真实保存 owner；pending 禁用、失败保留确认值。快捷键用真实修饰键帽、Mac 原生符号与编辑图标表达，站点动作继续保留文字。

设置底面与控件复用 `NeutralMaterial`：浅色膜由 #fdfdfd 到 #f1f4f8，深色由 #2d3037 到 #282b32；侧栏与主内容共底，选中导航使用局部中性底片。文字菜单为浅 #fafbfd／深 #2f343e，使用细轮廓和有偏移的轻阴影。原生渐变表达中性膜与反射，不声称浏览器 backdrop blur 或真实折射。通用 Kit 的 control 6px 与队列原有密度继续由其所属组件维护。

**The Stable Settings Rule.** 设置页的内部读取、配置和偏好保存使用原控件禁用或中性占位，不插入短暂过程行。对会影响后续内容位置的状态区域预留空间；真实失败、权限及主动更新进度继续就近表达，保留详情与恢复操作。

下载页的「视频编码」复用38px设置行与192px文字菜单，提供自动、GPU、CPU；保存期间使用原控件禁用。GPU不可用/编码器失败使用CPU的说明放在就近信息按钮，保持正常页面简洁。能力检测不插入启动过程行、不覆盖已保存选择。

Windows设置关闭按钮24px，顶部与右侧各8px内距；顶部保留32px独立拖动区，页面滚动内容不进入关闭控件区域，内容底内距8px。macOS原顶部16px与底部12px内距保留。扩展等设置弹窗有独立内容滚动区，键盘遍历揭示可用操作，关闭控件不随内容滚动。Windows真实设置关闭时结束录入并隐藏，停止页面刷新、释放圆盘编辑器；重开读取owner确认值，Capture页按需重挂。一次性预览仍销毁，Mac关闭生命期不变。

自定义工具SVG使用currentColor前景契约，使Full缓存RGBA与设置SVG遮罩两条绘制路径都跟随Palette；不将固定白色描边带入浅色工具圆钮。截图与便签的批准路径、尺寸和笔画保持一致。

普通关闭后的隐藏设置缓存重开时按当前主浮窗、目标工作区和DPI定位；已显示或仅隐藏的实例保持位置。关闭后只清放弃录入的本地错误，真实保存／注册owner失败继续呈现，不能用清提示制造成功。

### 截图与录屏

截图编辑围绕真实原图与可编辑标注对象组织。选区尺寸、调整手柄和候选边界靠近对象；人工调整后不再用智能候选抢回边界。圆盘模式只保留复制、PIN、保存、直接另存为和关闭的短操作条；完整工具条模式沿用相同命令、属性和撤销历史。

圆盘继承已确认的 v10：216px 外径、4px 轨道、无中心环，44px 工具块、24px 图标、30px 名称胶囊与 14px 字。方向固定为从上起顺时针的八方位，可放零至八项且空方向不抢邻项；默认箭头／区域／画笔／文字／序号分别在上／右／右下／左下／左。标注库五组及区域、画笔二级模式保留，操作库为复制／贴图／贴图并复制／保存／另存为／关闭截图。设置用208px八槽示意，顶行标注／操作tabs和撤销／默认文字动作，图标短名胶囊带已放小勾，空槽灰加号；只在已放项选中时显示轻量移除，无重复标题计数或底部名称。6px拖动、点击／键盘等价、松手保存及单步撤销共用实际布局权威。根部渐隐、激活方向轨道染色和局部渐变沿原型材质，不重新建立另一套色彩。240ms 顺时针入场、110ms 退出，减少动态为 65ms 同时淡变，操作不等动画。源值见 [radial.rs](src/capture_editor/radial.rs)。

圆盘仅在截图编辑时由局部 Ctrl+Tab 主动呼出；不自动弹出，不提供点击呼出按钮。快划按原始鼠标锚点判断，普通命中连续覆盖图标、间隙和名称。屏边布局、右键和 Esc 逐层返回、选定后 P 就近调参都由同一状态处理，文字表单与 IME 优先。PIN 继续保留原图和对象，移动及显示缩放不重采样唯一原图；PIN 使用可发现的就近编辑控件，不把同一圆盘扩为贴图的硬前提。

录制范围和系统声音在录前明确选择，录前在工具内选择声音、指针、点击、倒计时、帧率和画质，录制中使用可拖的短控制条、真实暂停／继续并保留快捷停止。控制条默认不入成片，录制暂停和播放暂停区分。停止直接进入轻量原生预览，时间位置、手动入点、出点与保留全段均作用于同一来源。MP4 与 GIF 格式选择保持可见，GIF 显示无声音与少量尺寸、帧率选择。声音、鼠标和点击的录后选择基于实际独立采集数据，未采集或已烘焙的来源不提供假移除；不加入默认导出格式、麦克风或自动剪头尾。普通操作复用系统 UI 字体、Palette 与 NeutralMaterial；导出中、取消和失败在原窗口就近反馈，不用假百分比或自动裁剪建议。源实现见 [recording_window.rs](src/recording_window.rs)。

上述为已确认方向与源码配置；真实采集像素、权限、系统声音、原生输入和本人 UX 按各自平台的实际证据记录。

### 队列

标题只显示“队列”。右上用独立中性浅底信息胶囊表达下载图标与进行中数量、时钟图标与等待数量；仅显示非零项，两者都为零时隐藏。胶囊不是按钮，悬停解释各项含义，不添加光晕。胶囊高 22px、横向内边距 6px、组间距 8px，图标 12px，数字使用 queue 字级。

保留两行共用布局：内容宽 180px，任务行高 56px；第二行由 122px 进度轨道、4px 间隔和右对齐的 54px 状态槽组成。轨道高 3px，状态槽高 14px。悬停操作说明复用第二行状态槽，不能挤动进度轨道；长标题沿用现有延迟浏览行为。

原生明确所请求格式不可用时，复用现有失败圆环及操作，主环下方和队列短文案显示“画质不可用”／“No format”；原因和更换画质后重新提交的建议放在复制诊断，不增加原因悬停、键盘聚焦说明或新圆环状态。

无可见任务时不进入队列，清除最后一个可见任务后关闭队列。不保留独立空队列页面或 Gallery 的 queue.empty 场景；这不删除后端历史记录。

## Elevation & Depth

默认通过表面、浅底色与边界表达层次。通用 icon_hover 只改变底色；GPUI Base 的全局 shadow 保持为空。

**The One Halo Rule.** 只有下载状态环下方的操作按钮保留光晕，包括下载中取消和失败后复制。例外由 state_action_shadow 显式添加：纵向偏移 2.4px，模糊 4.8px，扩散 0，角色色透明度 0.3；取消使用红色，复制使用中性色。

设置、队列、托盘、Full 左下信息入口、Full 内部浮窗、菜单关闭及退出异常操作都只用中性底色反馈，不添加按钮阴影或光晕；Full info 常态不画底色。窗口和菜单容器的结构性阴影、状态环自身发光不属于按钮光晕，不随此规则删除。设置文字菜单容器使用黑色透明度浅色 0.10／深色 0.26、偏移 0/5px、模糊 14px、扩散 -4px；托盘容器保留浅色 0.10／深色 0.20、偏移 0/1px、模糊 8px。

## Shapes

**The Container Shape Rule.** Full 本体上的小图标按所属圆形区域反馈，info 常态纯图标；Full 内部浮窗、设置页、托盘弹窗中的普通图标按钮使用圆角矩形。不能因为浮窗在 Full 内部就把它的按钮也做成圆形。

通用 Kit 标准控件保留 control 圆角，小型浮窗图标按钮保留 icon 圆角；本轮设置字段与文字动作使用 field、文字菜单使用 menu／menu-item、主题卡与内图分别使用 theme-card／theme-preview。设置普通图标按钮为8px圆角。Full 菜单与退出异常的右上关闭仍是共用的圆形关闭控件。相同用途、相同密度统一尺寸；不同容器与密度不机械共用一个按钮大小。

**The Hit Target Rule.** 点击范围与可见底色分开。Full 右上关闭点击范围 28px，队列 X 点击范围 24px；二者可见圆底均为 18px，图标不随点击范围缩放。保留键盘焦点以及可见底色外、点击范围内的悬停和按压反馈。

## Components

### 组件更新提醒

更新与维护的可见组件列表只有浏览器扩展、yt-dlp和gallery-dl，内部Python／Deno／FFmpeg／aria2的版本及故障留诊断。38px行节奏、12px普通版本右对齐、相同行内操作列及32px中性图标保留；标题行右侧检查更新，两下载器独立等待／失败／冷却，可更新与更多菜单恢复推荐沿原owner。扩展最右只有配置扳手；原生弹窗给出真实路径和四步1–4指针教程，支持重播、手动接管、关闭与减少动态，离开即停，演示终点不表示安装或握手完成。未知版本留空，不增加连接标签或常驻重载说明。导航未读橙点和仍待处理行点保持原语义与6px尺寸，必要恢复／错误不被精简抹去，Full待处理入口仍复用原状态。底部关于小标题、名称版本紧贴、应用更新最右，项目及许可用普通正文和右侧图标，内部不加分隔。

### 浏览器会话与配置扩展

页面胶囊固定于播放器右上角，top/right各10px；收起32×32px、品牌及操作图标16px，展开156px并保持右侧下载命中位置。闲置整体不透明度60%，hover/focus恢复100%，沿用原背景和向左展开。仅胶囊实际显示期间隐藏绑定播放器内已核实的确切反馈按钮；Peek、离屏、关闭或解绑恢复，不匹配则不动，不做避让、拖拽或位置记忆。当前真实DOM仅确认Bilibili `.bpx-player-top-issue`；YouTube样本未确认目标，保持原样。

Popup工具开关中文名为“切片/下载 工具条”，英文为“Clip/download toolbar”；右侧复用14px info图标、24px命中与原popover，按需显示“在支持的视频页面显示下载与切片入口。”／“Show download and clip actions on supported video pages.”，Tab及Enter/Space打开、Esc关闭；不增加常驻说明或设置。名称允许自然换行，开关不压缩。

小红书单视频笔记复用同一胶囊和Peek，站点访问按需申请，不增加必需安装权限或自动Cookie授权。只在当前笔记ID、视频类型、单播放器与时长对应时显示；图文、歧义或关闭帖子撤下。Peek按视频固有比例复用原XGPlayer节点，仅浮窗内隐藏已核实的controls/start/replay/loading层，保留错误层；退出恢复原节点、样式和控制层，换笔记重置选区及精确模式。

切片 Peek 底栏右侧保留「Ameow 纯色图标 下载」胶囊按钮，高32px、图标16px、间距6px、横向内边距12px；左邻为固定64×32px、与下载共用胶囊外轮廓的「精确」勾选按钮，默认关闭，中性文字/透明底，开启后实心勾选与轻微选中底色，不改变布局。hover、选中和键盘focus保持同一胶囊外轮廓；精确用轻底表达模式，下载用高对比实心表达主操作，不共用外框或增加分隔线。hover和键盘focus明确点击后开启/关闭精确，并说明快速模式边界可能略偏移、精确模式重新编码可能更慢。Tab聚焦、Space切换；同作品关开保留、清标记保留、换视频/分P重置，提交等待禁用，失败保留选择。下载保留等待/受理与禁用态辨识；右下不另设关闭按钮，点击浮窗外或按Esc回到原播放器，保留胶囊、同作品草稿及页面工具偏好。

Peek不设时间编辑按钮或输入区；保留Marker、I/O、标记拖动及方向键调整。F与聚焦按钮共用状态：单点聚焦附近、有效范围聚焦选区、再按返回完整时间轴，无标记禁用。播放头恢复为中性色顶部小三角和向下的22px细线，无独立抓手、悬停底或命中区。时间刻度区支持单击定位及按住连续拖动，与播放进度共用当前完整/聚焦视窗映射；标记端点与选区平移保持独立命中，不改选区。左下键盘图标按需打开快捷键帮助，中英文字、Tab/Space与关闭按钮可用；Esc先关帮助并返回按钮焦点，再关浮窗。按钮tooltip只说明动作，锚于按钮上方6px，不额外抬入视频；不加常驻快捷键栏、连续缩放或磁吸。320px窄窗下左侧图标命中28px，精确和下载保持32px高并采用紧凑间距。进度控件的键盘焦点仅突出播放头，不给整条输入命中区画框；页面胶囊以当前按钮内侧的细中性色描边表示键盘焦点，不同时描边整个胶囊。

设置默认只以实际授权站点的品牌圆形徽章和站名为主体，不在下方常驻共享详情、状态文字行、浏览器来源、快照时间或技术说明。站名与主圆形品牌图标居中，角标和菜单不参与主图标/标签布局；短名、长省略名、中英文和各品牌均保持同一中心。未知站点使用合理短标签或省略，完整值由整徽章提示和按需诊断取得。状态角标具有实心主题底色、必要描边与留白，和品牌图形、选择环各自分层；鼠标悬浮和键盘焦点获得相同的简短状态说明，失败不表示授权被移除。徽章hover/按下/焦点/选中的实际背景绘制与裁剪均为主题圆角矩形，移除和诊断保持按需可发现。

“配置扩展 / Set up extension”点击后立即执行既有本机配置，直接呈现真实扩展路径/复制及下方独立中性底色的“操作演示 / Demo”。不再提供中间配置确认页、步数页码、Edge/Chrome选择或常驻播放/暂停按钮。普通动态模式进入即有动作、约5秒通用四步循环，末尾停顿短且步骤可读；可见窗口失去输入焦点仍继续播放，只有隐藏/最小化、离开演示可视区或减少动态时暂停，不强制聚焦。减少动态显示完整静态步骤，恢复可见不补算隐藏时间。Gallery只保留一个可见配置/演示入口，旧内部alias不在列表重复。2026-11-24：设置的正常内部读取、配置和保存不插入过程提示；原控件禁用与真实确认值继续生效，错误、权限和主动更新进度保留。配置子页标题只保留左侧返回，Escape恢复入口焦点，真正窗口X保留；路径行固定56px，未知为中性占位，本次成功后才可复制，长路径单行省略并提供全文提示。路径复制与站点诊断报告复制统一使用32px透明底图标，成功原位变勾，失败保留详情与重试；站点报告复制紧邻报告右上方。失败在原行显示摘要、可点击且键盘可达的详情及重试，不挤动操作演示。

设置的Cookie数、分区术语、时间、来源安装ID等放在按需折叠的诊断文本框；Popup只提供诊断行与复制图标，不展示日志。两者只使用既有安全投影，不含Cookie值、凭据、账号或私密URL。Popup以当前网页站点、单个授权/同步动作和按需恢复为主，必要站点及子域范围由当前站点和授权控件提示表达。上述2026-11-21本人手动Gallery反馈取代旧connect-v8的常驻共享详情、两步配置及演示观看控制，不从历史截图恢复。具体原生值见[settings_browser_sessions.rs](src/settings_browser_sessions.rs)。

页面工具在新安装取得正常浏览器页面访问后，于www.youtube.com及www.bilibili.com合格点播播放器就绪时默认可见，不要求先打开Popup。Popup只保留一个简洁页面工具开关，主动关闭按站点记忆，刷新/重启/正常升级不强开；临时缺权与关闭偏好分开。开关不自动授权或同步Cookie，关闭工具不撤销登录态，撤销登录态不误停仍启用工具。仅两个支持源增加正常安装期访问，不扩全站点、不另做授权向导。独立预览呈现真实默认和主动关闭，合成样例不充当安装验收。

Popup采用2026-11-22用户验收的紧凑界面：宽240px、内边距12px，普通场景内容高约217px。按当前站点→页面工具→登录态同步→诊断复制排列。系统sans正文13px、品牌13px/600、站点15px/600，普通行标签13px/400、行高36px。登录态只保留一个88×32px主按钮：未授权点击授权，已授权显示已授权，hover或键盘焦点显示同步，点击直接同步；真实处理中禁用，成功只在原按钮短暂反馈。移除授权放站点菜单，不常驻来源浏览器说明。诊断只保留名称与有可访问名称的复制图标，不展开日志。已知失败通过可点击且键盘可达的小提示提供安全原因和恢复方向，不把失败当作失去授权。右上角读取期间显示连接中，收敛后用就绪/未连接/未知短标签及6px语义色圆点，完整可访问名称继续标识扩展连接，不表示桌面在线。长域默认省略，鼠标title及不改变布局的键盘全文提示可读，不因失焦移动按钮或吞首点；内部页面直接显示请在网站打开。图标14px、复制命中32px，开关轨道36×20px、命中36×32px；普通ON往返不追加说明。2026-11-24起首开先显示中性结构与读取中状态，页面工具和登录态各自收敛，未确认前不显示授权、OFF或就绪；查询5秒内收敛或提供独立重试，迟到响应不覆盖新结果；授权记录变化后重新读取真实状态，持续未完成也提供恢复入口。初始开关赋值不播放过渡，不缓存旧成功冒充本次连接。浅深对比度覆盖hover状态，普通复制/重试使用中性色，局部授权动作和开启旋钮继续复用popup-action及其前景。

### 按钮与复制反馈

**The Contextual Icon Rule.** 设置中的检查更新、配置扩展、复制、打开链接及下载/重启更新等明确动作使用熟悉的图标，保留动作提示、可访问名称和键盘操作。菜单选项、恢复推荐版本、错误重试及“更改目录”等需要说明意图的操作保留短文字；图标化以动作是否容易辨识为依据。

- 标准按钮高 32px、横向内边距 12px、使用 control 圆角和 body 字级；通用图标为 16px。设置图标按钮为 32px、默认透明底，悬停显示中性浅底，保留按下与键盘焦点反馈；小型浮窗图标按钮为 24px。
- Full 左下信息入口常态纯图标，保留原图标与24×24命中区；hover／press使用轻中性反馈，键盘focus保留。退出异常入口沿自身容器语义，信息浮窗使用统一菜单控件。
- 复制真实成功后在原位切换 check，约 2000ms 后恢复；重复成功重置反馈时间。失败保留可解释原因与恢复入口，不能显示成功勾。Gallery 可以演示反馈，但不写入真实剪贴板。

### Tooltip

**The Anchored Tooltip Rule.** 以控件真实 bounds 为锚，优先在上方、间隔 6px；空间不足时翻转并约束在窗口内，避开指针。复用 [ui_tooltip.rs](src/ui_tooltip.rs)，不能回到跟随鼠标的位置算法。

删除与完整可见文字重复的 tooltip。保留图标名称、错误原因和截断全文；明显的关闭通常不需要 tooltip，但必须保留可访问名称。点击、键盘操作、离开窗口或触发控件消失时清除等待中及已显示的提示，不抢焦点或吞掉操作。

### 提示、诊断与路径框

Full 及其内部菜单不显示底部临时状态小字或 toast，包括“保存失败”。反馈通过原位图标、就近提示或相关入口内的详情表达。普通错误说明可使用浅背景与图标的提示条，并与内容区对齐；提示条采用 notice-inline，图标 14px、间距 8px，错误背景用 red 的浅色 0.07／深色 0.12 透明度，普通背景用 badge 的 0.55 透明度。

Full 目录反馈复用原状态槽的中心构图、50px 图形载体与下方 96×16px、8px 字级的信息胶囊。合法单文件夹悬浮为浅灰文件夹与柔和图标光晕、无圆环，胶囊“松开设为目录”／“Drop to set folder”；表面使用 neutral/badge 轻量高亮。仅该次 SettingsSaved 后呈现绿色文件夹、成功环与光晕，胶囊“目录已更新”／“Folder updated”。主体不换成下载完成勾形或百分比；图标与环仍用既有 4px 模糊、0.3 光晕透明度。

目录事件交 [model.rs](src/model.rs) 的表现层时钟、唤醒和自动收起仲裁。悬浮复用 180ms 进入／110ms 退出，快速反向从当前透明度接续；退出不进入成功停留。ACK 成功复用 [indicator.rs](src/indicator.rs) 的 220ms 补环、110ms 转成功色、标签与图形收尾，按既有 Success retention 保留 1500ms（替代目录旧版独立 2000ms），随后以 180ms 纯淡出撤下（无位移或缩放）；若指针在外且无其他 owner，再经原 80ms 离开宽限收起。Reduced Motion 直接显示终态，仍遵守生产停留，到期直接撤下。新业务阶段、主动隐藏／Compact 清理旧目录表现，后台同阶段进度不重播反馈；不修改下载业务状态、全局成功停留时长、spring 或原生几何，不添加独立计时器／全局交互锁。

Gallery 的 full.success／full.directory-saved 共用真实绘制与生命周期：关闭动态（Reduced）稳定看终态，打开动态播放实际入场、成功停留、180ms 纯淡出及自动收起，再次选择可重播；full.directory-hover 保留原悬浮生命周期。可切主题与语言，不读候选目录、不写设置或触发生产动作。

组件与诊断页在列表下设置独立诊断区，标题右侧提供唯一的整区复制，归集当前状态、失败原因与恢复方式。正常状态不留下空卡片；局部对象的复制必须让对象清晰可辨，不能重复设置含义不明的诊断复制入口。

路径框最小高 44px，使用 input-path 的内边距和圆角、badge 的 0.55 透明度，正文用 12px 等宽字体，32px 复制按钮嵌入框内。第三方许可正文滚动与滚动条保持同步，复制可嵌入文本框。

### 截图圆盘与共同采集

v34 设置圆盘使用208px示意，运行圆盘保持原216px中性材质。八槽从北开始按45度顺时针固定为N／NE／E／SE／S／SW／W／NW，移除后保留空位；默认北箭头、东区域、东南画笔、西南文字、西序号。十一项库分标注与操作，以图标加短名胶囊呈现，已放项有轻量勾，空槽为灰加号。顶行保留两类切换、文字撤销与默认；仅选中已放项时提供移除，不加标题计数或底部重复名称。设置与实际绘制、命中、越圈手势及1–8局部键共用RadialLayout。拖动6px后进入拖放，松手成功保存才发布；空白、Esc或失焦取消，保存失败保留确认值。

截图与录屏共用采集启停和模式入口。截图指针、定位辅助及帮助留在选区工具内，标注属性作为下次默认值自动保存，不改已有对象；另存为保持直接工具条动作。原图像素保持不变。新配置和缺字段时默认关闭包含指针，已保存的开关继续生效。开启后按真实指针快照合成，放大镜读取冻结像素。模式切换保留未处理截图文档，拒绝切换不隐藏或丢失内容。

选区像素镜使用182×218px中性面板，15列×9行、10px单元格显示冻结原图，细网格上以选择蓝高亮中心行列，黑白双轮廓标定未染色的中心像素。下方依次为坐标、12px色样与色值、Shift切换HEX／RGB、C复制颜色、P切换全局／相对坐标三行提示；12px文字、18px行高，面板距指针22px，右侧／下方空间不足时分别翻到左侧／上方，并约束在当前窗口。相对坐标在未确定选区时以当前显示器图像原点、确定后以选区左上角为原点。仅选择模式提供像素镜键位，文字／IME、工具、对象属性、参数层和圆盘保持各自输入优先级；Ctrl／Cmd+C仍复制截图。辅助显隐沿工具内F及已保存偏好，不添加设置页。

选区角标只显示真实目标的宽×高，坐标与色值留在像素镜。Windows 在已有冻结窗口内优先扫描光标下的分支，细选区可在整窗扫描结束前出现。Windows 从查询起点的最前窗口补充可见的跨进程原生子窗，交付前复核边界和遮挡。冻结候选随当前指针即时更新命中，选框显示采用150ms三次缓出，快速切换从当前呈现矩形接续；Reduced直接终态，静止后不请求动画帧。按下时以真实候选确认，不等待显示过渡；手工选区或拖动期间不接受迟到候选。已确定选区外的按下锁定超出的边。单轴调整一条边，角外调整相邻两边，允许越过旧边界向内拖动，相对边固定，最小一像素；控制点、移动、工具和文字沿原优先级。一次手势归为一次撤销，已有标注保留原图像坐标。实际来源为src/capture_editor.rs与src/capture_editor/selection.rs；隐藏合成图fixture不代表物理输入、双平台或本人UX通过。

尺寸角标与区域输出共用源图像整数边界：先裁到源范围，再向下取整左／上、向上取整右／下，以边界之差计算宽高，与截图导出一致；屏幕区域输出再加桌面原点，保留负坐标显示器。

像素网格按冻结源中心像素的亮度选色，亮源使用25%黑线、暗源使用35%白线，独立于面板明暗主题；中心像素仍使用黑白双轮廓。

Windows 普通截图先冻结画面，再收起宿主。原画面可包含主窗口及外置工具栏，便签隐藏偏好及旧覆盖窗显隐结算继续生效。Windows 截图及录屏区域选区采用隐藏创建、真实显示器物理边界摆位的原生 popup/tool-window。完整首场景共享一次准备的冻结显示图；窗口先在 DWM cloak 下合成，再解除遮蔽，覆盖窗不使用系统开窗过渡，不通过 GPUI activate 重放隐藏 placement 或模拟 Alt。区域选择期间边缘属于选区输入；转为 PIN 后归还正常窗口样式、边缘缩放及过渡。候选150ms动效与覆盖窗呈现相互独立，Mac 窗口行为不据 Windows 检查推断。

录前在工具内选择范围、系统声、鼠标、点击、倒计时、帧率和画质。录制暂停与继续冻结媒体时钟，播放暂停属于录后预览。录后只对真实采集的声音、指针与点击提供输出选择，MP4与GIF使用相同来源和手动选段；原生无指针底图和单独事件轨道支持后期组合，不把已烘焙鼠标描述为可移除。预览关闭释放派生缓存并保留唯一素材。采集隐藏由实际截图／准备／录制owner共同计算，不随某个窗口收起或单一owner释放而提前恢复便签。

维护页只列扩展、yt-dlp和gallery-dl三项。扩展行最右为扳手，弹窗呈现真实目录、四步帮助及对应指针，支持重播、手动接管、关闭与减少动态；演示终点不表达安装完成。内部组件版本与故障继续留在诊断。实现来源为src/settings_radial.rs、src/capture_editor/layout.rs、src/capture_host.rs、src/recording_window.rs和src/settings_maintenance.rs。

### Full 信息浮窗与更新

关于页应用更新仅保留“自动更新”和“更新提醒”两个策略开关，均默认开启；检查更新图标始终可见，处理中禁用。自动更新标题旁 info 按开关显示用户确认的两句说明；两个开关的 info 默认透明底，悬停显示中性浅底，按下和键盘焦点反馈保留。Full 仅由提醒开关控制应用更新分类，组件故障及扩展提醒独立；现有浮窗整行直接执行下载、重启或重试，悬停不启动业务。下载、验证、已安排等待和切换阶段显示真实状态并禁用重复操作，详情复用锚定提示与必要进度，不增加新框架或常驻底部说明。

只有应用更新需要提示时仅显示更新信息；组件确在下载、安装修复或异常时才同时显示组件信息。更新图标、版本、动作合成一个默认中性的整行按钮，交互底色覆盖整行。准备失败的复制图标为 16px，置于标题行右侧，保留正常按钮尺寸与圆角矩形底，不再缩成夹在标题后的微小图标。

扩展确需重载时，Full 左下复用组件异常入口的红色圆环叹号，常态纯图标，保留24px命中及中性hover／press／focus；重载文字仅置于对应浮窗条目，点击仍定位组件首行。该图形只表达待处理提醒，不将扩展状态写成组件故障或 App 更新冲突；组件与应用更新条目保留各自真实状态。

**The Quiet Startup Rule.** 命中缓存后的正常启动自检静默进行，Full 左下不显示组件提示，也不闪“组件已就绪”。实际下载、安装修复及异常保留进度与恢复入口；仅依据本次准备过程决定提示，过去下载或失败的历史不能让新一次正常自检亮起。后台完整性校验与本地版本检测继续执行。

有任务执行时保持常规更新状态；点击更新后由业务层安排任务结束再更新，并提供就近解释，不增设常驻等待状态或二次确认。简化展示不能绕过更新安全门槛。下载器更新入口沿“组件更新提醒”约定，Full 浮窗不重复提供可选组件升级。

### 导航、菜单与托盘

设置导航采用 nav-settings，图标 14px、图文间距 8px；选中与悬停使用局部底色。下拉入口重复点击应收起／展开，组件更多菜单遵守相同行为；退出动画期间控件不能继续操作。

Full 右键菜单在两端继续使用 GPUI 自绘，保留画质三段、规格悬停入口与右上关闭。退出单独分组，默认中性，悬停再强调。Windows 托盘顶部状态优先图标与数量，异常使用图标与短标签；“更新已就绪”与“重启并更新”合为一个图标操作，悬停说明版本与含义。

macOS 只有菜单栏（系统托盘）使用 AppKit 原生菜单，字体、间距、选中、禁用、明暗和键盘行为由系统管理，不显示应用状态摘要，保留打开、设置、退出和按既有条件出现的更新动作。Full 右键沿用上述自绘样式、画质分段与规格提示、设置、隐藏、退出及原关闭/菜单锁交互；画质只反映已确认值，保存未完成时禁用画质选择。两个设置入口均交现有业务 owner，由主线程激活应用并显示所属窗口，原生关闭后可再次打开；沿用已确认的 template 菜单栏图标。

### 退出异常

普通退出静默安全停止，不闪现确认或退出中提示。只有真实清理异常才呈现恢复界面；具体异常判定、可重试性和退出权威仍由业务 owner 管理。

异常状态使用整个 Full 作为背景，不另画内部卡片底框：左下信息、右上收起、中央状态图形与短标签、下方可用的重试操作，详细原因按需查看。收起、Esc 或查看详情不撤销退出意图；不能强退、无效重试或以简洁为由隐藏真实故障。

### 动效

普通 UI 动效由 [ui_motion.rs](src/ui_motion.rs) 原生适配 motion-primitives 的 Animated Background、Transition Panel、Morphing Popover 行为，用于菜单、选中态、选项卡、开关、托盘和 Full 信息浮窗。它不是 React 运行时依赖，也不要求删除 GPUI Kit 的控件与渲染基础。

通用反馈 150ms、进入 180ms、退出 110ms；下载成功及目录保存成功保留约 1500ms 后使用 180ms 纯淡出，再按原 owner 收起窗口；Reduced 保留停留、到期直接撤下，新任务或提示不等待退场。标量缓动为 1−(1−t)³，快速反向从当前可见值继续，不重播或越界。减少动态时按该组件规则呈现正确终态；休止时不持续请求动画帧。

Full 菜单进入 160ms／退出 100ms，info 浮窗进入 170ms／退出 100ms，画质共享中性底片 170ms 从当前值改目标，Full 外框不整体缩放。工具条fresh入场按本帧presented surface达到Geometry::at(0.92)的188.8px、实际HWND和GPUI均已留足原有右侧122px空间再启动。2026-12-08用户四张连续参考覆盖旧12px小幅滑动：整组从工具栏显示区上边界外进入，保留各项最终位置和顺序；使用现有16px顶部绘制余量作为固定裁切边界，行程由首屏可见列表与46px阴影carrier推导，五项为Y:-195→0。每项360ms，相邻40ms，由较低落位先启动以避免长行程相互穿越，首屏五项约520ms完成，隐藏下项不延迟首屏。位移使用三次缓出1−(1−t)³，起步快、末尾缓下且无回弹。普通入场在各自起点后保持完整实体感，不插值alpha、不用淡入模拟边界露出；2026-12-08本人已认可整体运动，随后要求顶部柔边：固定Y=-16至-4采用12px空间alpha渐变，顶边透明、向下完整显现；圆底、图标、阴影及名称共用，像素入口mask与滚动mask取min而非叠乘，不加底色遮挡桌面、不恢复整钮时间淡入，落定首钮46pxcarrier顶部-3不受影响。像素carrier、名称与命中仍按固定显示边界裁切，尚未开始或完全裁掉的项不可操作。退出、滚动遮罩和disabled等alpha保留；中断退出后的半透明项重入从当前alpha和真实Y连续恢复，退出100ms仍接既有+4px终点。只在Full展开触发，仍可见旧工具不重等阈值；滚动不重播，交互不等整段结束。静态定位、通用Scalar及Full/Compact/磁吸不改，PR157整体运动已获本人认可，本轮顶部柔边待本人体验。短中文名称含汉字且不超过四个 grapheme 时，每字 180ms、相邻 25ms、2px 轻移；其他名称整词 130ms。低模糊由主体和四份低透明同形文字在 1.4px 内有限叠绘并收敛为单条清晰文字，完整父按钮可访问名称不拆碎。快速换词取消旧目标，同词重入接当前态。Reduced工具条进入70ms同时淡入，Full直接收起时工具和名称同步隐藏，避免在Compact位置闪现；名称其余65ms淡变，无位移、模糊或错峰，info 使用65ms淡变；其余反馈保留原组件语义。

**The Signature Motion Rule.** 磁吸、Compact／Full 形变与状态环由各自 owner 管理。展开不重新加入弹性；Full→Compact 保留按实际窗口尺寸调过、已验收的克制弹性；保留单层 6px 磁吸和无边缘 glow。普通 UI 调整不能顺带重调这些手感或照搬网页弹簧参数。

Full 状态环从上一帧实际绘制的角度、弧长与颜色接续，包含未知进度圆弧。真实阶段与已知/未知比例切换复用 180ms 三次 ease-out，成功收环仍为 220ms；快速反向从当前帧继续，减少动态直接终态、静止后不额外唤醒。文字、数值可用性与业务阶段即时切换，不为平滑补满旧进度、延迟编码或延长其活动。

Compact Mascot 沿用 Figma 的 Light 黑猫、Night 白猫与 A 窗沿。现有耳动与偏头沿用本轮已接受的低频参数：主耳约 8° 转动、另一耳约 2.6° 轻跟并错开 110ms；观察眼先动，头轻倾约 4.3° 并短停回正。眨眼与观察/耳动错开，爪与沿口稳定，正常 60px 下保持动作可辨且安静。Full→Compact先完成窗口主要收起，末段台面初露、两爪先伸出抓牢，短暂承重发力后才把头拉上来，再轻巧落定接既有idle。爪在台面仍上浮时抓住，拉头时保持沿口接触；可见爪先于头，不恢复466编排。f520动作双端验收，Mac c1启动窗口稳定/内部入场已获用户确认。普通新实例初始Compact复用同一动作，从首次可见隐藏状态计时，不闪静态猫、不加窗口收起变形；同实例唤起/设置刷新/恢复不重播。Windows首个有效原生Rect实际apply/show完成前不采信隐藏临时几何的hover；完成后真实命中立即正常，不调弹性或固定延时。Full同帧全隐藏并清角色进度/唤醒，再收起原末段新入场；隐藏暂停、Reduced正确终态，交互不等待。正式行为见compact-mascot-reveal；Windows首显修复手感待人工确认。

### Native Notes

v34 便签设置集中阅读、半透明材质、按内容调高度和采集隐藏等长期偏好；半透明与采集隐藏默认开启，按内容调高度默认关闭，默认保留手动清理最近删除。默认固定尺寸沿现有400×440入口；自适应开启后按真实正文布局在最小高度与屏幕工作区内调整，保留原生边缘调整能力。排序在便签列表，富格式／纯文本粘贴在工具菜单与快捷操作；全量携附件备份恢复使用原保存结算与副本，不在设置开放独立数据目录。

Notes 使用同一张轻中性 Rust/GPUI 面板绘制窗口与顶栏，不叠系统装饰标题栏。初始客户区400×440、最小320×280，可调整边缘并记忆位置尺寸。顶栏40px，左侧依次为动作查询、笔记搜索、新建，中间短标题以窗口为基准居中并省略长文，右侧仅隐藏X；仅中间标题及其空白声明原生WindowControlArea::Drag，Windows由平台命中HTCAPTION、Mac保留其原生移动调用；按钮和正文不参与拖移。Windows隐藏位于右上，Mac保留透明可调整窗口并隐藏原生标题与交通灯；圆角和系统阴影沿平台窗口能力。自绘X沿现有保存和隐藏流程，不退出宿主。普通打开路径与fixture使用同一窗口配置。

正文默认15px／1.5倍行距，字号可选13／15／17／19，阅读字体为系统／等宽／衬线，行距为紧凑1.3／标准1.5／宽松1.8倍；水平20px／垂直16px内距保留。段落统一8px块间距，不叠加阅读组件段后间距；标题20px（较低级17px）／26px，上下8px／4px。待办20px命中。材质复用NeutralMaterial，文字复用DESKTOP_FONT与Palette，控件6px圆角、28px命中／15px字形。底部固定34px，初始只显示T式排版图标；展开后显示标题、粗斜体、链接、图片和列表／待办，T切换入口始终固定在右侧，可再点击收回，工具串内不放关闭X，不叠加第二层底栏。正文视口与滚动不因展开改变，选中态来自真实Snapshot，格式共用原选区与history。隐藏保留同一窗口的排版条选择，新窗口／重启默认收起；不增加设置。

笔记搜索、最近删除和动作查询共用正文上方居中浮层，背景适度弱化，正文与位置保留。宽为窗口减32px、上限480px，高按结果并限制为320px或窗口减64px；查询输入在顶，结果内部滚动，底部28px键盘提示。动作32px行、笔记54px两行，显示标题、正文片段与当前篇／修改时间；查询无结果明确说明。上下键选择、Enter打开或执行、Esc及遮罩首点击返回编辑，不穿透修改正文。搜索切篇等待原篇与附件保存，失败保持原篇并就近重试。动作只过滤已有命令，Ctrl/Cmd+K仍是链接；无额外动作面板快捷键。排版条的标题／列表子菜单在底部入口附近以180px宽、30px行呈现，保留正文与反向选区。

连续编辑以原文档选区和逐篇会话为准。临时层打开、执行与取消分别维护键盘焦点和选区，不能用聚焦代替恢复原目标；图片导入继续绑定原篇书签。Markdown 快捷输入转换成真实标题、文字标记、列表和链接，与排版条及动作共享历史；紧接退格可恢复触发原文。斜杠格式菜单靠近插入点并在窗口内避让，宽上限264px、高上限188px、30px行与4px内距，保留顶栏／底栏外4px间隔；上下空间不足时选较大一侧缩高并内部滚动，不盖住光标行，过滤文字仍属于正文。确认只替换本次触发片段，Esc取消保留原文。路径和URL中的斜杠不误开，输入法组合优先于规则和菜单。动作按文字、图片和当前笔记给出准确目标与可用状态，查询取消不产生文档修改。查询高度计入实际30px分组标题，最近删除每篇另含24px永久删除行；结果少时完整显示，超出窗口上限则内部滚动。

反馈复用Motion及锚定tooltip。按钮hover120ms／退出90ms，排版条和查询进入160ms／退出100ms，子菜单140ms／90ms，位移不超过4px；快速反转从当前值继续，状态即时生效，减少动态直接终态。固定命中区不随动画变化，静止不请求额外帧，隐藏清除提示、动效和焦点。文档或查询框组合未决时保留输入归属，排版与退层不能把查询文字写入正文；保存／退出锁保留原优先级。错误就近重试，不显示revision、健康保存状态或常驻成功栏。

实际来源为src/notes_window.rs、src/notes_chrome.rs、src/notes_editor.rs、src/notes_native.rs、src/notes/model.rs与src/tokens.rs。Windows本轮有完整owned原生窗口、矩形／style、GPUI派发、真实写失败与连续时序帧证据；客户区raster只补布局，不替代系统装饰证明。Mac本轮未编译／运行，旧Mac图文证据保持原提交身份。真实IME／候选、系统拖移、焦点与本人UX仍按对应平台实测，不从隐藏窗口推断通过。

## Do's and Don'ts

### Do:

- **Do** 先辨明按钮所属容器，再复用对应形状、密度与反馈；用现有 SVG 和主题角色。
- **Do** 把反馈放在操作附近；错误信息交代原因与恢复路径，图标动作保留可访问名称与键盘访问。
- **Do** 维护受影响的 Gallery 场景，集中到修改完成后验证；尽量不占用用户的鼠标与前台，需要主观点击或手感验收时交给用户。
- **Do** 区分代码配置、工程／原生检查和用户验收。复用未受影响的既有证据，历史报告保留当时结论；本文件和 sidecar 同步维护。

### Don't:

- **Don't** 把所有选中态加光晕，把普通复制或重试染红，或把 Full 内部浮窗的按钮改成圆形。
- **Don't** 让点击范围决定可见圆底大小，把辅助数量挤进队列标题，或让悬停说明挤动轨道。
- **Don't** 恢复底部临时小字、重复说明、含义不明的复制入口、常驻等待更新状态或空队列页面。
- **Don't** 让 tooltip 被鼠标挡住，把读取失败显示成读取中，或用动画掩盖错误和业务安全门槛。
- **Don't** 把文档示意、构建成功或其他平台的配置当作原生视觉通过；Windows 与 macOS 的验证分别按实际受测系统和工作流理解，见 [CONTRIBUTING](CONTRIBUTING.md)。

设计沿革可从本文件的 Git 历史与对应 PR 查询。历史报告只说明当时的候选与环境；队列关闭圆底的后续验收已通过，但旧报告中前台／光标未变化的两项环境检查未通过、原因未确认，不归为全项通过。

[.impeccable/design.json](.impeccable/design.json) 提供格式扩展与组件示意，HTML／CSS 仅用于文档预览，不是产品实现或 GPUI 原生验证证据。颜色梯度若用于文档面板辅助预览，不增加产品可用色。
