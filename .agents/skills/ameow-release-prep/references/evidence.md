# 只读入口的证据

从仓库根目录运行，使用已有的 Python 3.11+ 和 Git。先核实际版本，系统默认版本过旧时改用已确认的解释器，不自行安装。默认源码阶段核对远端 main、版本和功能证据，无需资产或发行 CI。JSON 输出可重定向至独立交接目录。

~~~powershell
python .agents/skills/ameow-release-prep/scripts/check_release_readiness.py --phase source --version <版本> --commit <远端main完整commit> --evidence <功能证据.json>
~~~

实际安装、打包或发行时，把 `--phase source` 换成 `--phase release --assets <ASSETS.json>`。使用已有 gh 登录只读查询 CI，无法访问时待补证。入口不构建、推送、签名、打 Tag、上传或驱动桌面。退出码 0 表示该阶段证据齐全，1 表示失败，2 表示待补证或人工处理，均不授予发布权限。同目录 `test_release_readiness.py` 的合成仓库和模拟 GitHub 只验证检查器。

源码阶段 evidence 只需 schema=1、phase=source、identity={version,commit,tree} 和 records。功能 PASS 的 source 写 kind=development、version、实际源码 commit/tree、buildInputsMatch=true、app={path,sha256}；涉及 CLI/host 时同样写实际 cli/host。执行者在实际构建/运行时确认输入对应该 commit 并记录，不从一个合法 commit 或事后 exe 哈希推导 buildInputsMatch。存在无关改动时列出 dirty=true 与 dirtyPaths，未知路径先核实。纯打包变更不要求重复源码功能验收。源码手验不要求与发行程序同哈希，也不要求为共享 target 留副本。Windows 默认 cargo run，Mac 复用固定 main 开发 App。

只有已由负责者实际清理后，旧专用候选索引才标 status=RETIRED，附清理回执路径/hash。工具在读取旧资产前返回 PENDING/RETIRED，不要求补造包。当前源码索引独立保留旧索引及退役回执出处，不把旧包的 PASS 搬成主线来源不明的功能 PASS。用户验收始终须明确记录。

开发记录以 windows.* 或 mac.* 指明平台。user-acceptance 可用 source.platform 记录实际平台，未指定时按双平台核对。原生 bundle 和安装流程按实际改动补验。

发行阶段 ASSETS.json 复用现有格式：顶层 version/commit/tree、assets 数组，每项 name/relativePath/bytes/sha256/target，以及 ci.rust、ci.docs 的准确 run URL。relativePath 相对 ASSETS.json，忽略历史绝对 path。从 0.6.0 起同一 Tag、同一 Release 检查七项，包含 Windows 标准安装器、便携 ZIP、离线安装器，Mac 标准与离线 App ZIP，另加两个标准更新 feed。证据的 windows.offline 指向离线安装 delivery.json，mac.offline 指向离线 ZIP 的 .json 回执。更新仅认 Windows 便携 ZIP 和 Mac 标准 ZIP。0.5.2 至 0.5.4 沿用五项，更早版本沿用六项。源码功能阶段不以它们为前置。

Rust 完整 CI 在用户说准备发 Tag 后、实际打 Tag 前，从最终 main 手动运行一次，不随日常 push/PR 或 Tag 自动触发。`ci.rust` 接受本仓库 `.github/workflows/rust.yml` 的 `workflow_dispatch` 回执，也兼容既有 `push` 回执；两者都必须来自本仓库 main，`head_sha` 精确等于产品 commit，状态 completed 且 conclusion=success。`ci.docs` 仍要求 `.github/workflows/deploy-docs.yml` 的 main push，SHA 对应 docs.commit；站点自动部署不变。URL、返回仓库及 head_repository 身份均须匹配 origin，其他分支/事件、旧 SHA、未完成或失败不能算 PASS。修订期间只按影响补验，最终完整回执仍须绑定最终候选，不把每个修订变成完整验证循环。

evidence.json 是轻量索引，不签发新权威。文件路径相对索引目录或显式绝对路径。以下是发行阶段示例，源码阶段省略 assetsSha256 与 windows/mac 打包回执：

~~~json
{
  "schema": 1,
  "phase": "release",
  "identity": {"version": "<版本>", "commit": "<产品commit>", "tree": "<tree>", "assetsSha256": "<ASSETS.json的SHA256>"},
  "windows": {"build": "<release-build.json>", "inputs": "<input-manifest.json>", "delivery": "<delivery.json>", "verified": "<verify-signed JSON回执>"},
  "mac": {"inputs": "<完整input-manifest.json或现有摘要>", "verified": "<signature-and-package-verified JSON回执>"},
  "records": [
    {"id": "docs", "status": "PASS", "commit": "<文档commit>", "note": "中英README/手册/演示/未发布Changelog已核；逐项写变更或无需更新理由", "files": [{"path": "<文档检查报告>", "sha256": "<报告SHA256>"}]},
    {"id": "windows.paste", "status": "PENDING", "note": "用户本人待验"},
    {"id": "user-acceptance", "status": "PENDING", "note": "候选交付后等待用户验收"}
  ]
}
~~~

两阶段功能记录 id：docs、user-acceptance；每个平台 windows/mac 的 startup、paste、download、cancel、extension、exit；Mac 另有 focus、full-compact、background、menu-bar。按改动可增加 id。状态 PASS/FAIL/PENDING，未知/缺项不算 PASS。PASS 附说明及报告哈希；源码功能 PASS 还须实际 development 来源，docs 提供当前 main 历史中的文档 commit。发行阶段未声明 source 的旧包记录维持原含义，显式 kind=package 须绑定产品身份。原始报告已有相反身份时不能靠改索引覆盖；未含身份时执行者在 note 写明绑定。工具不能判读报告是否充分证明 GUI 或批准，用户验收须原话或原生会话出处。

Windows 保留原有 schema 2 输入回执和 schema 3 构建回执。Mac 可直接提交分列或历史合并回执。保留各自原始文件数组和摘要，不改名、不拆写、不要求跨平台哈希相同。只有摘要时仍需补证。

后续变更按 [检查器](../scripts/check_release_readiness.py) 判定。未知路径先核实，输入缺失时从选定产品提交重新生成回执。保留历史审阅及失败记录，不据旧 pending 恢复 Docs Sync 或修补 PR53。docs.commit 后发布文档或演示有变动时，补核最新文档与对应 Docs CI，无需因此重打产品包。

嵌套或无结构报告仍需执行者审读其覆盖，不能仅凭文件哈希宣称交互或验收通过。

签名与成员校验仍由原工具负责，本入口只核既有验签回执与实际资产（0.5.2 起五项，已发布旧版保持历史清单）的绑定；不会重新验签、解包或执行候选。回执 PASS 只说明该回执记录了成功，不扩大其覆盖。线上发布检查和明确发布授权是后续独立步骤。

`docs` 的版本/链接/Docs CI 核对通过，不等于用户已经审阅最终发行说明或重要文档。另保留用户所审稿件/运行版本、资产用途与反馈；伙伴核事实及自动检查不能代替用户对体验的验收，也不把内部覆盖记录粘进公开日志。已有对应版本的用户通过记录可复用，不重复索取同一批准。公开前还需读取不可变设置并核 Draft 的最终内容，既有只读脚本不会代替这些操作。

更新验证记录实际运行的旧生产版本、EXE/App身份、目标feed和已观察阶段。仅旧公钥静态验签、当前源码fixture或新版NoUpdate，各自只证明其实际范围；不能据此写旧版Available/Ready/安装/重启PASS。此处只细化已有报告的解释，不新增证据JSON schema或要求重造历史报告。
