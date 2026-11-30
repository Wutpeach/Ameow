## ADDED Requirements

### Requirement: 已接受 Windows 配套入口的局部内容核验

根 CLI/browser host SHALL 仅在同一可信状态快照确认为 accepted current 时收窄无关普通成员内容检查。系统 SHALL 保留完整签名清单、版本/sequence/hash 身份、目录与成员规则、目标 EXE 长度/SHA 及防替换 guard，并将同一 guard 持有至子进程退出。首次安装、pending/trial、新候选、GUI 首轮、下载安装 SHALL 继续完整校验。MUST NOT 放行未知 DLL、异常路径、链接或不可枚举目录；实际依赖和扩展身份操作仍须读取并核验所需材料。

#### Scenario: accepted current 的无关普通内容损坏
- **WHEN** 已接受版本中与当前入口无关的已列普通文件内容损坏或缺失，而目标 EXE 和必要身份、目录规则有效
- **THEN** CLI/host 可执行自身操作；需要读取受损扩展身份的操作如实失败，无 GUI owner 时仍遵循 GUI 首轮完整校验，不承诺冷首启成功。

#### Scenario: 首装候选或结构异常
- **WHEN** pending/trial 的 page.js 内容损坏，或任意分支出现未知 DLL、异常路径/链接或目标 EXE 损坏
- **THEN** 拒绝对应分派；accepted current 的例外不成为候选、目录异常或目标内容的豁免。
