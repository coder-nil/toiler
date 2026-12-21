# 变更记录

Toiler 的版本变更记录。界面的「关于」对话框读的是
`crates/toiler-desktop/frontend/data/changelog.json`（打进前端包内，离线可看），
本文件与它内容一致——改版本条目时两份一起改。

`1.5.0-alpha.22` 及更早的条目来自上游 pi-desktop（Toiler 的前端产物正是从那份
Next 应用来的），保留在原位置作为来源记录。`1.0.0` 是 Toiler 自己的第一个版本，
基线为 pi-desktop `1.5.0-alpha.22`（契约与前端产物的来源版本）。

## [1.1.6] - 2026-12-21

### Changed

- chore(frontend): 降级并锁定 Tauri API 和对话框插件版本（`19cde20f1753`）：- 将 @tauri-apps/api 锁定为 2.12.5；- 将 @tauri-apps/plugin-dialog 锁定为 2.8.4
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.6`。

### Fixed

- fix(release): 增强 Windows Defender 病毒库更新可靠性（`77dfcbb00bed`）：- 为病毒库更新增加重试机制；- 更新失败时回退使用 MpCmdRun 直接从微软更新；- 校验更新后的 Defender 状态与病毒库版本；- 更新 Windows 发布扫描文档中的失败处理说明
- fix(agent): 等待整轮对话及排队续跑结束后恢复普通发送（`46fdf567edc9`）：- 仅在最后一个后台请求退出时发送 `prompt_done` 终态帧，避免提前切回空闲；- 桌面端收到终态帧后立即恢复普通发送，无需等待状态轮询；- 补充终态协议文档和排队续跑回归测试
- fix(gitsvc): 修复暂存区差异截断时的 UTF-8 字符边界问题（`6efd44d15f5e`）：- 保留 60,000 字节上限，确保在合法字符边界截断，避免 panic 导致程序退出；- 添加回归测试，覆盖中文和 Emoji 多字节字符的截断及完整保留场景

## [1.1.5] - 2026-12-17

### Added

- feat(git): 在工作区新增按仓库查看的操作日志（`b9213b0ff70b`）：- 在提交历史旁展示操作结果和诊断信息，并标记最近一次失败；- 日志仅保存在当前窗口内存中，离开工作区后仍可查看，刷新或重启后清空；- 记录前脱敏错误中的已知凭据，并限制日志条数和诊断长度
- feat(desktop): 支持原生目录选择对话框（`ff3796379c7c`）：- 集成 Tauri dialog 插件及打开权限；- 桌面端自定义路径改用原生目录选择器；- 添加前端 dialog 插件依赖
- feat(catalog): 支持 Messages/Chat Completions 网关自定义头鉴权（`00a50493f664`）：- 合并供应商与模型的 headers（模型级覆盖供应商级），仅对 anthropic-messages 与 openai-completions 生效；- anthropic-messages 改用 NamedProvider 包装，保留自定义供应商 ID，避免刷新时重复包装；- API Key 为空时不再注入空凭据，交由网关头鉴权；- 连接测试在无 API Key 时放行这两种协议，凭据由 provider 校验；- 新增网关头鉴权集成测试，并在 README 补充两类网关的配置说明
- feat(prompt): 重构系统提示词分节并优化过程组折叠（`40e87552a062`）：- 将角色与回复语言统一收纳至 `<role>` 分节；- 更新提示词面板、契约文档及相关回归测试；- 默认收起被打断或已完成的过程组，保留末尾中止轮次展开

### Changed

- Merge branch 'main' of github.com:coder-nil/toiler（`44adef55c45a`）
- style(git): 优化提交历史和操作日志的视觉样式（`1ea39518625f`）：- 为提交短哈希添加徽标，为提交行添加背景过渡并尊重减少动态效果偏好；- 将操作日志改为卡片布局，用状态徽标和侧边色条区分成功与失败
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.5`。

## [1.1.4] - 2026-12-10

### Added

- feat(version-bump): 支持常见项目的版本升级（`17960e05f4d2`）：- 识别 npm、Cargo、Python、Tauri 和纯文本版本声明，并按需同步锁文件；- 保留 Toiler 原有发布流程，拒绝多版本来源、锁文件版本不一致和符号链接；- 确认后校验落盘内容和变更文件与预览一致，补充回归测试和文档
- feat(version-bump): 升级普通项目时更新已有变更记录（`1d1b6c87bcba`）：- 在首个版本标题前插入发布条目，无版本标题时追加到文末，不新建文件；- 保留原有内容和换行风格，发现目标版本已存在时停止升级；- 验证预览不写入文件，确认后变更记录随版本文件一并提交和打标签
- feat(git): 支持模型拟定版本升级方案（`86b6db3c95a5`）：- 默认模型仅在预览时生成改动，确认后应用原方案并创建本地提交和标签，不自动推送；- 在服务端阻止远程客户端调用版本升级接口，并校验仓库根目录的访问权限；- 刷新时先显示本地状态，保留历史与差异内容，再按需同步上游；- 兼容 Windows 资源管理器成功打开时返回退出码 1 的情况

### Changed

- Merge branch 'main' of github.com:coder-nil/toiler（`b4af4098dfb0`）
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.4`。

### Fixed

- fix(markdown): 避免窄面板挤压多列表格（`669f74a3c331`）：- 表格按内容展开，超出容器时在内层横向滚动；- 限制单元格宽度，允许长文本换行，并补充样式测试
- fix(prompt): 仅在会话首轮读取项目约定（`ad3b04d0f714`）：- 后续轮次沿用首轮读取的约定，上下文压缩后也不主动重读；- 缺少必要约定时说明缺失，不猜测或执行依赖这些约定的操作；- 添加中英文提示词回归测试

## [1.1.3] - 2026-12-03

### Added

- feat(git): 支持在 Git 面板切换和管理远程仓库（`a113c60bb8db`）：- 支持添加、修改和移除本地远程配置，切换时不改变分支上游；- 获取、拉取和推送使用所选远程，推送预览绑定目标并校验凭据归属；- 状态刷新以非交互方式同步当前分支的上游引用
- feat(git): 支持通过快捷键选择仓库并打开 Git 工作区（`5acc8bcfddce`）：- 扫描当前文件浏览器目录，单仓库直接打开，多仓库弹出选择，再按快捷键返回聊天；- 限时限量扫描子目录，不跟随符号链接，并提示扫描结果是否截断
- feat(git): 提交仅写本地，推送前自动检查并合并远程更新（`b41eaa7dd5bf`）：- 推送遇到合并冲突时暂停，解决冲突后需手动重推；- 拉取受未提交改动阻挡时先搁置再重试，恢复后保留备份，失败时提供恢复指引；- 修复 macOS 文件编辑器全选行为，并更新快捷键设置页

### Changed

- style(file-explorer): 调细目录展开箭头的描边（`98d54e09402c`）
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.3`。

### Fixed

- fix(chat): 修复导航明细伸向输入区的阴影被裁切的问题（`4174adb8999d`）：- 将滚动裁切限制在消息列表内，并允许外层容器纵向收缩。
- fix(git): 打开 Git 工作区时按 Esc 不再中断对话（`aad824557e07`）：- 为拉取和推送按钮添加加载指示和无障碍忙碌状态。；- 添加 Esc 行为回归测试；快捷键钩子仍有待解决的合并冲突。
- fix(settings): 居中快捷键列表并改善窄窗布局（`4126cc3556a3`）：- 缩进各分组的快捷键条目，突出层级；- 将组合键区域的宽度限制为行宽的 60%，为说明文字留出空间

## [1.1.2] - 2026-12-02

### Added

- feat(git-workspace): 并排展示包含完整上下文的文件差异（`99fb3f6cffe8`）：- 对齐变更与上下文行，分别显示两侧行号和文件末尾缺少换行的提示；- 保留非文本差异的元数据；完整补丁超过 256 KiB 时提示超限，不返回截断内容
- feat(desktop): 添加差异导航并改进侧栏快捷键和任务反馈（`4693421c3414`）：- 在未暂存差异中标记增删位置，支持点击或键盘跳转到对应行；- 让 Ctrl/⌘+B 切换侧栏显隐，长按时不重复触发；- 所有任务完成或跳过后仍返回确认，避免模型重复提交进度更新
- feat(git): 增强差异预览并加快操作区刷新（`0525b981cf14`）：- 为差异预览添加语法高亮，支持在已暂存和未暂存差异中拖动视口与点击跳行；- 操作区首次加载和自动刷新仅读取本地状态，手动刷新仍同步远程引用

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.2`。

## [1.1.1] - 2026-11-30

### Added

- feat(git): 新增工作区快捷键和加载骨架（`51f9b70bf3e6`）：- 支持 Ctrl/Cmd+G 切换 Git 工作区，扩充设置中的中英文快捷键说明；- 为 Git 操作区和历史面板添加加载骨架，保留读屏提示并尊重减少动效偏好；- 让服务端 Git 脱离控制终端，避免后台刷新触发 SSH 凭据提示
- feat(git): 提交前检查上游并支持分支收藏（`1ef1f4669f5a`）：- 提交前刷新上游，仅在能保留本地改动时快进；分支分叉或更新失败时暂停提交；- Git 历史新增最近提交分组，并将收藏分支置于各自分组顶部；- 启动时创建共享技能目录，支持识别 `SKILL.md` 的大小写变体；- 按平台显示快捷键修饰符，更新文件定位和 Git 工作区图标

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.1`。

### Fixed

- fix(desktop): 修复 Git 工作区遮挡和窗口按钮避让（`dd1623461208`）：- 切换到 Git 工作区时让聊天层整体透明，保留挂载和布局；- 按文件面板的实际可见状态分配窗口按钮避让空间；- 补充聊天层隐藏和窗口按钮避让的回归测试

## [1.1.0] - 2026-11-27

### Added

- 独立 Git 工作区：在同一个界面暂存、提交、同步，并比较未暂存、已暂存或历史提交中的文件改动。进入工作区时自动收起侧栏，返回聊天时恢复侧栏，并保留原会话和草稿。
- 提交历史与操作：查看分支或标签的提交关系图，以及包含某个提交的分支；可组合按 8 位提交 ID、摘要、作者和日期筛选，也可从右键菜单优选（cherry-pick）提交或重置当前分支。
- 分支与标签管理：在历史面板直接检出、合并和管理分支与标签。更新分支仅允许快进，删除远程分支前需确认。宽屏下可拖动调整「分支与标签」栏的宽度。
- 推送预览：推送前可核对目标分支、待推送的提交和文件改动。支持提交后继续推送，取消推送不会撤销本地提交。
- 新建对话的四季插画：内置可离线显示的春、夏、秋、冬插画，与应用图标按同一节气日历切换。

### Changed

- Git 自动刷新不再为未保存凭据的远程仓库弹出口令提示；手动拉取时仍可输入凭据。标签推送改为逐个操作，不再提供批量入口。
- 模型、技能和插件设置中的外部链接统一在系统默认浏览器打开。
- 安装、更新或卸载 npm 插件时，能从当前环境、nvm、nvm-windows 或常见安装目录找到可配套运行的 Node.js 和 npm，无需依赖登录 Shell。

### Fixed

- 修复排队消息已发送、界面却要等到回复结束才更新的问题。消息开始处理后即从队列移除，其他待处理消息仍可见。
- 自动生成 Git 提交信息时，按界面语言撰写摘要和正文，不再跟随暂存改动的语言。

## [1.0.11] - 2026-11-24

### Added

- feat(git): 在 Git 面板显示远程仓库地址（`41c0ce37a2bc`）：- 长地址单行截断，悬停可查看完整地址，并更新回归测试；- 更新 README 中的 rpi 0.25.0 版本和升级步骤，标注 0.21.2 验证记录

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.11`。

### Fixed

- fix(windows): 修复最大化工作区与任务栏图标同步（`022c56413b4f`）：- 将最大化窗口限制在当前显示器工作区内；- 同步窗口大小图标以确保任务栏图标正确显示；- 增加多显示器负坐标及窗口尺寸限制测试；- 更新 Windows 标题栏验收文档
- fix(git): 刷新状态时更新远程跟踪引用（`b4117e2ecd12`）：- Git 状态和工作树列表尝试非交互式 fetch，失败时沿用本地引用；- 补充远端分支更新后领先和落后计数的回归测试

## [1.0.10] - 2026-11-23

### Added

- feat(desktop): 支持在系统文件管理器中显示文件和目录（`59f6fa230a03`）：- 校验目标路径，拒绝手机和公网隧道请求，并在前端显示具体失败原因；- 补充文件定位接口和代理远端标记的回归测试；- 避免 Windows 后台 Git 命令弹出控制台；- 统一侧栏项目目录和分支选择框的圆角与阴影
- feat(prompt): 在系统提示中加入首席工程师工作准则（`c30ee87b9da7`）：- 要求依据可核实的事实，按明确需求做最小充分改动，并在交付前验证并如实报告结果；- 测试中英文提示在未配置工具时均包含角色标准和通用准则
- feat(sidebar): 改版桌面会话侧栏，支持按需展开搜索（`3cf335ecdef0`）：- 重排项目选择器、文件浏览器和会话列表，限制文件树占用高度；- 搜索展开时自动聚焦，按 Esc 或点击会话区外可关闭并清空；- 改善键盘与触屏操作，补充列表加载、错误和空状态反馈
- feat(desktop): add interface zoom controls and refine topbar styling（`0047424415e6`）：- Support 50%–300% interface zoom with keyboard shortcuts and persistence；- Adjust macOS titlebar geometry and native window controls for zoom levels；- Refine desktop topbar button styling and add coverage tests
- feat(agent): 优化草稿会话发布与提示词预览（`5ae24c0d00c1`）：- 草稿预览和斜杠建议不再创建会话；- 首条消息写入后发布会话并刷新列表；- 隐藏空草稿，支持前台恢复时刷新工作树；- 为代码块语言图标添加通用文件图标兜底

### Changed

- refactor(git): integrate Git panel into sidebar explorer（`f51a2e603f93`）：- Move Git panel from floating overlay into the explorer section；- Add branch sync status and shared refresh controls；- Simplify sidebar Git state and remove redundant settings toolbar logic
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.10`。

### Fixed

- fix(session): 续聊优先恢复历史模型并同步输入框显示（`0f7f9b8621c8`）：- 历史模型不可用时回退到默认模型，新会话显式指定无效模型时返回 400；- 模型切换确认前保留草稿，避免消息发给旧模型；- 侧栏项目目录和分支选择框改用 1px 边框，移除阴影；- 补充模型恢复、回退和无效模型拒绝的回归测试
- fix(desktop): 延迟窗口显示并修复 Windows 标题栏（`6aeb8b6a1f07`）：- 等待前端首屏就绪后显示窗口，并增加超时兜底；- 移除 Windows 系统标题栏样式，避免与自绘按钮重叠；- 按 Qoder CN OAuth 登录状态同步内置模型目录；- 修复凭据删除后的目录刷新并补充回归测试
- fix(desktop): 修复 Windows 控制台闪窗和标题栏重绘，补充 Git 安装提示（`9c6cc13c9487`）：- 统一后台子进程的启动方式，并在 Windows 发布流程中运行无控制台窗口回归测试；- 通过 Windows Shell API 用默认浏览器打开链接；- 启动时缓存 Git 探测结果，缺失时保留面板入口并显示对应平台的安装指引，文件索引回退为目录扫描
- fix(desktop): handle native window focus events（`7adfc74ac2db`）：- Add Tauri focus event subscription for desktop windows；- Clean up native listeners and pending animation frames；- Preserve DOM event fallback when native registration fails；- Add tests for native focus refresh and listener cleanup
- fix(sidebar): 统一文件浏览器中 Git 开关与刷新按钮的显隐（`6949cb675c5e`）

## [1.0.9] - 2026-11-19

### Added

- feat(chat): 移除 auto 推理档位，统一下拉菜单选中样式（`c3bf33e47bcb`）：- 删除「默认推理(auto)」：rpi 无此档位、运行时等价于 off，缺省档位改为 medium；- 后端将旧客户端/旧配置中的 auto 映射为 medium，不再写回 settings.json；- 只支持 off 的非推理模型不再渲染推理级别入口；- 新增 --bg-hover-soft，下拉项改为圆角胶囊 hover + Check 图标选中态；- 同步更新前端/后端测试与 contracts 文档
- feat(markdown): 代码块头部增加语言图标与按钮图标（`ce9103d53974`）：- 新增 `MarkdownCodeLang` 组件，桌面与手机端共用语言标签；- 抽出 `lib/file-icon-names.ts` 与 `lib/language-icons.ts`，围栏语言复用 Catppuccin 图标；- mermaid 预览与源码按钮、复制按钮增加 lucide 图标并随状态切换；- 代码块头部图标保留原色，抵消文件树统一去色的遮罩规则；- 调整行内代码与悬停底色样式，新增头部结构与映射断言测试

### Changed

- style(desktop): 思考与工具调用摘要改用左侧实线，去掉整圈边框（`3c7413b084f9`）：- 思考块只保留 2px solid var(--text-muted) 左边线，不再套整圈边框；- 工具调用摘要左边线按 isError 切换 --danger / --live，底色透明度提升到 0.15；- 结果区与 diff 区的分隔线统一改用 var(--border)，去掉半透明色；- 新增 process-summary-outline 测试，校验左边线颜色与不透明度约定
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.9`。

### Fixed

- fix(desktop): 侧栏改用独立的 --sidebar-bg 底色（`13e2f557a5b7`）：- 侧栏不再与顶部条共用 --bg-chrome，新增 --sidebar-bg（浅色 #fcfcfc，深色同顶部条）；- 原生标题带渐变改为引用 --sidebar-bg，桌面窗口与浏览器侧栏色统一；- 同步更新 titlebar-material 测试断言

## [1.0.8] - 2026-11-19

### Added

- feat(models): 支持手动刷新供应商模型目录（`43d4bac5ab4a`）：- API Key 与订阅详情改用 ProviderModelsPicker，刷新入口紧跟已选模型数量；- 新增 remote_models 模块：按供应商请求 `/models`，结果写入 models-store.json 并注入运行时目录；- Qoder CN 走 COSY 签名的 `model/list`，按账号 uid 缓存，并同步刷新的路由键到转发层；- 目录刷新按 provider 替换而非追加，避免同一模型 id 重复；- 技能注入 harness resources，保证 `/skill:` 可展开且系统提示词只出现一份技能清单；- 补充前端与 Rust 回归用例，更新 README / PLAN / AGENTS 文档
- feat(desktop): 为 macOS 标题栏启用原生磨砂效果（`a1acc5f6d4db`）：- 配置透明窗口与原生背景材质，失焦时保持完整磨砂效果；- 仅标题带透出原生材质，正文与侧栏内容保持实色；- 添加标题栏材质、透明范围及配置一致性测试
- feat(desktop): 改进模型导入与四季图标切换（`0ed20217efd6`）：- 引入 lunar_rust，按四立交节时刻和 UTC 切换应用图标；- 将上游待导入模型并入勾选列表，勾选即导入并设为可见；- 抽出 minimap 布局与视口胶囊几何，修复首轮胶囊偏移；- 同步命令 chip 的 ref 快照，避免发送后残留；修正 UNC 路径编码
- feat(titlebar): 新增 Windows Acrylic 材质并统一回退协议（`b56627db97d7`）：- 新增 `titlebar.rs`，按平台返回 `solid`/`vibrancy`/`acrylic`，失败统一降级实色；- Windows 使用官方 DWM Acrylic，校验合成、透明开关与高对比度，失败时清理背景属性；- `sync_titlebar_appearance` 等待主线程原生结果，不再把“已排队”当作已生效；- 前端仅在收到成功确认后添加 `toiler-native-titlebar` 能力类，与 macOS 红绿灯避让类分离，Windows 控制按钮区同步透明；- 页面就绪、主题变化与重新聚焦时重查系统能力，并忽略过期的材质回复；- 补充跨平台单测、Windows 依赖与文档说明

### Changed

- Merge remote-tracking branch 'origin/main'（`2e8f6724b54d`）
- Merge remote-tracking branch 'origin/main'（`e09068ea2cda`）
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.8`。

### Fixed

- fix(models): 修正订阅模型刷新与目录解析（`fe92a61c42c9`）：- 未配置凭据时仍允许点击刷新，由服务端返回登录或保存 Key 等具体原因；- Qoder CN 订阅目录要求 OAuth 登录并按账号缓存，禁止把订阅令牌当作 API Key 使用；- 修正目录信封带请求 `id` 时误判模型条目的问题，并按已刷新快照统计模型数；- 保留自定义 provider 配置，移除冗余的 Qoder CN 目录注入；- 更新契约文档与模型刷新测试
- fix(desktop): 修复 macOS 标题栏实时毛玻璃与主题同步（`c490963e057e`）：- 使用独立原生材质层，随窗口缩放更新并保持失焦时实时合成；- 打通标题区透明背景，补齐主题同步命令及权限；- 添加材质布局、主题同步测试与动态验收文档
- fix(paths): 去掉 Windows 扩展路径前缀 `\\?\`（`04e1614f5ae2`）：- 新增 `paths::simplified` 和 `simplified_path`：按 dunce 规则（盘符/UNC、合法段名、非 DOS 保留名、≤260）仅在结果仍可打开时剥离，否则原样返回；- gitsvc、files、projects、skills、misc 等接口返回的路径统一去前缀，分隔符归一为 `\`；- ProjectStore 读写与选中项归一，并在 `open()` 时迁移历史带前缀行（保留星标与更早 added_at），避免同目录出现两行；- trust、sessions_store、agent、system_prompt 的路径归一，修复带前缀与普通写法被允许根判定当成不同目录的问题；- 补充剥离/保留/等价性及迁移相关测试
- fix(toiler-desktop): 刷新反馈、推理档位回显与 Git 面板材质带（`4df92969efda`）：- 刷新按钮改为图标转一圈的一次性反馈，去掉变绿/对勾与 2s 定时器，并通过 svg key 重放动画，尊重 prefers-reduced-motion；- 新增 resolveDisplayThinkingLevel：用户选 auto 时把生效值 off 回显为 auto，避免显示跳成「关闭推理」；- Git 面板标题栏接入 --titlebar-surface、正文接入 --git-panel-surface，与另三列共用同一条材质带；- 补充刷新反馈、档位回显、Git 面板材质的单测与契约/材质文档说明
- fix(version-upgrade): 修复桌面窗口内版本升级恒返回 403（`f20ff04f26d0`）：- 闸门改为只校验进程运行在桌面壳里（存在 `PI_WEB_DESKTOP_API_ORIGIN`），不再比对请求 `Origin`：桌面窗口加载的是回环地址，旧判定在唯一允许的场景下永远不成立；- 契约测试改为发送桌面窗口真实的回环 `Origin`，新增回归用例 `desktop_window_request_shape_is_allowed`；- 移除 Tauri 权限中残留的 `allow-upgrade-project-version`，版本升级已改走 HTTP 路由；- 同步更新 README、`docs/version-upgrade.md`、CHANGELOG 及中英文文案，明确不再需要本机 Python
- fix(macos): 启用整包 ad-hoc 签名并补充验签与文档（`da391c138128`）：- tauri.conf.json 增加 signingIdentity:"-"，修复 bundle 级签名缺失导致的无效签名；- release.yml 新增 macOS 验签步骤，校验封存资源与签名类型；- 更新 README 与 Release 说明中 Gatekeeper 的放行方式；- 新增 docs/macos-release.md，记录签名现状、实测结论与公证接入清单

## [1.0.7] - 2026-11-17

### Added

- Git 面板新增补丁、次要和主要版本升级：先预览完整变更记录，确认后同步版本文件、创建版本提交和本地标签，不自动推送。升级逻辑由 Rust 实现，通过仅桌面可用的接口执行，不再依赖本机 Python；确认时校验预览快照，并与其它 Git 写操作共用仓库锁。
- 新增四季运行图标，按电脑本地月份自动切换春、夏、秋、冬。macOS 更新 Dock 图标，Windows/Linux 更新窗口图标；运行期间定期检查季节变化，不修改应用包、Finder 图标或网页图标。
- 补齐应用更新检查接口，从 GitHub Releases 检查新版本，恢复启动时的新版本提示；按语义版本比较，支持缓存与强制刷新，并合并并发检查。
- 补齐工作区文件索引，支持聊天输入框中的文件搜索与提及，并限制在允许访问的目录内。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.7`。
- rpi 依赖升级至 `0.25.0`，继续使用未修改的 crates.io 依赖。
- 版本脚本改为收录最近可达发布标签到 HEAD 的完整提交范围，包含合并分支、提交正文与哈希；支持 `--since` 指定起点及预览，浅克隆时拒绝生成，避免遗漏记录。
- Windows MSI 安装包文件名移除默认的 `_en-US` 后缀。
- 尚未移植的检查点、技能包检查/升级/卸载及文件管理器定位接口明确返回 501 并说明原因，不再以 404 或空成功响应掩盖能力缺失。

### Fixed

- 修复文件预览标题栏无法拖动窗口的问题，同时保留标签切换与关闭等交互。
- 修复聊天刷新快捷键触发整页重载的问题：改为重新加载当前会话消息，保留输入草稿与流式连接，并避免重复请求。
- 修复跟随最新消息时外层容器被一同滚动的问题；消息置顶占位扣除底部留白，避免用户消息气泡被推离顶部。
- 修复处理中配置按钮消失导致工具栏跳动的问题：保留按钮并禁用操作，同时关闭已展开的配置菜单。
- 修复常规设置页未撑满内容区与窄屏布局问题，将关于区域固定在内容区底部。
- 修复 Git 标签按字符串排序的问题：版本标签按语义版本倒序展示，其它标签按名称自然倒序；列表增加限高滚动区域与键盘聚焦支持。
- 修复工具调用在参数生成期间不显示的问题：流式事件补齐非空调用标识与工具名，避免空值覆盖已有标识。
- 修复 Responses 推理模型的「思考」块有壳无正文的问题：活会话请求按需补充 `reasoning.summary = "auto"`，关闭推理、其它协议及一次性补全调用不受影响。
- 修复扫码打开 `/m` 落到桌面首页的问题：挂载手机静态入口并正确匹配导出页面，同步修正手机端对运行终态、流式消息、重连快照及扩展问答的处理。
- 修复桌面、手机及文件预览中宽表格挤出视口、深色主题圆角失效的问题：外框负责圆角裁剪，内层独立横向滚动。
- 修复长时间对话中 minimap 高亮视口停在顶部、实际消息区却在底部的问题：本轮用户消息被分页卸载后，改用仍在渲染的回复或工具调用定位；无有效坐标时不再默认高亮第一轮，流式内容变化时限频重新测量。
- 修复首次生成真实前端产物后，Cargo 仍复用内嵌占位页的问题；构建脚本持续监听前端产物候选路径，启动脚本在缺少真实产物时明确停止。
- 修复 Git 面板的版本升级在桌面窗口里始终返回 403「只在桌面窗口提供」的问题。原因是闸门要求请求 `Origin` 等于 `tauri://localhost`，而桌面窗口加载的是回环地址，页面 origin 永远不会是这个值；现改为只校验进程运行在桌面壳里。

### Removed

- 移除已被内置终端取代的模拟控制台，以及前后端无人调用的工具函数与冗余代码。
- 移除 Tauri 权限里残留的 `allow-upgrade-project-version`：版本升级已改为走 HTTP 路由，不再有对应的命令。

## [1.0.6] - 2026-11-17

### Added

- Windows 新增自定义标题栏窗口控制：隐藏系统标题栏，提供最小化、最大化/还原和关闭按钮，独立打开的完整历史导出页也可使用。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.6`。

### Fixed

- 修复 Windows 窗口控制按钮遮挡顶栏操作的问题：根据右侧面板的展开状态，让主顶栏或文件面板顶栏预留窗口控制区，Git 面板的刷新与关闭按钮也同步避让。
- 修复 Windows 设置对话框关闭按钮向内偏移的问题：移除居中弹窗标题栏误用的 138px 窗口控制区留白，恢复关闭按钮靠右的正常边距。
- 修复 Windows 窗口控制按钮始终浮在对话框蒙版上方的问题：将按钮层级调整为高于普通界面、低于模态蒙版；打开对话框时按钮随背景压暗，鼠标点击由蒙版拦截，避免误触窗口关闭。

## [1.0.5] - 2026-11-16

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.5`。
- 新建会话沿用用户最近选择的模型与推理级别，草稿选择也会记住；成功应用后保存偏好，重启后仍可恢复。

### Fixed

- 补齐推理级别切换的后端实现，使选择真正用于对话，不再固定返回 `off`；历史会话恢复自身级别，当前模型不支持的级别安全回退且保留原偏好。

## [1.0.4] - 2026-11-16

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.4`。

### Fixed

- 修复新会话输入框显示的模型与实际对话使用的模型不一致（选择器写着 `GPT 5.6 Sol`，回复却来自 `DeepSeek`）。根因是「界面显示的默认模型」与「建会话用的默认模型」走了两套解析：`GET /api/models` 的 `defaultModel` 取 `catalog.default_entry()`（`models.json` 里第一个可用项，本机是 `OpenAI/gpt-5.4`），而 `POST /api/agent/new` 用的是 `AppState::default_model_ref()`（`settings.json` 的 `defaultProvider`/`defaultModel` 优先，本机是 `apisets/deepseek-v4.1-flash`）。`gpt-5.4` 不在 `enabledModels` 白名单里，所以它也不在 `/api/models` 的 `modelList` 里，前端的 `const displayModel = match ?? nextModelList[0]` 静默退回列表第一项 —— 界面显示 `GPT 5.6 Sol`，实际请求发给 `DeepSeek`，且切换前后都不给任何提示。现在两边共用同一套解析：`settings.json` 的默认模型 > catalog 默认项 > 可见范围里第一个能解析的模型，**每一步都校验 `enabledModels` 可见范围**，保证 `defaultModel` 必定是 `modelList` 里的一项。

## [1.0.3] - 2026-11-16

### Added

- Windows 发布新增 MSI（`.msi`）安装包，与原有 NSIS（`.exe`）安装包一同提供，便于选择安装方式及排查安装器相关拦截。
- Release 新增 `SHA256SUMS.txt`，用于核对各平台安装包的下载完整性；校验值不等同于安全证明或代码签名。
- 新增 Windows 拦截排查与代码签名接入文档，说明 SmartScreen 信誉提示与 Defender 隔离的区别、微软样本提交方式，以及证书或云签名服务的后续接入步骤。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.3`。
- Windows 发布流程增加 Defender 扫描门禁：更新病毒库后扫描应用本体、NSIS 与 MSI 安装包；扫描失败、Defender 不可用或产物缺失时阻止上传和后续发布，不关闭实时防护。
- README 与 Release 安装说明补充 Windows 隔离/删除后的排查指引。当前产物仍未签名，CI 扫描通过不保证所有终端都不拦截，不再把 Defender 检测一概当作可直接放行的 SmartScreen 提示。

## [1.0.2] - 2026-11-15

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.2`。

### Fixed

- 修复提问里的图片被吞掉的问题，两个独立原因。**发送侧**：Rust 的 `prompt_message()` 只读 `command["message"]`，而前端把图片放在平级的 `images` 字段里（`{type:"image",data,mimeType}`），于是图片既没进 v3 文件、也没进模型上下文 —— 界面上发送时能看到缩略图，那只是前端乐观插入的一条消息，`prompt_done` 后的 `loadSession` 一重拉就消失。`steer` / `follow_up` 走同一个函数，一并坏。现在把 `images` 拼成内容块（文本块在前、图片块在后，只有图没有文字时不塞空文本块），附件不合法时报错而不是静默丢掉。**读取侧**：首屏一直带 `deferMedia=1`，而 `defer_media_blocks()` 不分 `role` 一律把图片块换成 `[image: …]` 一行文字，于是重开有图的历史会话，用户提问里亲手附的图永久变成占位文本 —— thinking 有 `entries/{id}/thinking` 可以点开回捞，图片没有等价通道，占位后就真取不回来。现在只占位 `toolResult`（工具抓的图，一次 screenshot 能几十张，属历史噪声），用户提问里的图原样保留。顺带补上 `GET /api/sessions/{id}/context` 对 `deferThinking` / `deferMedia` 的识别：前端翻页时也带这两个参数，之前被忽略，导致「首屏的图是占位、翻上去的图是完整 base64」。
- 修复普通对话模式在 Rust 后端完全不存在、只看不听的问题。输入框左侧 π 图标切换时前端发 `{"type":"set_chat_mode","on":…}`，但 `agent_runtime` 的命令分发里没有这个分支，于是每次切换都落到 `不支持的 agent 命令：set_chat_mode`，而前端只把它 `console.error` 掉了 —— 界面上图标变强调色、占位符变「随便聊聊…」、工具预设置灰，实际上提示词与工具集全是工作模式的，模型照样去 `read` 项目的 `AGENTS.md`。现在补齐了三处：`set_chat_mode` 命令（切模式同时停用所有工具并重算提示词）、`POST /api/agent/new` 读 body 里的 `chatMode`、`get_state` 回报 `chatMode`。普通对话模式的提示词语义为**整段为空**：`PromptInputs::compose` 返回空串，`rpi_agent` 的 `agent_loop` 对空串发 `None`，请求里连 system 消息都不会有（`<project_context>` 与末尾的语言指令一并不发）。它与「工具预设全关」不是一回事：后者只是工具为空，preamble、行为准则与 `<cwd>` 仍会发出去。
- 修复双击启动（Finder / 启动台 / Dock）后 agent 的工作目录退回主目录、从而触发 macOS 隐私授权弹窗的问题。LaunchServices 给双击进程的 cwd 是 `/`，原先 `default_workspace_dir()` 判到「分量不足 2」就退回 `$HOME`，而默认 cwd 会经 `state::sync_allowed_roots()` 进允许根 —— 于是文件面板列出主目录、agent 的 cwd 也是主目录，`find` / `grep` 的缺省路径 `.` 一递归就撞进 `Documents` / `Desktop` / `Pictures` / `Music`，TCC 逐个弹窗（这些目录的保护不是 `tauri.conf.json` 里那几条 permission 能管的，后者是前端 JS 能调哪些 IPC 命令的白名单）。现在改用两档退路：`work.sqlite` 里上次选中的项目根（走新增的 `ProjectStore::selected_read_only()`，只读打开、不建库 —— 抢先建出空库会让 `migrate_from_pi_if_needed` 的「当前库还不存在」前提永久失效），再退到 `~/.agents/toiler/workspace/` 这个专用空目录。`AppState` 新增 `with_default_cwd()`，在 clone 之前把 `prepare_state` 另算的缺省值也一并对齐。

## [1.0.1] - 2026-11-14

### Added

- 新增系统提示词面板。顶栏「系统」下拉不再是一坨逐字打印的纯文本：默认的「分节」视图按后端的 `<tools>` / `<rules>` / `<project_context>` / `<cwd>` 等标签切成卡片，每类一种色调、长清单渲染成条目行；切到「原文」逐字打印，用来核对「面板显示的就是实际发出去的字节」。头部给出字符数与行数，并可一键复制整段原文；工具全关导致提示词切不出标签时自动只留原文视图。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.1`。
- 更新应用图标与品牌资源：favicon、Tauri 图标（32/128/128@2x、icns、ico）与 PWA 图标（apple-touch-icon、192/512）一并替换，输入区左侧的标记图同步换新。
- 输入区左侧标记图与右侧操作按钮统一行高（`--composer-actions-height`），去掉多余的 `marginTop`，多行输入时标记仍固定在顶部而不是随文本下移。
- `tools/run-desktop.sh` 的前端变更检测把图片资源（png / ico / svg / webp）也算进去，换图标后不必手工重建产物。
- 发布版关闭 WebView 自带的右键菜单（「重新载入 / 后退 / 检查元素」）。桌面 App 里这些条目是纯负担：「重新载入」会把整页刷掉，正在跑的那一轮对话直接从界面上消失；「检查元素」对最终用户没有意义。挡住的是捕获阶段的 `contextmenu` 默认动作，三类地方仍然放行：输入框 / 文本域 / contenteditable（系统复制粘贴菜单）、内置终端，以及会话列表行（它自己派发自定义右键菜单）。开发版（`debug` 构建）完全不受影响，调试时照样能右键刷新和看 DOM。

### Fixed

- 修复 Git 面板勾选「在此设备上加密记住凭据」后，口令框照样被清空的问题。两个原因叠在一起：后端 `GET /api/git` 的 `hasSavedCredential` 一直写死为 `false`，前端据此认为「没存过」就在每次推/拉之后把口令清空；而「记住」本身只调了 `git credential approve`，那套 helper 只对 HTTPS 生效，SSH 私钥口令根本没有落盘的地方。现在按 pi 的格式自己存一份加密凭据（`git-credentials.json`，AES-256-GCM，密钥沿用 macOS Keychain 里的 `pi-desktop-git-credentials` 条目，两边密文可直接互搬），面板状态返回真实值，远程动作在口令框留空时自动取已存的那份。非 macOS 没有等价系统密钥库，勾选框改为置灰并说明原因，而不是让人勾一个永远不生效的框。
- 修复「完整历史」页打开后没有任何返回入口的问题。桌面壳里 `window.open` 不建子窗口，前端是把 WebView 整页导航到导出页的，页面上没有浏览器后退键，而原先只有一条看不见的 Escape 快捷键，用户进得去出不来。现在导出页顶部常驻一个「返回对话」按钮（文案跟随界面语言，Escape 仍可用）：带白名单内 `returnTo` 时直接回跳原会话，否则后退一级，没有历史就关闭标签页。下载形态（`attachment`）不受影响，不注入任何界面元素。
- 重做「完整历史」页的排版，从「所有内容等权重堆成一锅粥」改成可扫读的转写稿。按真实会话量过：工具输出占 76%，只 3 个提问却夹着 156 个工具块与 136 个助手块，而且它们长得一模一样。现在：左侧常驻大纲（首项是系统提示词，之后每轮一项，窄屏改成顶部横向胶囊列表）；按用户提问切轮次，每轮一条带色条的标题；工具调用、工具输出与思考各占一行折叠条（默认收起、只留极淡左描边避免几十条黄块排队又把主线淹没，摘要带真实工具名与首行参数/输出，超 4000 字截断并注明原文长度）；每条消息带时间。
- 修复导出页正文不渲染 markdown 的问题。原先所有文本 `escape_html` 后直接塞进 `<p>`，`\n\n` 被 HTML 折成空格，列表、标题、代码围栏全部原样吐成纯文本（真实会话 170 段里 77 段带行内 code、9 段带列表或标题、6 段带围栏）。改用 `pulldown-cmark` 渲染，表格、删除线、任务列表一并支持。
- 修复导出页工具名全丢的问题。归一化后的字段是 `toolName`/`input`，导出页却只读 `name`/`arguments`，于是一律渲染成「🔧 tool」+ `<pre>null</pre>`（真实会话 157 处）。现在两种形状都认。
- 修复「完整历史」页看不到系统提示词的问题。v3 文件把它存在 `message.sections` 里，而 `content` 是空串——导出页原先只看 `content`，所以一个字都不显示。现在单独渲染成一个面板：分节卡片（角色 / 可用工具 / 行为准则 / 项目上下文 / 技能 / 文档 / 工作目录），首节展开其余收起。这里有个易错点：同一分支上会有多条 system 条目（切工具或换模型时重发），后面的是增量，实测后两条只带 `tools`+`rules`，`project_context`（8 KB）只在第一条里——所以按分支合并、同名分节以后者为准，只取最后一条会只剩两个分节。
- 修复「完整历史」页在 macOS 桌面壳里左侧大纲第一项被红绿灯盖住的问题。桌面壳用的是覆盖式标题栏，三个按钮浮在网页内容上，侧栏从页面顶部开始排就会被挡住。现在前端把 `window.__TOILER_OVERLAY_TITLEBAR__` 透传成 `?overlayChrome=1`，导出页据此给 `<html>` 挂 `overlay-chrome`，侧栏内容下移 50px、标题区与返回按钮同步让位；浏览器里打开不受影响。
- 完整历史页现在会提示「按 Esc 返回」。Esc 一直能返回，但界面上没有任何可见线索，等于没实现这个功能。进页面时右上角出现一个 `Esc 返回对话` 提示条，可点 `×` 关掉、6 秒后自动收起，并用 `sessionStorage` 记住本次停留已提示过，来回切换不反复弹。
- 「完整历史」页的 Esc 提示改成底部居中的 toast。原先挤在右上角返回按钮旁边，和常驻控件争注意力；一次性告知更适合浮层形态。toast 的背景、文字、键帽都走主题变量（`--toast-bg` / `--toast-ink` / `--toast-line`），浅色主题用深底反白、深色主题用略亮的浮层，切主题自动跟随。
- 修复「完整历史」页的 Esc 与返回按钮一起失效的问题。注入的脚本用 Rust 字符串拼成，行末的反斜杠续行会连同换行一起吃掉，整个脚本被压成一行；而脚本里有 `//` 单行注释，压平后它把后面的所有代码和收尾的 `})()` 全注释掉，语法错误让整段脚本一个字都不执行。现在改成独立的多行常量 + `@@NAME@@` 占位符替换（既不依赖换行保留，也不碰 `{{}}` 转义），脚本内的注释统一改用 `/* */`。新增回归用例直接盯“脚本里不能有 `//`”与“`})()` 收尾在 Esc 监听之后”，并用 JavaScriptCore 实际跑了一遍脚本确认点击、Esc、非 Esc 键与关闭提示四个行为都对。
- 优化「完整历史」页里工具调用与结果的结构。v3 文件把「调用」和「结果」写成两条独立消息（调用在 assistant 的 `content[].toolCall` 里，结果是一条单独的 `role:"toolResult"`），只靠 `toolCall.id` ↔ `toolResult.toolCallId` 关联。原先两边各渲染一条折叠条、靠相邻摆放暗示关系，于是同一次调用在页面上出现两次，一旦中间夹了别的消息关系就断。现在按 id 配成**一个**块：摘要行是「→ 工具名 首行参数」，右侧补结果行数与失败标记；展开后固定两段「参数」与「结果」；没配上结果时明说「没有记录到结果」，而不是默默只剩参数。实测一份 217 次工具调用的真实会话：217 个块、434 个段落，211 次配对成功、6 处缺结果、7 个失败态标记。配对键同时认 `id`（v3 原文）与 `toolCallId`（`context_view` 归一化后），只认一个会让整页变成满屏「没有记录到结果」。
- 修复「完整历史」页不跟随应用主题的问题。导出页只认 `prefers-color-scheme`（系统深浅色），并不知道应用里手动选了什么，于是「系统深色 + 应用里选浅色」时页面永远是黑的。现在前端把已解析的主题透传成 `?theme=light|dark`，导出页据此给 `<html>` 挂 `theme-light` / `theme-dark` 并设置 `color-scheme`（滚动条、表单控件也跟着走），CSS 用类选择器压过 media query；不传或认不出的值仍交给系统偏好。深色变量收敛成单一来源，同时供系统偏好与显式深色两处使用，避免两份定义跑偏。已用无头 Chrome 实测六种「系统主题 × 应用主题」组合，浅色场景均正确。

## [1.0.0] - 2026-11-13

### Added

- Toiler 1.0.0：用 Rust 重写 pi-desktop 的首个版本。后端不再是 Node 子进程，而是 Tauri 单进程（axum 跑在 Tauri 的 tokio runtime 上，前端产物 `include_dir!` 嵌进二进制）；`/api` 契约与 v3 会话文件仍与 pi 兼容，同一个会话文件两边都能打开。
- 新增内置终端。基于 `portable-pty` 提供启动、写入、缩放、关闭四个命令与输出/退出事件，带绝对路径 `cwd` 校验、locale 兜底与进程组回收。
- 新增 Git 面板。仓库状态、单文件 diff（未跟踪文件合成补丁）、worktree 增删与 pi 的 20 个白名单动作；本地标签支持创建（附注可选）与删除，并可直接把单个标签或全部标签推送到 `origin`。
- 新增 MCP 配置能力。可读写全局与项目级 `mcp.json`、按内置预设添加条目，并对 `url` 做一次 `initialize`、对 `command` 跑 `--version` 探活；配置里的服务器不会被连上，属于「只管理配置」的范围。
- 新增插件面板。可安装、卸载、升级、启停 npm 来源的包并写入 `settings.json`；git 来源暂不支持，包内的 TS 扩展 rpi 不会加载。
- 新增 qoder-cn 订阅支持。包含设备码登录、PKCE 授权、COSY 签名与推理传输，登录链接通过系统浏览器打开。
- 对话 minimap 改为消息区右缘的浮层。节点从方块改为横条并随滚动同步「当前视口」高亮带，长会话由后台逐页补齐历史（上限 1600 条），翻页时保持视口不跳。
- 任务进度面板移到输入框上方，活会话读 widget、历史会话从 `task_progress` 工具结果派生；「回到最新」改为实底药丸并加滞回阈值。
- 新增三平台发布工作流。推送 `v*` tag 时在 macOS（arm64/x64）、Windows、Linux 上构建 dmg、nsis、deb、AppImage 并创建 Release，构建前先跑 `npm ci` 与 `npm run build` 嵌入真实前端。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.0.0`。
- 重做聊天界面视觉并引入设计 token：中性灰阶、圆角阶与阴影分层，浅色与深色主题共用同一套变量；发送键改为圆形箭头图标键。
- Git 面板的内联样式迁到 CSS 类并改用设计 token，状态色由 `data-status` 驱动，文件行操作改为常驻图标按钮，避免执行中按钮宽度跳动。
- 项目更名为 Toiler：crate、二进制、环境变量（`TOILER_*`）与数据目录（`~/.agents/toiler`）同步改名；首次启动从 `~/.pi/agent` 复制一份配置与会话，旧文件保留不删。
- 标签名输入框的示例值改为跟着仓库已有标签走，而不是写死的示例：取可递增的最大标签推进一位（`v0.1.3` → `v0.1.4`、`v0.85.1-alpha.13` → `v0.85.1-alpha.14`），仓库里没有可递增的标签时从应用版本起步。分支名、日期式标签无法可靠递增，直接跳过。
- 会话系统提示词改为按 pi 的分节结构组装（`preamble → <tools> → <rules> → <project_context> → <cwd>`），并支持界面语言切换后即时重算。

### Fixed

- 修复 qoder-cn 设备码轮询地址缺少查询分隔符（`?`）的问题。查询参数原先被拼进路径，导致上游返回 401，现抽出 `poll_url` 显式补上分隔符并新增测试。
- 修复只在「推送标签」上复现的「没有 token」问题。`fetch` / `pull` / `push` / `push_tag` / `push_tags` 统一走同一套凭据注入与 `rememberCredential` 外壳。
- 修复推送不存在的标签时报错含义不清的问题。`push_tag` 先本地校验 `refs/tags/<tag>` 是否存在并返回 `Tag not found: <tag>`，不再把 git 的 `src refspec ... does not match any` 抛给面板。
- 修复流式响应中途被上游重置连接时整轮对话直接中断、不重试的问题。这类传输层中断（`Connection reset by peer (os error 54)` 等）在 rpi 的两道重试闸门上都过不去：provider 层只重试 HTTP 状态错误，harness 层的可重试措辞表里也没有 `connection reset` 这一族。现在在 `AgentHarnessOptions::models` 上包一层 Provider 装饰器，给这类终态错误追加一个能命中判定表的标记（`[connection lost]`，原文保留在最前面），交给既有的指数退避重试（默认最多 10 次）；配额、参数、鉴权类确定性错误不打标记，不会白等退避。同时给「流在收全之前被截断、provider 没发终态」这条 rpi 会当成不可重试的路径补了终态，让它也走重试。
- 修复自动重试期间界面完全没有提示的问题。重试事件名从 `retry_scheduled` 改成 pi 的 `auto_retry_start` / `auto_retry_end`（前端只认后两个，旧形状全程静默），并补齐配对：重试后拿到正常输出时收尾为成功，整轮结束时仍未恢复则带 `finalError` 收尾，避免「重试中…」永远挂着。

## [1.5.0-alpha.22] - 2026-11-09

### Added

- 新增 Qoder CN 订阅支持。包含设备码登录、PKCE 授权、COSY 签名、模型目录与推理传输；登录链接通过系统浏览器打开，可复制链接，打开失败时给出提示。
- 新增 `/new` 内置命令即时切换新会话。在命令面板中选中后立刻新建会话，走与 `Cmd/Ctrl+N` 相同的纯前端草稿路径，不打断其他正在运行的会话；运行中发送时跳过排队倒计时，未选项目目录时给出错误提示。
- 桌面端 Markdown 与文件预览中的 HTTP(S) 外链改由系统浏览器打开，不再被应用内页面接管。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.5.0-alpha.22`。

### Fixed

- 修复经典滚动条下输入框发送/排队按钮内缩或被裁切的问题。输入框改为外层承载边框与内边距、内层只负责滚动，操作按钮绝对定位并按实测宽高预留空间，滚动条不再挤压按钮。
- 修复窗口隐藏到后台再回来后聊天滚动位置不恢复的问题。滚动恢复与状态协调分离，在窗口不可测量时保留待处理标记，改由 `visibilitychange`、窗口聚焦与布局变化在可测量时重试；运行结束后回到前台也能补齐，用户主动上滑的脱离状态保持不动。

## [1.5.0-alpha.21] - 2026-11-05

### Added

- 为多仓库项目中的子项目添加 Git 徽标与面板切换。文件浏览器为每个自带 `.git` 的子目录提供 Git 入口，点击后以该子目录为仓库根打开 Git 面板；面板记住目标仓库，切换项目或关闭时清空旧摘要，主项目本身不是仓库也能用。
- 将 project_context 压缩为 AGENTS.md 路径列表。AGENTS.md 全文不再内联进系统提示词，改为「路径列表 + 动手前先 read」的指引（本仓库实测 75,547 → 315 字符）；没有 `read` 工具（工具预设关闭、普通对话模式）时仍回退全文。
- 对话离开底部时显示「回到最新」按钮。按钮出现在输入框上沿，点击回到最新消息，并遵循系统的减少动效设置。

### Changed

- 将 Git 徽标移入行内操作区并统一图标。它与「提及」「在访达中显示」并排组成无间隙按钮组，三个按钮统一为 lucide 线性图标（`AtSign` / `GitBranch`，14px、`strokeWidth` 2、`--text-muted`）。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.5.0-alpha.21`。

### Fixed

- 将 macOS 构建镜像从已退役的 macos-14 迁到 macos-15。GitHub Actions 已于 2026-11-02 全面退役 macOS 14 镜像，原先两个 macOS job 会以 `The configuration 'macos-14-arm64-us-default' is not supported` 失败；ARM64 改用 `macos-15`，Intel 改用官方保留的 `macos-15-intel` 标签。

## [1.5.0-alpha.20] - 2026-11-03

### Added

- 项目星标置顶、文件树加载转圈与会话索引缓存。
- 对话文件链接默认以 diff 打开。

### Changed

- 会话列表改用增量索引并限制分页回溯。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.5.0-alpha.20`。

## [1.4.0-alpha.19] - 2026-10-30

### Added

- 文件浏览器在 `src/main/java`、`src/test/java` 下把「唯一子目录且自身无文件」的包链折叠成一行显示（如 `com.example.demo`），与 IDEA 的包名展示一致；折叠行不支持重命名。
- 新增 Java 文件图标（latte / mocha 两套配色）。
- 项目分支行新增 Git 面板开关按钮，push / pull 按钮随之内移。

### Changed

- 文件默认打开模式统一裁决：markdown 一律先给渲染预览，html 仅在不可编辑时预览，带行号打开的链接回到源码视图。
- 侧边栏改为 项目/worktree 切换器 → 文件浏览器 → 搜索对话 → 新建/刷新 → 会话列表，头部不再画底边，改由各段自己的上边框分隔，消除 2px 接缝。
- 编辑器撤销/恢复改为模型级 `undo()`/`redo()`，粘贴前断开 undo 分组（一次 `Cmd/Ctrl+Z` 撤掉整段粘贴）；macOS 移除默认 Edit 菜单的 Undo/Redo，`⌘Z` 才能送达到页面。
- 打包版启动时优先探测 nvm / fnm / nodenv / asdf / Homebrew 等位置的真实 npm 并前置到 PATH，系统里完全没有 npm 时才回退到随包内置的一份；插件安装/更新与会话启动都会用到它。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.4.0-alpha.19`。

### Fixed

- 修复准备阶段（资源重载、扩展 preflight、新会话启动）点停止无效的问题：停止会在约 20 秒内持续重发 abort，使这一轮一开始运行就被中止；新会话首条消息期间点停止会先等会话 id 就绪，abort 失败也不再静默而是弹出提示。
- 修复桌面工具渲染成 `system_time: system_time: …` 的重复前缀，并补齐 pi 1.4.0 新增 docs / codemode 句段、技能列表引导语与内置工具文案的中文翻译，中文界面不再残留英文半句。
- 修复运行中的新会话在首条消息落盘前不出现在会话列表的问题，首条消息与消息数回退读取 agent state。
- 修复标签栏横向滚动时标签文字被顶出容器、无法垂直居中的问题。
- 修复 Windows 打包版启动 node / cloudflared / taskkill 时额外弹出控制台窗口的问题。
- 修复 Git 面板与技能页在服务端返回非 JSON 错误时只报解析异常的问题，现在按状态码与正文摘要给出可读错误，并提示查看服务端日志。

## [1.4.0-alpha.18] - 2026-10-23

### Added

- 聊天历史分为分页加载与按轮渲染两层窗口：服务端只返回尾部一页（默认 120 条、上限 400），前端只把最新若干轮构造成元素，向前翻页时保持当前滚动位置，长会话不再在发送后迟迟不出内容。
- 设置 → 常规 → 聊天 新增「引导投递」下拉，读写 pi 自己的 `steeringMode` / `followUpMode`，保存后立即推进正在运行的会话。
- 文件编辑新增撤销/恢复：工具栏提供按钮与可用状态，`Cmd/Ctrl+Z`、`Cmd/Ctrl+Shift+Z`、`Ctrl+Y`、`Ctrl+U` 在编辑器内优先由应用接管，提示文案按平台显示对应修饰键。
- 扩展与手机端的选择题在选项后追加「自定义答案」入口，点击后就地变为输入框，答不出选项时也能继续该轮。

### Changed

- Pi SDK 从 1.2.0 升级到 1.4.0（`@earendil-works/pi-agent-core` / `pi-ai` / `pi-coding-agent` / `pi-tui`），摘要不再受固定输出上限限制，恢复会话时按记录的工具集还原，并提供更细的模型兼容字段。
- 应用版本号改为「Pi SDK 版本 + `alpha.序号`」，`npm run version:next` 直接取 `package.json` 中的 Pi SDK 版本作为版本主体并继续递增序号。
- 多个服务商提供同一裸模型 id 时，`enabledModels` 现在按每个服务商各解析出一个模型并在模型选择器顶部提示歧义，不再让模型列表整体加载失败，与 `pi` CLI 行为保持一致。
- 插件目录的关键词搜索改为优先使用官网 `?name=` 全目录搜索，npm 结果只作补全，翻页切片顺序保持稳定。
- 引导（Steer）与续跑（Follow-up）统一按 `prompt` + `streamingBehavior` 投递，队列发送前先识别内置 `/` 命令，`/compact` 与 `/reload` 在运行中直接拒绝。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.4.0-alpha.18`。

### Fixed

- 修复扩展接管引导消息时输入框已清空却无任何提示的静默失败，并在引导路径上拒绝 `!` shell 前缀（该位置它会变成正文）。
- 修复手机端 `/m` 运行中发送消息被拒绝的问题，运行中发送现在按引导语义投递。
- 修复终端 PTY 在非 UTF-8 locale 下中文输出乱码，启动时按需覆盖 `LC_ALL` / `LC_CTYPE` / `LANG`。
- 修复文件查看器带行号打开时源码模式被切换为编辑态的问题。
- 修复技能更新在缺少 npm 路径、Windows 大小写变体或网络超时时启动失败的问题，超时现在返回可读原因。

## [1.2.0-alpha.17] - 2026-10-14

### Added

- 文件查看器新增完整编辑模式：可编辑文本文件默认进入 Monaco 编辑器，支持工具栏或 `Cmd/Ctrl+S` 显式保存，并可在编辑、源码、预览和差异模式间切换而不丢失未保存草稿。
- 文件资源树支持双击内联重命名文件和目录；重命名后同步迁移已展开目录、打开标签和当前活动文件路径，并阻止名称冲突或包含未保存文件的目录重命名。
- 技能设置页支持卸载已安装的全局或项目技能，项目级操作继续受目录访问和项目信任校验保护。

### Changed

- Pi SDK 从 1.1.0 升级到 1.2.0，并适配 `before_agent_start` 自定义消息、OpenRouter 凭据范围模型目录以及新版设置/模型 Schema。
- 文件保存改为仅由明确保存命令触发，不再在失焦、延时或组件卸载时自动写入；清空非空文件前会要求确认，服务端也会拦截未明确允许的空内容覆盖。
- 技能相关 `npx` 调用扩展为查找当前 Node、系统安装、Homebrew 和 NVM 中的 npm，桌面内置 Node 不含 npm 时也能使用可用的系统安装。
- Git 单文件丢弃改用应用内确认框；聊天缩略图预览增加悬停延迟，减少鼠标经过时的误触。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.2.0-alpha.17`。

### Fixed

- 修复 Monaco 未携带真实文件路径时把 TSX/JSX 当作普通 TypeScript 解析的问题，并配置 React JSX、保留语法校验、关闭缺少项目上下文时大量误报的语义诊断。
- 修复丢弃暂存的新文件时仅执行 `git restore` 导致文件仍留在工作区的问题，同时规范化真实路径以正确处理符号链接等仓库路径。
- 修复删除 API Key 或退出 OAuth 后 OpenRouter 个性化模型目录可能继续保留旧凭据结果的问题。

## [1.1.0-alpha.16] - 2026-10-12

### Added

- 集成 Monaco 编辑器：文件查看器改用 Monaco Editor，提升代码编辑与浏览体验。
- 文件预览中新增查找功能：支持在文件查看器中搜索文本内容。
- 模型配置支持立即删除：新增自定义提供商和模型的即时删除能力。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.0-alpha.16`。

## [1.1.0-alpha.15] - 2026-10-08

### Added

- 输入框左侧的 π 图标变成「工作模式 / 普通对话」开关：普通对话模式下图标使用强调色，会话不使用任何工具，系统提示词整段替换为面向闲聊的提示词（`lib/chat-mode-prompt.ts`，中英双语，语言规则来自 `lib/language-instruction.ts`），并提示用户需要动手时点回工作模式。模式是浏览器级偏好，新会话与已打开的会话都按它同步；切换只改内存中的提示词来源与工具集，不重建会话（见 AGENTS.md「Plain conversation mode」）。
- `/api/agent/new` 接受 `chatMode`，`set_chat_mode` 命令切换已存在会话的模式，`get_state` 回报 `chatMode`。

### Changed

- Pi SDK 升级到 1.1.0（`@earendil-works/pi-agent-core` / `pi-ai` / `pi-coding-agent` / `pi-tui`，0.85.1 → 1.1.0）。
- `agent.state.systemPrompt` 自 0.86 起变为只读 getter（改由会话 transcript 的首条 system 消息回放），赋值会抛 `TypeError`。改为在读取 `get_state` 与系统提示面板时计算生效值；界面语言指令仍通过 `before_agent_start` 扩展下发给模型，行为不变。
- `preflightResult` 自 pi 1.0 起回报派发结果（`"handled" | "queued" | "started"`）而非布尔值，且被拒绝的 prompt 改为 reject 返回的 Promise：`prompt` 命令相应改为「任何回调都算已接受」，失败由 Promise 抛出，并在响应里回报 `disposition`；`steer` / `follow_up` 也带上 `{ source: "rpc" }`。
- `models-store.json` 自 pi 1.0 起保存任意类型的模型目录（chat / image / classifier），`lib/desktop-providers.ts` 改用 `isModelType(model, "chat")` 收窄后再按 provider 过滤。
- Azure 服务商在 pi 1.0.3 由 `azure-openai-responses` 改名为 `azure`：设置页的图标映射同时保留新旧两个 id，未迁移的 `models.json` / `auth.json` 仍能正确显示。
- 对话输入框改为整个输入框滚动：文本超出高度时滚动条贴在输入框外沿，π 标记与发送/队列按钮始终固定在框内可见位置，不再暴露内部 textarea 的边界。
- 应用版本号改为跟随 Pi SDK：本次将应用从 `0.85.1-alpha.14` 提升为 `1.1.0-alpha.15`，跨越 0.87.1 系列直接与 Pi SDK 1.1.0 对齐。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `1.1.0-alpha.15`。

### Fixed

- 修复升级到 Pi 0.87 后无法创建会话的问题（写入只读的 `systemPrompt` 触发 `TypeError`）。
- 隐藏 Pi 0.86 起写入会话 transcript 的 `role: "system"` 条目（系统提示、工具清单与 sections 补丁）：不再出现在聊天记录、手机遥控页、滚动缩略图和分支导航的标签与预览中。
- 修复 `npm run version:check` 在 Windows 上误判 `data/changelog.json` 过期（`core.autocrlf` 检出成 CRLF 时逐字节比较失败），比较前先归一化行尾。

## [0.85.1-alpha.14] - 2026-09-22

### Added

- 新增 `npm run version:next`：自动推导下一个版本号（`0.85.1-alpha.13` → `0.85.1-alpha.14`、`1.2.3` → `1.2.4`、`1.2.3-beta` → `1.2.3-beta.1`），同步全部派生版本字段后自动复跑一次校验。
- 侧边栏标记等待用户回答的项目：阻塞中的扩展 UI 请求（如 `ask_user`）随运行状态广播同步，项目选择框与下拉项目行显示人声图标与数量。
- Windows 上没有 Git Bash 时回退到 PowerShell：bash 工具槽统一解析为实际可用的 shell，创建会话、切换工具预设与执行命令保持一致。

### Changed

- `version:next` / `version:set` / `version:sync` 在 `CHANGELOG.md` 缺少当前版本小节时插入 `## [<version>] - <date>` 与版本统一说明；已有小节保持只读，`version:check` 同步校验该小节是否存在。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.14`。

### Fixed

- 修复 Git 面板同步计数颠倒：修正 ahead/behind 计算顺序，改用带图标的同步状态标签展示数量。
- 修复桌面前端静态导出时 `app/m` 动态页面导致的构建失败：导出前临时移出该目录、结束后恢复，并校验产物中不存在 `m` / `m.*`。
- 修复桌面前端构建残留旧路由表导致的 `TS2307`：构建前循环清理 `.next/dev` 与 `.next-desktop-dev/dev` 两个 dev 类型目录。

## [0.85.1-alpha.13] - 2026-09-22

### Added

- 手机遥控页支持公网访问：新增公网入口开关、域名自动发现与隧道状态展示，桌面设置与手机配对共用同一个二维码，并支持已保存密码的掩码显示与访问日志查看。
- 手机在同 Wi-Fi 下自动切回局域网地址：新增服务端来源判定与一次性跳转页，外网访问保留继续入口。
- Git 面板的提交信息改为流式生成并逐字显示：新增 NDJSON 流式响应（更新 / 完成 / 错误），生成过程中保留错误反馈。
- 「全部丢弃」改为真正恢复工作区：重置暂存区、还原已跟踪文件并清理未跟踪文件；确认框改为应用内对话框，按名单列出将被删除的未跟踪文件。
- 新增 `docs/mobile-public-access.md` 与中文版，说明 `/m` 从同一 Wi-Fi 扩展到任意网络的方案、安全项与 Cloudflare Tunnel 操作手册。

### Changed

- 侧边栏会话项排版调整：会话行改为 50px 可视高度加 2px 间距，选中/删除态由 `border-left` 改为 `inset box-shadow`，悬浮操作按钮改为右侧浮层并用渐变遮罩替代硬边裁切。
- 移除侧边栏右侧边框，为会话列表补充上下内边距。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.13`。

### Fixed

- 修复 Git 面板「全部丢弃」在没有可丢弃的已跟踪改动时仍然显示的问题。
- 修复手机查看入口的显示时机：会话未就绪时不再提前渲染入口按钮。

## [0.85.1-alpha.12] - 2026-09-20

### Added

- 重做手机遥控页：同步、折叠、历史与「加载更早」重新实现，思考过程与工具调用按桌面措辞分组展示。
- 手机端扩展 UI 请求：`ask_user` 等阻塞请求可以同步到手机并在手机作答，与桌面共用同一份回答（谁先答谁生效）。
- 移动端悬浮工具栏恢复主题与语言入口；侧边栏更新按钮恢复版本号提示。

### Changed

- 聊天最小化地图改为独立列：从聊天窗口内部挪到与侧边栏同级，宽度单独动画，聊天列用布局让出 36px。
- 优化最小地图节点布局算法。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.12`。

### Fixed

- 修复 route 模块导出非 HTTP 方法导致的构建报错。
- 修正 5 处与实现脱节的断言。

## [0.85.1-alpha.11] - 2026-09-17

### Added

- 模型目录支持 SDK 内置模型，并新增模型输入能力配置（文本 / 图片等）。

### Changed

- 配置界面并入设置面板，移除独立的配置组件。
- 优化模型配置组件的类型定义与逻辑处理。
- 任务进度展示优化，并加载用户 Shell 环境。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.11`。

### Fixed

- 修复 macOS 上按方向键时被当作功能键输入的问题。

## [0.85.1-alpha.10] - 2026-09-16

### Added

- 新增桌面任务进度工具，可在桌面端看到 agent 的任务清单。
- 支持用户提示词（user prompts）与凭据代理（credential broker）。
- Git 面板支持编辑远程仓库 URL。

### Changed

- 改进 Git 面板与文件查看器交互。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.10`。

## [0.85.1-alpha.9] - 2026-09-12

### Added

- 流式输入栏重构为队列菜单，并新增队列发送模式快捷键。

### Changed

- 预加载文件查看器与配置组件，减少首次打开等待。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.9`。

### Fixed

- 修复文件查看器懒加载状态与面板切换时的显示问题。

## [0.85.1-alpha.8] - 2026-09-11

### Added

- 集中式应用版本同步：`package.json` 成为唯一真源，`npm run version:sync` / `version:check` 统一派生字段。
- 新增 macOS DMG 启动修复辅助脚本。

### Changed

- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.8`。

## [0.85.1-alpha.7] - 2026-09-09

### Added

- 新增文件定位功能：可从聊天里的文件引用直接跳到文件查看器对应位置。
- 新增版本同步脚本及其单元测试。

### Changed

- 移除 Mermaid 区块的边框与阴影。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.85.1-alpha.7`。

## [0.84.2-alpha.6] - 2026-09-09

### Added

- Git 面板新增「全部丢弃」操作。

### Changed

- 优化 macOS 签名流程，并改进语法高亮主题。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.84.2-alpha.6`。

### Fixed

- 修正 README 中的截图链接路径。

## [0.84.2-alpha.5] - 2026-09-08

### Added

- 集成桌面终端，新增模拟控制台功能。
- Git 面板新增「全部丢弃」入口，侧边栏加入主题与语言设置。
- 项目持久化与应用更新检查。

### Changed

- 移除启动遮罩层，重新整理键盘快捷键。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.84.2-alpha.5`。

### Fixed

- 修复最小地图定位与布局缝隙。
- 修复应用更新按钮的显示逻辑。
- 修复 Git 面板文件列表滚动与中文文案。
- 修复桌面版构建缺少运行时资源的问题。

## [0.84.2-alpha.4] - 2026-09-06

### Added

- AppShell 新增横幅显示控制。
- 系统提示词支持多语言，并支持禁用行号选择。

### Changed

- 聊天输入组件结构重构（导入与布局）。
- 移除聊天输入栏中的声音切换与上下文压缩入口。
- 移除检查点恢复功能，优化技能菜单高度计算。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.84.2-alpha.4`。

## [0.84.2-alpha.3] - 2026-09-01

### Added

- 新增项目管理功能与通知系统。
- 新增设置面板，重构配置界面。
- 支持桌面通知。
- 新增系统时间工具扩展。
- 新增结构化诊断日志。
- 技能使用统计与缓存。

### Changed

- 统一组件库，并补充键盘快捷键支持。
- 桌面开发环境支持与构建配置优化。
- 应用、npm、Tauri 和 Cargo 版本号统一为 `0.84.2-alpha.3`。

### Fixed

- 修复用户消息中的 XML / HTML 显示与快捷键逻辑。
- 修复会话路径缓存失效，并加入自动重试。

## [0.84.2-alpha.2] - 2026-08-27

### Added

- 聊天最小化预览与会话搜索。
- 应用更新检查与访问认证。
- 支持手动触发指定标签的桌面构建。
- 技能使用统计和缓存。

### Changed

- 项目名称由 Pi Web 统一为 Pi Desktop。
- 重构聊天输入组件，支持标签选择与命令分类。
- README 改为引导从 Releases 安装，并保留原始仓库归属说明。

### Fixed

- Windows 打包与 CI：按架构拆分构建、以目录形式打包运行时、用 tar 解压 Node 运行时、NSIS 打包重试。
- 侧边栏自定义路径默认回到用户主目录或当前项目。

## [0.84.2-aphla.1] - 2026-08-22

### Added

- Tauri 2 桌面外壳，集成 Next.js standalone 服务输出。
- 平台化图标与应用资源生成。
- 桌面启动错误处理与启动骨架屏。
- Git 面板与检查点功能。
- 聊天窗口右侧边栏区域。
- 桌面构建流水线（macOS ARM64 / Intel、Windows x64、Linux x64）。

### Changed

- 项目名称从 Pi Web 更新为 Pi Desktop。
